//! D-Bus `io.github.win11shell.GnomeBridge` server backed by Hyprland IPC.
//! Keeps WinPoint's shell, apps, backdrop, taskbar, Start, Task View and desktop working identically alongside
//! the GNOME Shell extension when running inside a Hyprland / Omarchy session.
use super::ipc;
use crate::gnome::{INTERFACE, OBJECT_PATH, SERVICE};
use gio::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BAR_HEIGHT: i64 = 48;
const PANEL_ID: &str = "io.github.win11shell.Panel";
const START_ID: &str = "io.github.win11shell.Start";
const DESKTOP_ID: &str = "io.github.win11shell.Desktop";
const STRIP_PREFIX: &str = "io.github.win11shell.SecondaryTaskbar.Monitor";
const SECONDARY_DESKTOP_PREFIX: &str = "io.github.win11shell.SecondaryDesktop.Monitor";

const BRIDGE_XML: &str = r#"<node>
  <interface name="io.github.win11shell.GnomeBridge">
    <method name="Call">
      <arg type="s" name="method" direction="in"/>
      <arg type="s" name="argsJson" direction="in"/>
      <arg type="s" name="resultJson" direction="out"/>
    </method>
    <signal name="Event">
      <arg type="s" name="name" direction="signal"/>
      <arg type="s" name="dataJson" direction="signal"/>
    </signal>
  </interface>
</node>"#;

#[derive(Clone, Debug)]
struct Monitor {
    index: i64,
    name: String,
    primary: bool,
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    scale: f64,
    transform: i64,
}

impl Monitor {
    fn logical_w(&self) -> i64 {
        let s = if self.scale > 0.05 { self.scale } else { 1.0 };
        let raw = if self.transform % 2 == 1 { self.h } else { self.w };
        ((raw as f64) / s).round().max(1.0) as i64
    }

    fn logical_h(&self) -> i64 {
        let s = if self.scale > 0.05 { self.scale } else { 1.0 };
        let raw = if self.transform % 2 == 1 { self.w } else { self.h };
        ((raw as f64) / s).round().max(1.0) as i64
    }

    // Hyprland j/monitors reports x and y in logical layout coordinates already.
    fn logical_x(&self) -> i64 {
        self.x
    }

    fn logical_y(&self) -> i64 {
        self.y
    }
}

#[derive(Default)]
struct State {
    minimized_from: HashMap<String, i64>,
    show_desktop_hidden: Vec<(String, i64)>,
    workspace_names: HashMap<i64, String>,
    snapped: HashMap<String, String>,
    backdrop_options: Value,
    backdrop_pids: HashSet<u64>,
    desktop_ready: bool,
    panel_focused: bool,
    panel_search: bool,
    start_open: bool,
    layer_shell: bool,
    last_focused: Option<String>,
    last_windows_fp: String,
    last_monitors_fp: String,
    reserved_applied: HashMap<String, i64>,
}

struct Bridge {
    bus: gio::DBusConnection,
    state: Mutex<State>,
    sync_queued: AtomicBool,
}

fn ok(value: Value) -> String {
    value.to_string()
}

fn err(code: &str, message: &str) -> String {
    json!({"ok": false, "error": {"code": code, "message": message}}).to_string()
}

fn is_shell_surface(class: &str) -> bool {
    class == PANEL_ID
        || class == START_ID
        || class == DESKTOP_ID
        || class.starts_with(STRIP_PREFIX)
        || class.starts_with(SECONDARY_DESKTOP_PREFIX)
}

fn desktop_id_for(app_id: &str) -> Option<&'static str> {
    Some(match app_id {
        "io.github.win11shell.Explorer" => "win11shell-explorer.desktop",
        "io.github.win11shell.Settings" => "win11shell-settings.desktop",
        "io.github.win11shell.TaskManager" => "win11shell-taskmgr.desktop",
        "io.github.win11shell.Search" => "win11shell-alles.desktop",
        "io.github.win11shell.Disks" => "win11shell-disks.desktop",
        "io.github.win11shell.DefaultApps" => "win11shell-defaultapps.desktop",
        "io.github.win11shell.Installer" => "win11shell-installer.desktop",
        "io.github.win11shell.Calendar" => "io.github.win11shell.Calendar.desktop",
        _ => return None,
    })
}

fn parse_monitors(raw: &[Value]) -> Vec<Monitor> {
    let mut monitors: Vec<Monitor> = raw
        .iter()
        .enumerate()
        .filter_map(|(pos, m)| {
            let obj = m.as_object()?;
            if obj.get("disabled").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let index = obj.get("id").and_then(Value::as_i64).unwrap_or(pos as i64);
            let name = obj.get("name").and_then(Value::as_str)?.to_owned();
            let x = obj.get("x").and_then(Value::as_i64).unwrap_or(0);
            let y = obj.get("y").and_then(Value::as_i64).unwrap_or(0);
            let w = obj.get("width").and_then(Value::as_i64).unwrap_or(1920);
            let h = obj.get("height").and_then(Value::as_i64).unwrap_or(1080);
            let scale = obj.get("scale").and_then(Value::as_f64).unwrap_or(1.0);
            let transform = obj.get("transform").and_then(Value::as_i64).unwrap_or(0);
            let focused = obj.get("focused").and_then(Value::as_bool).unwrap_or(false);
            Some(Monitor {
                index,
                name,
                primary: focused,
                x,
                y,
                w,
                h,
                scale,
                transform,
            })
        })
        .collect();
    if !monitors.is_empty() {
        // Choose monitor at (0,0) as stable primary, else leftmost/topmost.
        let primary_pos = monitors
            .iter()
            .position(|m| m.x == 0 && m.y == 0)
            .or_else(|| monitors.iter().enumerate().min_by_key(|(_, m)| (m.x, m.y)).map(|(i, _)| i))
            .unwrap_or(0);
        for (i, m) in monitors.iter_mut().enumerate() {
            m.primary = i == primary_pos;
        }
    }
    monitors
}

