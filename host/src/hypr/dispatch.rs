//! Hyprland 0.57 Lua and older Hyprland text dispatchers. Do not feed
//! arbitrary D-Bus values into Lua. Window selectors and workspace IDs are typed.
use super::ipc;
use serde_json::Value;
use std::sync::OnceLock;

const CLICK_FOCUS_OPTIONS: [(&str, i64); 3] = [
    ("input:follow_mouse", 2),
    ("input:float_switch_override_focus", 0),
    ("misc:mouse_move_focuses_monitor", 0),
];

fn click_focus_is_set(request: &mut impl FnMut(&str) -> Option<String>) -> bool {
    CLICK_FOCUS_OPTIONS.iter().all(|(option, expected)| {
        request(&format!("j/getoption {option}"))
            .and_then(|reply| serde_json::from_str::<Value>(&reply).ok())
            .and_then(|value| {
                value["int"].as_i64().or_else(|| value["bool"].as_bool().map(i64::from))
            })
            == Some(*expected)
    })
}

fn restore_click_focus(mut request: impl FnMut(&str) -> Option<String>) -> bool {
    if click_focus_is_set(&mut request) {
        return true;
    }

    // Omarchy may reload its own configuration while WinPoint is running.
    // Prefer Lua, and use the legacy keyword API on older Hyprland sessions.
    let applied = request("eval hl.config({input={follow_mouse=2,float_switch_override_focus=0},misc={mouse_move_focuses_monitor=false}})")
        .is_some_and(|reply| reply.trim() == "ok");
    if !applied {
        for (option, value) in CLICK_FOCUS_OPTIONS {
            request(&format!("keyword {option} {value}"));
        }
    }

    click_focus_is_set(&mut request)
}

pub(super) fn ensure_click_focus() {
    if !restore_click_focus(ipc::request) {
        eprintln!("WinPoint could not restore Hyprland click-to-focus settings");
    }
}

pub(crate) fn lua() -> bool {
    static USE_LUA: OnceLock<bool> = OnceLock::new();
    *USE_LUA.get_or_init(|| match std::env::var("WINPOINT_HYPR_LUA").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => ipc::json("j/version").is_some_and(|v| {
            let mut numbers = v["version"]
                .as_str()
                .unwrap_or("")
                .trim_start_matches('v')
                .split('.')
                .take(2)
                .filter_map(|s| s.parse::<u32>().ok());
            numbers
                .next()
                .zip(numbers.next())
                .is_some_and(|v| v >= (0, 57))
        }),
    })
}

pub(super) fn valid_address(s: &str) -> bool {
    s.strip_prefix("0x").is_some_and(|hex| {
        (1..=16).contains(&hex.len())
            && hex.bytes().all(|b| b.is_ascii_hexdigit())
            && hex.bytes().any(|b| b != b'0')
    })
}

fn send(old: String, new: String) -> Result<(), String> {
    ipc::dispatch(if lua() { &new } else { &old })
}