fn query_monitors() -> Vec<Monitor> {
    ipc::json("j/monitors")
        .and_then(|v| v.as_array().cloned())
        .map(|arr| parse_monitors(&arr))
        .unwrap_or_default()
}

fn normalize_client(
    c: &Value,
    active_addr: Option<&str>,
    minimized_from: &HashMap<String, i64>,
    snapped: &HashMap<String, String>,
    workspace_names: &HashMap<i64, String>,
    fallback_ws_idx: i64,
) -> Option<Value> {
    let addr = c["address"].as_str()?;
    let class = c["class"].as_str().unwrap_or("");
    let initial_class = c["initialClass"].as_str().unwrap_or(class);
    let app_id = if !initial_class.is_empty() { initial_class } else { class };
    if is_shell_surface(class) || is_shell_surface(initial_class) {
        return None;
    }
    if c["mapped"].as_bool() == Some(false) {
        return None;
    }
    let ws_name = c["workspace"]["name"].as_str().unwrap_or("");
    let ws_id = c["workspace"]["id"].as_i64().unwrap_or(1);
    let minimized = ws_name.starts_with("special:minimized") || ws_name.starts_with("special:desktop");
    let workspace = if minimized {
        minimized_from
            .get(addr)
            .map(|id| (id - 1).max(0))
            .unwrap_or(fallback_ws_idx)
    } else if ws_id > 0 {
        ws_id - 1
    } else {
        fallback_ws_idx
    };
    let ws_display = workspace_names
        .get(&(workspace + 1))
        .cloned()
        .unwrap_or_else(|| {
            if ws_name.is_empty() || minimized {
                (workspace + 1).to_string()
            } else {
                ws_name.to_owned()
            }
        });
    let at = c["at"].as_array();
    let size = c["size"].as_array();
    let x = at.and_then(|a| a.first()).and_then(Value::as_i64).unwrap_or(0);
    let y = at.and_then(|a| a.get(1)).and_then(Value::as_i64).unwrap_or(0);
    let w = size.and_then(|a| a.first()).and_then(Value::as_i64).unwrap_or(0);
    let h = size.and_then(|a| a.get(1)).and_then(Value::as_i64).unwrap_or(0);
    let fs_mode = c["fullscreen"].as_i64().unwrap_or(0);
    let maximized = fs_mode == 1;
    let fullscreen = fs_mode == 2;
    let title = c["title"].as_str().unwrap_or("");
    let mut icon = app_id.to_ascii_lowercase();
    if app_id == "io.github.win11shell.DesktopDialog" {
        let lower = title.to_ascii_lowercase();
        icon = if lower.contains("recycle") || lower.contains("prullenbak") || lower.contains("trash") {
            "user-trash-full".into()
        } else {
            "user-desktop".into()
        };
    } else if app_id.starts_with("io.github.win11shell.FilePicker") {
        icon = "system-file-manager".into();
    }
    Some(json!({
        "id": addr,
        "appId": app_id,
        "title": title,
        "workspace": workspace,
        "workspaceName": ws_display,
        "minimized": minimized,
        "focused": active_addr == Some(addr) && !minimized,
        "desktopId": desktop_id_for(app_id),
        "icon": icon,
        "pid": c["pid"].as_i64().unwrap_or(0),
        "fullscreen": fullscreen,
        "maximized": maximized,
        "floating": c["floating"].as_bool().unwrap_or(false),
        "urgent": false,
        "snapped": snapped.get(addr).cloned(),
        "monitor": c["monitor"].as_i64().unwrap_or(0),
        "xwayland": c["xwayland"].as_bool().unwrap_or(false),
        "pinned": c["pinned"].as_bool().unwrap_or(false),
        "initialClass": initial_class,
        "displaced": false,
        "x": x,
        "y": y,
        "w": w,
        "h": h,
    }))
}

fn active_workspace_index() -> i64 {
    ipc::json("j/activeworkspace")
        .and_then(|v| v["id"].as_i64())
        .map(|id| (id - 1).max(0))
        .unwrap_or(0)
}

fn windows_snapshot(state: &State) -> (Vec<Value>, i64, Option<String>) {
    let active_ws_idx = active_workspace_index();
    let active_addr = ipc::json("j/activewindow")
        .and_then(|v| v["address"].as_str().map(str::to_owned))
        .filter(|s| !s.is_empty() && s != "0x0");
    let clients = ipc::json("j/clients")
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut windows = Vec::with_capacity(clients.len());
    for c in &clients {
        if let Some(w) = normalize_client(
            c,
            active_addr.as_deref(),
            &state.minimized_from,
            &state.snapped,
            &state.workspace_names,
            active_ws_idx,
        ) {
            windows.push(w);
        }
    }
    (windows, active_ws_idx, active_addr)
}

fn geometry_for_panel(monitors: &[Monitor]) -> Value {
    let Some(primary) = monitors.iter().find(|m| m.primary).or_else(|| monitors.first()) else {
        return json!({"available": false, "x": 0, "y": 0, "w": 0, "h": 0, "width": 0, "height": 0, "scale": 1, "barHeight": BAR_HEIGHT});
    };
    let lw = primary.logical_w();
    let lh = primary.logical_h();
    json!({
        "available": true,
        "x": primary.x,
        "y": primary.y,
        "w": primary.w,
        "h": primary.h,
        "width": primary.w,
        "height": primary.h,
        "scale": primary.scale,
        "themeScale": 1,
        "barHeight": BAR_HEIGHT,
        "logicalBarHeight": BAR_HEIGHT,
        "monitor": primary.index,
        "name": primary.name,
        "logical": {
            "x": primary.logical_x(),
            "y": primary.logical_y(),
            "w": lw,
            "h": lh,
        }
    })
}

fn monitors_json(monitors: &[Monitor], panel_present: bool) -> Value {
    let primary_idx = monitors
        .iter()
        .find(|m| m.primary)
        .map(|m| m.index)
        .unwrap_or(-1);
    let list: Vec<Value> = monitors
        .iter()
        .map(|m| {
            json!({
                "index": m.index,
                "name": m.name,
                "primary": m.primary,
                "x": m.x,
                "y": m.y,
                "w": m.w,
                "h": m.h,
                "scale": m.scale,
                "logical": {
                    "x": m.logical_x(),
                    "y": m.logical_y(),
                    "w": m.logical_w(),
                    "h": m.logical_h(),
                }
            })
        })
        .collect();
    json!({
        "available": !list.is_empty(),
        "primary": primary_idx,
        "panel": panel_present,
        "monitors": list,
    })
}

fn desktop_geometry_json(monitors: &[Monitor]) -> Value {
    let Some(primary) = monitors.iter().find(|m| m.primary).or_else(|| monitors.first()) else {
        return json!({"available": false, "x": 0, "y": 0, "w": 0, "h": 0, "width": 0, "height": 0, "areas": []});
    };
    let areas: Vec<Value> = monitors
        .iter()
        .map(|m| {
            json!({
                "index": m.index,
                "name": m.name,
                "primary": m.primary,
                "x": m.logical_x(),
                "y": m.logical_y(),
                "w": m.logical_w(),
                "h": m.logical_h(),
            })
        })
        .collect();
    let mons: Vec<Value> = monitors
        .iter()
        .map(|m| json!({"index": m.index, "name": m.name, "x": m.logical_x(), "y": m.logical_y(), "w": m.logical_w(), "h": m.logical_h()}))
        .collect();
    json!({
        "available": true,
        "x": primary.logical_x(),
        "y": primary.logical_y(),
        "w": primary.logical_w(),
        "h": primary.logical_h(),
        "width": primary.logical_w(),
        "height": primary.logical_h(),
        "logical": {
            "x": primary.logical_x(),
            "y": primary.logical_y(),
            "w": primary.logical_w(),
            "h": primary.logical_h(),
        },
        "monitor": primary.index,
        "name": primary.name,
        "monitors": mons,
        "areas": areas,
    })
}

fn workspaces_json(state: &State) -> Value {
    let active_idx = active_workspace_index();
    let raw = ipc::json("j/workspaces")
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut by_idx: BTreeMap<i64, String> = BTreeMap::new();
    let mut max_idx = active_idx;
    for ws in &raw {
        let Some(id) = ws["id"].as_i64() else { continue };
        if id < 1 {
            continue;
        }
        let idx = id - 1;
        max_idx = max_idx.max(idx);
        let name = state
            .workspace_names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| ws["name"].as_str().unwrap_or(&id.to_string()).to_owned());
        by_idx.insert(idx, name);
    }
    let count = (max_idx + 1).max(1);
    let mut list = Vec::with_capacity(count as usize);
    for idx in 0..count {
        let name = by_idx.remove(&idx).unwrap_or_else(|| {
            state
                .workspace_names
                .get(&(idx + 1))
                .cloned()
                .unwrap_or_else(|| (idx + 1).to_string())
        });
        list.push(json!({
            "index": idx,
            "active": idx == active_idx,
            "name": name,
        }));
    }
    json!({"workspaces": list, "active": active_idx, "count": count})
}