pub(super) fn workspace(id: i64) -> Result<(), String> {
    send(
        format!("workspace {id}"),
        format!(r#"hl.dsp.focus({{ workspace = "{id}" }})"#),
    )
}

pub(super) fn rename(id: i64, name: &str) -> Result<(), String> {
    if name.chars().any(|ch| ch.is_control() || ch == ';') || name.len() > 128 {
        return Err("Invalid workspace name".into());
    }
    let quoted = serde_json::Value::String(name.to_owned());
    send(
        format!("renameworkspace {id} {name}"),
        format!(r#"hl.dsp.workspace.rename({{ workspace = "{id}", name = {quoted} }})"#),
    )
}

pub(super) fn move_to(addr: &str, ws: &str) -> Result<(), String> {
    if !valid_address(addr)
        || !(matches!(ws, "special:minimized" | "special:desktop")
            || ws.parse::<u32>().is_ok_and(|n| n > 0))
    {
        return Err("Invalid window or workspace".into());
    }
    send(
        format!("movetoworkspacesilent {ws},address:{addr}"),
        format!(
            r#"hl.dsp.window.move({{ workspace = "{ws}", follow = false, window = "address:{addr}" }})"#
        ),
    )
}

pub(super) fn origin_tag(addr: &str, ws: i64, add: bool) -> Result<(), String> {
    if !valid_address(addr) || ws < 1 {
        return Err("Invalid window or workspace".into());
    }
    let sign = if add { "+" } else { "-" };
    ipc::dispatch(&format!(
        r#"hl.dsp.window.tag({{ tag = "{sign}omarchy-minimized-from-{ws}", window = "address:{addr}" }})"#
    ))
}

pub(super) fn focus(addr: &str) -> Result<(), String> {
    if !valid_address(addr) {
        return Err("Invalid window".into());
    }
    send(
        format!("focuswindow address:{addr}"),
        format!(r#"hl.dsp.focus({{ window = "address:{addr}" }})"#),
    )?;
    send(
        "bringactivetotop".into(),
        format!(r#"hl.dsp.window.alter_zorder({{ mode = "top", window = "address:{addr}" }})"#),
    )
}

pub(super) fn action(addr: &str, op: &str) -> Result<(), String> {
    if !valid_address(addr) {
        return Err("Invalid window".into());
    }
    let target = format!(r#"window = "address:{addr}""#);
    match op {
        "close" => send(
            format!("closewindow address:{addr}"),
            format!("hl.dsp.window.close({{ {target} }})"),
        ),
        "pin" => send(
            format!("pin address:{addr}"),
            format!("hl.dsp.window.pin({{ {target} }})"),
        ),
        "float" => send(
            format!("togglefloating address:{addr}"),
            format!(r#"hl.dsp.window.float({{ action = "on", {target} }})"#),
        ),
        "maximize" | "toggle" | "restore" => {
            if !lua() {
                focus(addr)?;
            }
            let state = match op {
                "maximize" => "set",
                "restore" => "unset",
                _ => "toggle",
            };
            send(
                "fullscreen 1".into(),
                format!(
                    r#"hl.dsp.window.fullscreen({{ mode = "maximized", action = "{state}", {target} }})"#
                ),
            )
        }
        _ => Err("Invalid action".into()),
    }
}

pub(super) fn rect(addr: &str, x: i64, y: i64, w: i64, h: i64) -> Result<(), String> {
    if !valid_address(addr) {
        return Err("Invalid window".into());
    }
    let target = format!(r#"relative = false, window = "address:{addr}""#);
    send(
        format!("resizewindowpixel exact {w} {h},address:{addr}"),
        format!("hl.dsp.window.resize({{ x = {w}, y = {h}, {target} }})"),
    )?;
    send(
        format!("movewindowpixel exact {x} {y},address:{addr}"),
        format!("hl.dsp.window.move({{ x = {x}, y = {y}, {target} }})"),
    )
}

#[test]
fn accepts_only_hyprland_addresses() {
    assert!(valid_address("0x123Aa"));
    for id in ["", "0x0", "0x", "0x1,other", "active", "0x8 9"] {
        assert!(!valid_address(id));
    }
}

#[test]
fn restores_click_focus_and_skips_reapplying_correct_settings() {
    for legacy in [false, true] {
        let mut current = [1, 1, 1];
        let mut writes = Vec::new();
        let mut request = |command: &str| {
            if let Some(option) = command.strip_prefix("j/getoption ") {
                let i = CLICK_FOCUS_OPTIONS.iter().position(|(key, _)| *key == option).unwrap();
                return Some(if !legacy && i == 2 {
                    serde_json::json!({"bool": current[i] != 0}).to_string()
                } else {
                    serde_json::json!({"int": current[i]}).to_string()
                });
            }

            writes.push(command.to_owned());
            if command.starts_with("eval ") {
                assert!(command.contains("follow_mouse=2"));
                assert!(command.contains("float_switch_override_focus=0"));
                assert!(command.contains("mouse_move_focuses_monitor=false"));
                if legacy {
                    return Some("eval is only supported with the lua config manager".into());
                }
                current = [2, 0, 0];
                return Some("ok".into());
            }

            for (i, (option, value)) in CLICK_FOCUS_OPTIONS.iter().enumerate() {
                if command == format!("keyword {option} {value}") {
                    current[i] = *value;
                    return Some("ok".into());
                }
            }
            panic!("Unexpected Hyprland request: {command}");
        };
        assert!(restore_click_focus(&mut request));
        assert!(restore_click_focus(&mut request));
        assert_eq!(current, [2, 0, 0]);
        assert_eq!(writes.len(), if legacy { 4 } else { 1 });
    }
}

#[test]
fn click_focus_requires_verified_settings() {
    assert!(!restore_click_focus(|_| Some("ok".into())));
}