fn activate_panel_action(bus: &gio::DBusConnection, action: &str) {
    let _ = bus.call(
        Some(PANEL_ID),
        "/io/github/win11shell/Panel",
        "org.gtk.Actions",
        "Activate",
        Some(&(action, Vec::<glib::Variant>::new(), HashMap::<String, glib::Variant>::new()).to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1500,
        gio::Cancellable::NONE,
        |_| {},
    );
}

fn activate_start(bus: &gio::DBusConnection) {
    let _ = bus.call(
        Some(START_ID),
        "/io/github/win11shell/Start",
        "org.freedesktop.Application",
        "Activate",
        Some(&(HashMap::<String, glib::Variant>::new(),).to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1500,
        gio::Cancellable::NONE,
        |_| {},
    );
}

fn backdrop_windows(pids: &HashSet<u64>, monitors: &[Monitor]) -> Vec<Value> {
    let mut out = Vec::with_capacity(pids.len() * (4 + monitors.len()));
    for &pid in pids {
        for kind in ["taskbar", "start", "flyout", "window"] {
            out.push(json!({"pid": pid, "kind": kind, "blur": true}));
        }
        for m in monitors.iter().filter(|m| !m.primary) {
            out.push(json!({"pid": pid, "kind": "taskbar-secondary", "monitor": m.index, "blur": true}));
        }
    }
    out
}

fn ensure_strut(monitors: &[Monitor], state: &mut State) {
    // Fullscreen panel layer surface spans all 4 edges so Hyprland addreserved reserves the 48 px bar cleanly.
    for m in monitors {
        let want = if m.primary { BAR_HEIGHT } else { 0 };
        if state.reserved_applied.get(&m.name).copied() != Some(want) {
            let _ = ipc::request(&format!("keyword monitor {},addreserved,0,{want},0,0", m.name));
            state.reserved_applied.insert(m.name.clone(), want);
        }
    }
}

fn capture_thumbnails(args: &Value, state: &State) -> Value {
    let Some(grim) = crate::tools::system_tool("grim").filter(|p| p.is_file()) else {
        return json!({"supported": false, "thumbnails": {}});
    };
    let max_w = args["width"].as_i64().unwrap_or(320).clamp(80, 640);
    let max_h = args["height"].as_i64().unwrap_or(200).clamp(60, 480);
    let filter: Option<HashSet<String>> = args["ids"].as_array().map(|arr| {
        arr.iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    });
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("win11-hypr-thumbs");
    if std::fs::create_dir_all(&dir).is_err() {
        return json!({"supported": false, "thumbnails": {}});
    }
    let (windows, active_ws, _) = windows_snapshot(state);
    let mut out = serde_json::Map::new();
    for w in &windows {
        let Some(id) = w["id"].as_str() else { continue };
        if let Some(ref set) = filter
            && !set.contains(id)
        {
            continue;
        }
        if w["minimized"] == true || w["workspace"].as_i64() != Some(active_ws) {
            continue;
        }
        let (x, y, ww, wh) = (
            w["x"].as_i64().unwrap_or(0),
            w["y"].as_i64().unwrap_or(0),
            w["w"].as_i64().unwrap_or(0),
            w["h"].as_i64().unwrap_or(0),
        );
        if ww <= 8 || wh <= 8 {
            continue;
        }
        let safe_id: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let path = dir.join(format!("{safe_id}.png"));
        let geom = format!("{x},{y} {ww}x{wh}");
        let Ok(out_cmd) = std::process::Command::new(&grim)
            .args(["-t", "png", "-l", "1", "-g", &geom])
            .arg(&path)
            .output()
        else {
            continue;
        };
        if !out_cmd.status.success() {
            continue;
        }
        if let Ok(pb) = gdk_pixbuf::Pixbuf::from_file(&path) {
            let sw = pb.width().max(1) as f64;
            let sh = pb.height().max(1) as f64;
            let scale = (max_w as f64 / sw).min(max_h as f64 / sh).min(1.0);
            let tw = (sw * scale).round().max(1.0) as i32;
            let th = (sh * scale).round().max(1.0) as i32;
            if let Some(scaled) = pb.scale_simple(tw, th, gdk_pixbuf::InterpType::Bilinear) {
                let _ = scaled.savev(&path, "png", &[]);
                out.insert(
                    id.to_owned(),
                    json!({"path": path, "width": tw, "height": th, "seq": 1}),
                );
            }
        }
    }
    json!({"supported": true, "thumbnails": out})
}

fn snap_window(addr: &str, edge: &str, monitors: &[Monitor], client: Option<&Value>) -> Result<(), String> {
    let mon_id = client.and_then(|c| c["monitor"].as_i64()).unwrap_or(0);
    let m = monitors
        .iter()
        .find(|m| m.index == mon_id)
        .or_else(|| monitors.first())
        .ok_or_else(|| "Geen monitor gevonden".to_owned())?;
    let work_h = m.h - if m.primary { BAR_HEIGHT } else { 0 };
    let half_w = (m.w / 2).max(100);
    let half_h = (work_h / 2).max(100);
    let (x, y, w, h) = match edge {
        "left" => (m.x, m.y, half_w, work_h),
        "right" => (m.x + half_w, m.y, m.w - half_w, work_h),
        "top" => (m.x, m.y, m.w, half_h),
        "bottom" => (m.x, m.y + half_h, m.w, work_h - half_h),
        "top-left" => (m.x, m.y, half_w, half_h),
        "top-right" => (m.x + half_w, m.y, m.w - half_w, half_h),
        "bottom-left" => (m.x, m.y + half_h, half_w, work_h - half_h),
        "bottom-right" => (m.x + half_w, m.y + half_h, m.w - half_w, work_h - half_h),
        "maximize" => {
            ipc::dispatch(&format!("focuswindow address:{addr}"))?;
            return ipc::dispatch("fullscreen 1");
        }
        _ => return Err(format!("Onbekende snap-richting: {edge}")),
    };
    let is_floating = client.and_then(|c| c["floating"].as_bool()).unwrap_or(false);
    let mut cmds = Vec::new();
    if !is_floating {
        cmds.push(format!("dispatch togglefloating address:{addr}"));
    }
    cmds.push(format!("dispatch movewindowpixel exact {x} {y},address:{addr}"));
    cmds.push(format!("dispatch resizewindowpixel exact {w} {h},address:{addr}"));
    cmds.push(format!("dispatch focuswindow address:{addr}"));
    ipc::batch(&cmds).ok_or_else(|| "Hyprland batch mislukt".to_owned())?;
    Ok(())
}

fn find_client<'a>(clients: &'a [Value], id: &str) -> Option<&'a Value> {
    clients.iter().find(|c| {
        c["address"]
            .as_str()
            .is_some_and(|addr| addr.eq_ignore_ascii_case(id))
    })
}

fn is_special_minimized(client: &Value) -> bool {
    let ws_name = client["workspace"]["name"].as_str().unwrap_or("");
    ws_name.starts_with("special:minimized") || ws_name.starts_with("special:desktop")
}

impl Bridge {
    fn emit(&self, name: &str, data: &Value) {
        let _ = self.bus.emit_signal(
            None,
            OBJECT_PATH,
            INTERFACE,
            "Event",
            Some(&(name, data.to_string()).to_variant()),
        );
    }

    fn sync_and_emit(&self) {
        let monitors = query_monitors();
        let (win_fp, win_payload, focus_id, focus_changed, mon_fp, panel_geo, mons_json, desk_geo) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            ensure_strut(&monitors, &mut st);
            let (windows, active_workspace, active_addr) = windows_snapshot(&st);
            let win_payload = json!({"windows": windows, "activeWorkspace": active_workspace});
            let win_fp = win_payload.to_string();
            let focus_changed = st.last_focused != active_addr;
            if focus_changed {
                st.last_focused = active_addr.clone();
                if active_addr.is_some() {
                    st.start_open = false;
                }
            }
            let panel_geo = geometry_for_panel(&monitors);
            let mons_json = monitors_json(&monitors, true);
            let desk_geo = desktop_geometry_json(&monitors);
            let mon_fp = mons_json.to_string();
            let win_changed = win_fp != st.last_windows_fp;
            if win_changed {
                st.last_windows_fp = win_fp.clone();
            }
            let mon_changed = mon_fp != st.last_monitors_fp;
            if mon_changed {
                st.last_monitors_fp = mon_fp.clone();
            }
            (
                win_changed,
                win_payload,
                active_addr,
                focus_changed,
                mon_changed,
                panel_geo,
                mons_json,
                desk_geo,
            )
        };
        if win_fp {
            self.emit("windows.changed", &win_payload);
        }
        if focus_changed {
            self.emit("windows.focused", &json!({"id": focus_id}));
        }
        if mon_fp {
            self.emit("panel.geometry", &panel_geo);
            self.emit("panel.monitors", &mons_json);
            self.emit("desktop.geometry", &desk_geo);
        }
    }

    fn call(&self, method: &str, args: Value) -> String {
        match method {
            "shell.info" => {
                let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                ok(json!({
                    "mode": "hyprland",
                    "compositor": "hyprland",
                    "layerShell": st.layer_shell,
                    "nativeWindows": true,
                    "nativePanel": true,
                    "panelAppId": PANEL_ID,
                    "startFocused": st.start_open,
                    "panelFocused": st.panel_focused,
                    "panelSearch": st.panel_search,
                }))
            }
            "panel.geometry" => ok(geometry_for_panel(&query_monitors())),
            "panel.monitors" => ok(monitors_json(&query_monitors(), true)),
            "desktop.geometry" => ok(desktop_geometry_json(&query_monitors())),
            "desktop.ready" => {
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.desktop_ready = true;
                    if args["layerShell"].as_bool() == Some(true) {
                        st.layer_shell = true;
                    }
                }
                self.emit("desktop.changed", &json!({"present": true}));
                ok(json!({"ok": true, "ready": true, "present": true}))
            }
            "panel.keyboard" => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.panel_focused = args["exclusive"] == true;
                st.panel_search = args["search"] == true;
                ok(json!({"ok": true}))
            }
            "panel.taskbarPopover" => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.panel_focused = args["open"] == true;
                ok(json!({"ok": true}))
            }
            "panel.inputChanged" | "windows.setIconRects" | "apps.activationToken" => {
                ok(json!({"ok": true}))
            }
            "panel.toggleStart" => {
                activate_start(&self.bus);
                ok(json!({"ok": true}))
            }
            "panel.openTaskView" => {
                activate_panel_action(&self.bus, "panel-taskview");
                ok(json!({"ok": true}))
            }
            "panel.power" => {
                activate_panel_action(&self.bus, "panel-power");
                ok(json!({"ok": true}))
            }
            "panel.recordingStatus" => ok(json!({"active": false, "sharing": false})),
            "panel.stopRecording" => ok(json!({"ok": true})),
            "nativeBackdrop.configure" => {
                let pid = args["pid"].as_u64().unwrap_or(0);
                let windows = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if args["layerShell"].as_bool() == Some(true) {
                        st.layer_shell = true;
                    }
                    if args.get("blur").is_some() {
                        st.backdrop_options = args;
                    }
                    if pid > 0 {
                        st.backdrop_pids.insert(pid);
                    }
                    backdrop_windows(&st.backdrop_pids, &query_monitors())
                };
                ok(json!({
                    "available": true,
                    "enabled": true,
                    "blur": true,
                    "compositor": "hyprland",
                    "windows": windows,
                }))
            }
            "nativeBackdrop.start" => {
                let open = match args.get("open").and_then(Value::as_bool) {
                    Some(b) => b,
                    None => args["phase"].as_str() == Some("open"),
                };
                let windows = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.start_open = open;
                    backdrop_windows(&st.backdrop_pids, &query_monitors())
                };
                self.emit("nativeBackdrop.changed", &json!({"available": true, "enabled": true, "blur": true, "windows": windows}));
                ok(json!({"ok": true}))
            }
            "nativeBackdrop.flyout" => ok(json!({"ok": true})),
            "windows.list" => {
                let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let (windows, active_workspace, _) = windows_snapshot(&st);
                ok(json!({"supported": true, "windows": windows, "activeWorkspace": active_workspace}))
            }
            "windows.clones" => ok(json!({"supported": false, "cloned": []})),
            "windows.thumbnails" => {
                let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                ok(capture_thumbnails(&args, &st))
            }
            "windows.focus" | "windows.restore" => {
                let Some(id) = args["id"].as_str() else {
                    return err("bad_args", "Venster-id ontbreekt.");
                };
                let clients = ipc::json("j/clients")
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let client = find_client(&clients, id);
                let addr = client
                    .and_then(|c| c["address"].as_str())
                    .unwrap_or(id)
                    .to_owned();
                let is_special = client.is_some_and(is_special_minimized);
                let stored_ws = {
                    let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.minimized_from
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&addr))
                        .map(|(_, v)| *v)
                        .filter(|ws| *ws > 0)
                };
                let active_ws = active_workspace_index() + 1;
                let ws_dest = stored_ws.unwrap_or(active_ws);
                if is_special || stored_ws.is_some() {
                    let moved = ipc::dispatch(&format!("movetoworkspace {ws_dest},address:{addr}"));
                    if moved.is_err() {
                        let _ = ipc::dispatch(&format!("movetoworkspacesilent {ws_dest},address:{addr}"));
                        let _ = ipc::dispatch(&format!("workspace {ws_dest}"));
                    }
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.minimized_from.retain(|k, _| !k.eq_ignore_ascii_case(&addr));
                    st.show_desktop_hidden.retain(|(k, _)| !k.eq_ignore_ascii_case(&addr));
                }
                if let Err(e) = ipc::dispatch(&format!("focuswindow address:{addr}")) {
                    self.sync_and_emit();
                    return err("not_found", &e);
                }
                let _ = ipc::dispatch("bringactivetotop");
                self.sync_and_emit();
                ok(json!({"ok": true}))
            }
            "windows.minimize" => {
                let Some(id) = args["id"].as_str() else {
                    return err("bad_args", "Venster-id ontbreekt.");
                };
                let clients = ipc::json("j/clients")
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let client = find_client(&clients, id);
                let addr = client
                    .and_then(|c| c["address"].as_str())
                    .unwrap_or(id)
                    .to_owned();
                let current_ws = client
                    .and_then(|c| c["workspace"]["id"].as_i64())
                    .filter(|ws| *ws > 0)
                    .unwrap_or_else(|| active_workspace_index() + 1);
                if let Err(e) = ipc::dispatch(&format!("movetoworkspacesilent special:minimized,address:{addr}")) {
                    return err("error", &e);
                }
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.minimized_from.retain(|k, _| !k.eq_ignore_ascii_case(&addr));
                    st.minimized_from.insert(addr, current_ws);
                }
                self.sync_and_emit();
                ok(json!({"ok": true}))
            }
            "windows.close" => {
                let Some(id) = args["id"].as_str() else {
                    return err("bad_args", "Venster-id ontbreekt.");
                };
                if let Err(e) = ipc::dispatch(&format!("closewindow address:{id}")) {
                    return err("error", &e);
                }
                ok(json!({"ok": true}))
            }
            "windows.maximize" | "windows.toggleMaximize" => {
                let Some(id) = args["id"].as_str() else {
                    return err("bad_args", "Venster-id ontbreekt.");
                };
                let _ = ipc::dispatch(&format!("focuswindow address:{id}"));
                let _ = ipc::dispatch("fullscreen 1");
                ok(json!({"ok": true}))
            }
            "windows.setPinned" => {
                let Some(id) = args["id"].as_str() else {
                    return err("bad_args", "Venster-id ontbreekt.");
                };
                if let Err(e) = ipc::dispatch(&format!("pin address:{id}")) {
                    return err("error", &e);
                }
                ok(json!({"ok": true}))
            }
            "windows.moveToWorkspace" => {
                let Some(id) = args["id"].as_str() else {
                    return err("bad_args", "Venster-id ontbreekt.");
                };
                let ws_idx = args["workspace"].as_i64().unwrap_or(0).max(0) + 1;
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.minimized_from.remove(id);
                }
                if let Err(e) = ipc::dispatch(&format!("movetoworkspacesilent {ws_idx},address:{id}")) {
                    return err("error", &e);
                }
                ok(json!({"ok": true}))
            }
            "windows.snap" => {
                let Some(id) = args["id"].as_str() else {
                    return err("bad_args", "Venster-id ontbreekt.");
                };
                let edge = args["edge"].as_str().unwrap_or("left");
                let monitors = query_monitors();
                let clients = ipc::json("j/clients")
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let client = clients.iter().find(|c| c["address"].as_str() == Some(id));
                if let Err(e) = snap_window(id, edge, &monitors, client) {
                    return err("error", &e);
                }
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.snapped.insert(id.to_owned(), edge.to_owned());
                }
                ok(json!({"ok": true}))
            }
            "windows.showDesktop" => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let prev = std::mem::take(&mut st.show_desktop_hidden);
                if prev.is_empty() {
                    let active_ws = active_workspace_index() + 1;
                    let clients = ipc::json("j/clients")
                        .and_then(|v| v.as_array().cloned())
                        .unwrap_or_default();
                    let mut moved = Vec::new();
                    let mut cmds = Vec::new();
                    for c in &clients {
                        let class = c["class"].as_str().unwrap_or("");
                        let init = c["initialClass"].as_str().unwrap_or(class);
                        if is_shell_surface(class) || is_shell_surface(init) {
                            continue;
                        }
                        if c["workspace"]["id"].as_i64() == Some(active_ws)
                            && let Some(addr) = c["address"].as_str()
                        {
                            moved.push((addr.to_owned(), active_ws));
                            st.minimized_from.insert(addr.to_owned(), active_ws);
                            cmds.push(format!("dispatch movetoworkspacesilent special:desktop,address:{addr}"));
                        }
                    }
                    if !cmds.is_empty() {
                        let _ = ipc::batch(&cmds);
                    }
                    st.show_desktop_hidden = moved;
                } else {
                    let mut cmds = Vec::new();
                    for (addr, ws) in prev {
                        st.minimized_from.remove(&addr);
                        cmds.push(format!("dispatch movetoworkspacesilent {ws},address:{addr}"));
                    }
                    if !cmds.is_empty() {
                        let _ = ipc::batch(&cmds);
                    }
                }
                self.sync_and_emit();
                ok(json!({"ok": true}))
            }
            "workspaces.list" => {
                let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                ok(workspaces_json(&st))
            }
            "workspaces.activate" => {
                let ws_id = args["index"].as_i64().unwrap_or(0).max(0) + 1;
                if let Err(e) = ipc::dispatch(&format!("workspace {ws_id}")) {
                    return err("error", &e);
                }
                ok(json!({"ok": true}))
            }
            "workspaces.create" => {
                let next_id = {
                    let raw = ipc::json("j/workspaces")
                        .and_then(|v| v.as_array().cloned())
                        .unwrap_or_default();
                    let max_id = raw
                        .iter()
                        .filter_map(|w| w["id"].as_i64())
                        .filter(|id| *id > 0)
                        .max()
                        .unwrap_or(1);
                    max_id + 1
                };
                if args["activate"] == true {
                    let _ = ipc::dispatch(&format!("workspace {next_id}"));
                }
                ok(json!({"ok": true, "index": next_id - 1}))
            }
            "workspaces.close" => {
                let idx = args["index"].as_i64().unwrap_or(0).max(0) + 1;
                let fallback = if idx > 1 { idx - 1 } else { 2 };
                let clients = ipc::json("j/clients")
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut cmds = Vec::new();
                for c in &clients {
                    if c["workspace"]["id"].as_i64() == Some(idx)
                        && let Some(addr) = c["address"].as_str()
                    {
                        cmds.push(format!("dispatch movetoworkspacesilent {fallback},address:{addr}"));
                    }
                }
                if !cmds.is_empty() {
                    let _ = ipc::batch(&cmds);
                }
                if active_workspace_index() + 1 == idx {
                    let _ = ipc::dispatch(&format!("workspace {fallback}"));
                }
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.workspace_names.remove(&idx);
                ok(json!({"ok": true}))
            }
            "workspaces.rename" => {
                let idx = args["index"].as_i64().unwrap_or(0).max(0) + 1;
                let name = args["name"].as_str().unwrap_or("").trim().to_owned();
                if !name.is_empty() {
                    let _ = ipc::dispatch(&format!("renameworkspace {idx} {name}"));
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.workspace_names.insert(idx, name);
                }
                ok(json!({"ok": true}))
            }
            _ => err("unsupported", &format!("Method niet beschikbaar onder Hyprland: {method}")),
        }
    }
}

fn interesting_event(line: &str) -> bool {
    let event = line.split(">>").next().unwrap_or("");
    matches!(
        event,
        "openwindow"
            | "closewindow"
            | "activewindow"
            | "activewindowv2"
            | "windowtitle"
            | "windowtitlev2"
            | "movewindow"
            | "movewindowv2"
            | "workspace"
            | "workspacev2"
            | "createworkspace"
            | "createworkspacev2"
            | "destroyworkspace"
            | "destroyworkspacev2"
            | "renameworkspace"
            | "changefloatingmode"
            | "fullscreen"
            | "pin"
            | "monitoradded"
            | "monitoraddedv2"
            | "monitorremoved"
            | "monitorremovedv2"
    )
}

fn spawn_event_watcher(bridge: Arc<Bridge>, stopped: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("win11-hypr-events".into())
        .spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let Some(path) = ipc::socket_path(".socket2.sock") else {
                    std::thread::sleep(Duration::from_millis(400));
                    continue;
                };
                let Ok(stream) = UnixStream::connect(&path) else {
                    std::thread::sleep(Duration::from_millis(400));
                    continue;
                };
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                while !stopped.load(Ordering::Relaxed) {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if interesting_event(&line) && !bridge.sync_queued.swap(true, Ordering::AcqRel) {
                                let b = bridge.clone();
                                glib::idle_add_once(move || {
                                    b.sync_queued.store(false, Ordering::Release);
                                    b.sync_and_emit();
                                });
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        })
        .ok();
}

/// Start the Hyprland `GnomeBridge` D-Bus service (called via `win11-panel --hypr-bridge`).
pub(crate) fn run() -> Result<(), String> {
    if !ipc::available() {
        return Err("Geen actieve Hyprland-sessie gevonden (HYPRLAND_INSTANCE_SIGNATURE ontbreekt).".into());
    }
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .map_err(|e| format!("D-Bus sessiebus onbereikbaar: {e}"))?;
    let node = gio::DBusNodeInfo::for_xml(BRIDGE_XML).map_err(|e| e.to_string())?;
    let iface = node.interfaces().into_iter().next().ok_or("Ontbrekende D-Bus interface")?;
    let bridge = Arc::new(Bridge {
        bus: bus.clone(),
        state: Mutex::new(State::default()),
        sync_queued: AtomicBool::new(false),
    });

    let b = bridge.clone();
    let _reg = bus
        .register_object(
            OBJECT_PATH,
            &iface,
            move |_, _, _, _, method, params, invocation| {
                if method == "Call" {
                    let m = params.child_value(0).get::<String>().unwrap_or_default();
                    let a = params.child_value(1).get::<String>().unwrap_or_else(|| "{}".into());
                    let args = serde_json::from_str(&a).unwrap_or(Value::Null);
                    let reply = b.call(&m, args);
                    invocation.return_value(Some(&(reply,).to_variant()));
                } else {
                    invocation.return_dbus_error(
                        "org.freedesktop.DBus.Error.UnknownMethod",
                        "Unknown method",
                    );
                }
            },
            |_, _, _, _, _| ().to_variant(),
            |_, _, _, _, _, _| false,
        )
        .map_err(|e| format!("Kan {OBJECT_PATH} niet registreren: {e}"))?;

    // RequestName flags: DBUS_NAME_FLAG_REPLACE_EXISTING (2) | DBUS_NAME_FLAG_DO_NOT_QUEUE (4)
    let _ = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&(SERVICE, 4u32).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    );

    let main_loop = glib::MainLoop::new(None, false);
    let stopped = Arc::new(AtomicBool::new(false));
    bridge.sync_and_emit();
    spawn_event_watcher(bridge, stopped.clone());
    main_loop.run();
    stopped.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

            #[test]
    fn parses_hypr_monitors_with_scale_and_primary() {
        let raw = vec![
            json!({"id": 0, "name": "DP-1", "x": 0, "y": 0, "width": 3840, "height": 2160, "scale": 2.0, "focused": true}),
            json!({"id": 1, "name": "HDMI-A-1", "x": 1920, "y": 0, "width": 1920, "height": 1080, "scale": 2.0, "focused": false, "transform": 1}),
            json!({"id": 2, "name": "eDP-1", "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0, "disabled": true}),
        ];
        let mons = parse_monitors(&raw);
        assert_eq!(mons.len(), 2);
        assert!(mons[0].primary);
        assert_eq!(mons[0].logical_w(), 1920);
        assert_eq!(mons[0].logical_h(), 1080);
        assert!(!mons[1].primary);
        // x is already logical in Hyprland j/monitors (must not be divided by scale).
        assert_eq!(mons[1].logical_x(), 1920);
        // transform=1 (90 deg) swaps logical width and height.
        assert_eq!(mons[1].logical_w(), 540);
        assert_eq!(mons[1].logical_h(), 960);
        let pj = geometry_for_panel(&mons);
        assert_eq!(pj["name"], "DP-1");
        let mj = monitors_json(&mons, true);
        assert_eq!(mj["monitors"][1]["name"], "HDMI-A-1");
        assert_eq!(mj["monitors"][1]["logical"]["x"], 1920);
        let dj = desktop_geometry_json(&mons);
        assert_eq!(dj["areas"][1]["name"], "HDMI-A-1");
        assert_eq!(dj["areas"][1]["w"], 540);
    }

    #[test]
    fn normalizes_clients_and_filters_winpoint_surfaces() {
        let minimized = HashMap::from([("0x2".to_owned(), 2i64)]);
        let snapped = HashMap::new();
        let names = HashMap::new();
        let panel = json!({"address": "0x1", "class": PANEL_ID, "initialClass": PANEL_ID, "workspace": {"id": 1, "name": "1"}, "mapped": true});
        assert!(normalize_client(&panel, None, &minimized, &snapped, &names, 0).is_none());

        let app = json!({
            "address": "0x2",
            "class": "firefox",
            "initialClass": "firefox",
            "title": "Docs",
            "pid": 4321,
            "workspace": {"id": -99, "name": "special:minimized"},
            "at": [100, 120],
            "size": [1200, 800],
            "fullscreen": 1,
            "pinned": false,
            "monitor": 0,
            "mapped": true
        });
        let parsed = normalize_client(&app, Some("0x2"), &minimized, &snapped, &names, 0).unwrap();
        assert_eq!(parsed["minimized"], true);
        assert_eq!(parsed["workspace"], 1);
        assert_eq!(parsed["maximized"], true);
        assert_eq!(parsed["focused"], false);
        assert_eq!(parsed["appId"], "firefox");
    }

    #[test]
    fn recognizes_hypr_socket2_window_events() {
        assert!(interesting_event("openwindow>>0x1,1,kitty,bash"));
        assert!(interesting_event("activewindowv2>>0xabc"));
        assert!(interesting_event("workspacev2>>2,2"));
        assert!(!interesting_event("bell>>0x1"));
    }
}
