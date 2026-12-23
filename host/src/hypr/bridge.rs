//! D-Bus `io.github.win11shell.GnomeBridge` server backed by Hyprland IPC.
//! Keeps WinPoint's shell, apps, backdrop, taskbar, Start, Task View and desktop working identically alongside
//! the GNOME Shell extension when running inside a Hyprland / Omarchy session.
use super::{dispatch, ipc};
use crate::gnome::{INTERFACE, OBJECT_PATH, SERVICE};
use gio::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FOCUS_BLUR_HOLD_MS: u64 = 380;
const DRAG_POLL_MS: u64 = 120;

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
      <arg type="s" name="name"/>
      <arg type="s" name="dataJson"/>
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
    active: i64,
    reserved: [i64; 4],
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
    // Hyprland materializes empty workspaces only on activation or first use.
    pending_workspaces: HashSet<i64>,
    last_workspaces: Value,
    snapped: HashMap<String, String>,
    backdrop_options: Value,
    backdrop_pids: HashSet<u64>,
    app_backdrop_pids: HashSet<u64>,
    app_blur_hold: HashMap<u64, Instant>,
    last_focused_app_pid: Option<u64>,
    dragged_app: Option<(u64, String)>,
    drag_poll_pending: bool,
    last_backdrop_windows: Value,
    backdrop_serial: i64,
    flyout_rects: BTreeMap<String, Vec<[i64; 4]>>,
    clone_surfaces: BTreeMap<String, (i64, f64, f64, Vec<(String, f64, f64, f64, f64)>)>,
    thumb_seq: u64,
    desktop_ready: bool,
    panel_focused: bool,
    panel_search: bool,
    start_open: bool,
    layer_shell: bool,
    last_focused: Option<String>,
    last_windows_fp: String,
    last_monitors_fp: String,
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
        "steam" | "Steam" => "steam.desktop",
        id if id.starts_with("chrome-discord.com__channels_@me-") => "Discord.desktop",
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
    parse_layout(raw, preferred_output().as_deref())
}

/// The output the taskbar's clock and tray, Start and the desktop icons belong on: the one made the main display
/// in Settings › Display (Windows' "Make this my main display", settings display.mainOutput), else
/// $WINPOINT_PRIMARY_OUTPUT. Hyprland itself has no main display; without either, `parse_layout` takes the
/// output at 0,0.
fn preferred_output() -> Option<String> {
    chosen_output(&crate::i18n::config_dir())
        .or_else(|| std::env::var("WINPOINT_PRIMARY_OUTPUT").ok().filter(|name| !name.is_empty()))
}

/// display.mainOutput in the settings.json of `dir`; the file is read again only when it changed (every Hyprland
/// event asks).
fn chosen_output(dir: &std::path::Path) -> Option<String> {
    type Cache = Option<(std::path::PathBuf, std::time::SystemTime, Option<String>)>;
    static CACHE: Mutex<Cache> = Mutex::new(None);
    let path = dir.join("settings.json");
    let Ok(changed) = std::fs::metadata(&path).and_then(|meta| meta.modified()) else {
        return None;
    };
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((known, when, name)) = cache.as_ref()
        && *known == path
        && *when == changed
    {
        return name.clone();
    }
    let name = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|settings| settings["display"]["mainOutput"].as_str().map(str::to_owned))
        .filter(|name| !name.is_empty());
    *cache = Some((path, changed, name.clone()));
    name
}

/// The name of the main display among Hyprland's `j/monitors` (display.list marks it for Settings).
pub(crate) fn main_output(raw: &[Value]) -> Option<String> {
    parse_monitors(raw).into_iter().find(|m| m.primary).map(|m| m.name)
}

fn parse_layout(raw: &[Value], preferred: Option<&str>) -> Vec<Monitor> {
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
            let active = m["activeWorkspace"]["id"].as_i64().unwrap_or(0);
            let reserved = std::array::from_fn(|i| m["reserved"][i].as_i64().unwrap_or(0).max(0));
            Some(Monitor {
                index,
                name,
                primary: false,
                active,
                reserved,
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
        // Keep the user's output stable when the pointer or focused workspace changes.
        let primary_pos = monitors.iter().position(|m| Some(m.name.as_str()) == preferred)
            .or_else(|| monitors.iter().position(|m| m.x == 0 && m.y == 0))
            .or_else(|| monitors.iter().enumerate().min_by_key(|(_, m)| (m.x, m.y)).map(|(i, _)| i))
            .unwrap_or(0);
        for (i, m) in monitors.iter_mut().enumerate() {
            m.primary = i == primary_pos;
        }
    }
    monitors
}

/// The pointer (hyprctl cursorpos, layout coordinates) and where it is on the monitor under it. The desktop asks
/// when a drag comes in: Hyprland puts a drag's entry at the middle of a layer surface (wl_data_device.enter
/// 640,400 on a 1280×800 monitor, wherever the pointer was), and a file let go before the next motion landed there.
fn pointer_on(monitors: &[Monitor], at: &Value) -> Option<Value> {
    let (x, y) = (at["x"].as_f64()?, at["y"].as_f64()?);
    let m = monitors.iter().find(|m| {
        let (mx, my) = (m.logical_x() as f64, m.logical_y() as f64);
        x >= mx && y >= my && x < mx + m.logical_w() as f64 && y < my + m.logical_h() as f64
    })?;
    Some(json!({
        "x": x, "y": y, "output": m.name,
        "localX": x - m.logical_x() as f64, "localY": y - m.logical_y() as f64,
    }))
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
    if (ws_name.starts_with("special:") && !minimized)
        || (class == "steam" && c["title"].as_str().unwrap_or("").starts_with("notificationtoasts_")) {
        return None;
    }
    let workspace = if minimized {
        minimized_from
            .get(addr)
            .copied().or_else(|| original_workspace(c))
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
    if app_id.starts_with("chrome-discord.com__channels_@me-") { icon = "omarchy-discord".into(); }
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

// Keep the origin across a bridge restart. Omarchy uses the same tags
// for its dock, even if the original workspace is not currently visible.
fn minimize(addr: &str, workspace: i64, old: Option<i64>) -> Result<(), String> {
    if dispatch::lua() && std::path::Path::new("/usr/bin/omarchy").is_file() {
        if let Some(previous) = old.filter(|n| *n != workspace) {
            dispatch::origin_tag(addr, previous, false)?;
        }
        dispatch::origin_tag(addr, workspace, true)?;
    }
    dispatch::move_to(addr, "special:minimized")
}

fn original_workspace(c: &Value) -> Option<i64> {
    c["tags"].as_array()?.iter().find_map(|tag|
        tag.as_str()?.strip_prefix("omarchy-minimized-from-")?.parse::<i64>().ok().filter(|n| *n > 0))
}

// Hyprland has a current workspace per monitor. GNOME has a single global one.
// Preserve the real ID for Task View and add an explicit flag for the taskbar.
fn assign_output(w: &mut Value, monitors: &[Monitor]) {
    let ws = w["workspace"].as_i64().unwrap_or(-1) + 1;
    let visible = monitors.iter().find(|m| m.active > 0 && m.active == ws);
    if w["minimized"] == true && let Some(m) = visible {
        w["monitor"] = json!(m.index);
    }
    if monitors.iter().any(|m| m.active > 0) {
        w["onActiveOutputWorkspace"] = json!(visible.is_some() || w["pinned"] == true);
    }
}

fn windows_snapshot(state: &State, monitors: &[Monitor]) -> (Vec<Value>, i64, Option<String>) {
    let active_ws_idx = active_workspace_index();
    let active_addr = ipc::json("j/activewindow")
        .and_then(|v| v["address"].as_str().map(str::to_owned))
        .filter(|s| !s.is_empty() && s != "0x0");
    let clients = ipc::json("j/clients")
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut windows = Vec::with_capacity(clients.len());
    for c in &clients {
        let local = monitors.iter().find(|m| Some(m.index) == c["monitor"].as_i64())
            .map(|m| m.active).filter(|id| *id > 0).map(|id| id - 1).unwrap_or(active_ws_idx);
        if let Some(mut w) = normalize_client(
            c,
            active_addr.as_deref(),
            &state.minimized_from,
            &state.snapped,
            &state.workspace_names,
            local,
        ) {
            assign_output(&mut w, monitors);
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

fn workspaces_json(state: &mut State, active_idx: i64) -> Value {
    let raw = ipc::json("j/workspaces");
    let list = raw.as_ref().and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    workspace_snapshot(state, active_idx, list)
}

// Output assignments can be sparse (e.g. 1 on DP and 11 on HDMI).
// Preserve these IDs for dispatch, without inventing every desktop in between.
fn workspace_snapshot(state: &mut State, active_idx: i64, raw: &[Value]) -> Value {
    let mut names = BTreeMap::new();
    for ws in raw {
        let Some(id) = ws["id"].as_i64().filter(|id| *id > 0) else { continue };
        names.insert(id, ws["name"].as_str().unwrap_or("").to_owned());
        state.pending_workspaces.remove(&id);
    }
    names.entry(active_idx + 1).or_default();
    for id in &state.pending_workspaces {
        names.entry(*id).or_default();
    }
    let list: Vec<_> = names.into_iter().map(|(id, name)| {
        let name = state.workspace_names.get(&id).cloned().unwrap_or(name);
        let label = if name.is_empty() || name == id.to_string() { id.to_string() } else { name };
        json!({"index": id - 1, "active": id - 1 == active_idx, "name": label})
    }).collect();
    json!({"workspaces": list, "active": active_idx, "count": list.len()})
}

fn free_workspace(snapshot: &Value) -> i64 {
    let mut candidate = snapshot["active"].as_i64().unwrap_or(0) + 2;
    if let Some(spaces) = snapshot["workspaces"].as_array() {
        for ws in spaces {
            if ws["index"].as_i64() == Some(candidate - 1) {
                candidate += 1;
            }
        }
    }
    candidate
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
        "org.gtk.Actions",
        "Activate",
        Some(&("start-toggle", Vec::<glib::Variant>::new(), HashMap::<String, glib::Variant>::new()).to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1500,
        gio::Cancellable::NONE,
        |_| {},
    );
}

fn backdrop_windows(pids: &HashSet<u64>, monitors: &[Monitor]) -> Vec<Value> {
    let mut out = Vec::with_capacity(pids.len() * (3 + monitors.len()));
    for &pid in pids {
        for kind in ["taskbar", "start", "flyout"] {
            out.push(json!({"pid": pid, "kind": kind, "blur": true}));
        }
        for m in monitors.iter().filter(|m| !m.primary) {
            out.push(json!({"pid": pid, "kind": "taskbar-secondary", "monitor": m.index, "blur": true}));
        }
    }
    out
}

fn win11_runtime_dir() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() })))
        .join("winp-gnome")
}

fn write_flyout_rects(rects: &BTreeMap<String, Vec<[i64; 4]>>) {
    let dir = win11_runtime_dir();
    let _ = std::fs::create_dir_all(&dir);
    let mut body = String::new();
    for list in rects.values() {
        for &[x, y, w, h] in list {
            use std::fmt::Write;
            let _ = writeln!(body, "{x} {y} {w} {h}");
        }
    }
    let tmp = dir.join(format!("flyout-rects.txt.{}.tmp", std::process::id()));
    let dest = dir.join("flyout-rects.txt");
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, &dest);
    }
}

fn clones_ready() -> bool {
    let path = win11_runtime_dir().join("clones-ready");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(pid) = raw.trim().parse::<u32>() else {
        return false;
    };
    pid > 0 && std::path::Path::new(&format!("/proc/{pid}")).exists()
}

fn write_clone_slots(surfaces: &BTreeMap<String, (i64, f64, f64, Vec<(String, f64, f64, f64, f64)>)>) {
    let dir = win11_runtime_dir();
    let _ = std::fs::create_dir_all(&dir);
    let dest = dir.join("clone-slots.txt");
    if surfaces.is_empty() {
        let _ = std::fs::remove_file(&dest);
        return;
    }
    let mut body = String::new();
    for (name, (mon_idx, pw, ph, slots)) in surfaces {
        if slots.is_empty() {
            continue;
        }
        use std::fmt::Write;
        let _ = writeln!(body, "surface {name} {mon_idx} {pw:.2} {ph:.2}");
        for (id, x, y, w, h) in slots {
            let _ = writeln!(body, "{id} {x:.2} {y:.2} {w:.2} {h:.2}");
        }
    }
    if body.is_empty() {
        let _ = std::fs::remove_file(&dest);
        return;
    }
    let tmp = dir.join(format!("clone-slots.txt.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, &dest);
    }
}

fn set_clones(args: &Value, state: &mut State) -> Value {
    if !clones_ready() {
        return json!({"supported": false, "cloned": []});
    }
    let surface = match args["surface"].as_str() {
        Some("taskbar") => "taskbar",
        Some("taskview") => "taskview",
        _ => return json!({"supported": false, "cloned": []}),
    };
    let raw = match args["slots"].as_array() {
        Some(arr) if !arr.is_empty() => arr,
        _ => {
            state.clone_surfaces.remove(surface);
            write_clone_slots(&state.clone_surfaces);
            return json!({"supported": true, "cloned": []});
        }
    };
    let (windows, _, _) = windows_snapshot(state, &query_monitors());
    let valid_ids: HashSet<&str> = windows.iter().filter_map(|w| w["id"].as_str()).collect();
    let mut slots = Vec::new();
    let mut cloned = Vec::new();
    for s in raw.iter().take(64) {
        let Some(id) = s["id"].as_str() else { continue };
        let (x, y, w, h) = (
            s["x"].as_f64().unwrap_or(f64::NAN),
            s["y"].as_f64().unwrap_or(f64::NAN),
            s["w"].as_f64().unwrap_or(f64::NAN),
            s["h"].as_f64().unwrap_or(f64::NAN),
        );
        if ![x, y, w, h].iter().all(|v| v.is_finite()) || w < 16.0 || h < 12.0 {
            continue;
        }
        if !valid_ids.contains(id) {
            continue;
        }
        slots.push((id.to_owned(), x, y, w, h));
        cloned.push(id.to_owned());
    }
    if slots.is_empty() {
        state.clone_surfaces.remove(surface);
    } else {
        let mon_idx = args["monitor"].as_i64().unwrap_or(-1);
        let pw = args["size"]["w"].as_f64().unwrap_or(0.0);
        let ph = args["size"]["h"].as_f64().unwrap_or(0.0);
        state.clone_surfaces.insert(surface.to_owned(), (mon_idx, pw, ph, slots));
    }
    write_clone_slots(&state.clone_surfaces);
    json!({"supported": true, "cloned": cloned})
}

fn focused_app_pid(windows: &[Value]) -> Option<u64> {
    windows.iter().find_map(|w| {
        if w["focused"] != true {
            return None;
        }
        let app_id = w["appId"].as_str().unwrap_or("");
        if app_id == "io.github.win11shell.Search" {
            return None;
        }
        w["pid"].as_u64().filter(|&p| p > 0)
    })
}

fn dragged_address(reply: Option<&Value>) -> Option<&str> {
    reply?["address"].as_str().filter(|s| !s.is_empty() && *s != "0x0")
}

fn dragged_app_window<'a>(windows: &'a [Value], address: &str, registered: &HashSet<u64>) -> Option<(u64, &'a str)> {
    let w = windows.iter().find(|w| w["id"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(address)))?;
    let pid = w["pid"].as_u64()?;
    if !registered.contains(&pid) || w["minimized"] == true || w["appId"] == "io.github.win11shell.Search" {
        return None;
    }
    Some((pid, w["title"].as_str().unwrap_or("")))
}

fn backdrop_windows_with_apps(
    shell_pids: &HashSet<u64>,
    app_pids: &HashSet<u64>,
    focused_pid: Option<u64>,
    moving: Option<(u64, &str)>,
    hold: &HashMap<u64, Instant>,
    now: Instant,
    monitors: &[Monitor],
) -> Vec<Value> {
    let mut out = backdrop_windows(shell_pids, monitors);
    let mut pids: Vec<u64> = app_pids.iter().copied().collect();
    pids.sort_unstable();
    for pid in pids {
        let title = moving.filter(|(moving_pid, _)| *moving_pid == pid).map(|(_, title)| title);
        let blur = title.is_some() || focused_pid == Some(pid) || hold.get(&pid).is_some_and(|until| *until > now);
        let mut entry = json!({"pid": pid, "kind": "window", "blur": blur});
        if let Some(title) = title {
            entry["movingTitle"] = json!(title);
        }
        out.push(entry);
    }
    out
}

struct BackdropUpdate {
    data: Value,
    notify: bool,
    schedule_hold: bool,
    schedule_drag: bool,
}

impl State {
    fn read_backdrop(&mut self, windows: &[Value], monitors: &[Monitor], force_notify: bool) -> BackdropUpdate {
        let drag = if self.app_backdrop_pids.is_empty() { None } else { ipc::json("j/winpoint-draggedwindow") };
        self.update_backdrop(windows, monitors, dragged_address(drag.as_ref()), Instant::now(), force_notify)
    }

    // A configure or Start call can see the new focus before the socket event arrives.
    // Commit the transition once, regardless of which entry point observed it first.
    fn update_backdrop(&mut self, windows: &[Value], monitors: &[Monitor], address: Option<&str>, now: Instant, force_notify: bool) -> BackdropUpdate {
        let registered = &self.app_backdrop_pids;
        let focused = focused_app_pid(windows).filter(|pid| registered.contains(pid));
        let moving = address.and_then(|id| dragged_app_window(windows, id, registered));
        let moving_pid = moving.map(|(pid, _)| pid);
        let previous_drag = self.dragged_app.as_ref().map(|(pid, _)| *pid);
        self.dragged_app = moving_pid.zip(address.map(str::to_owned));
        let schedule_drag = moving.is_some() && !self.drag_poll_pending;
        self.drag_poll_pending |= schedule_drag;
        self.app_blur_hold.retain(|pid, until| *until > now && registered.contains(pid));
        let focus_changed = self.last_focused_app_pid != focused;
        let mut schedule_hold = false;
        // Begin the fade only when a PID has lost both focus and the drag target.
        let active = [focused, moving_pid];
        for old in [self.last_focused_app_pid, previous_drag].into_iter().flatten() {
            if registered.contains(&old) && !active.contains(&Some(old)) {
                self.app_blur_hold.insert(old, now + Duration::from_millis(FOCUS_BLUR_HOLD_MS));
                schedule_hold = true;
            }
        }
        for pid in active.into_iter().flatten() {
            self.app_blur_hold.remove(&pid);
        }
        self.last_focused_app_pid = focused;
        let surfaces = Value::Array(backdrop_windows_with_apps(
            &self.backdrop_pids, registered, focused, moving, &self.app_blur_hold, now, monitors,
        ));
        let notify = force_notify || focus_changed || surfaces != self.last_backdrop_windows;
        if notify {
            self.last_backdrop_windows = surfaces;
            self.backdrop_serial += 1;
        }
        let data = json!({
            "available": true,
            "enabled": true,
            "blur": true,
            "startMotion": true,
            "startCloseImmediate": true,
            "generation": "hyprland",
            "serial": self.backdrop_serial,
            "windows": self.last_backdrop_windows,
        });
        BackdropUpdate { data, notify, schedule_hold, schedule_drag }
    }
}

fn capture_thumbnails(args: &Value, state: &mut State) -> Value {
    let Some(grim) = crate::tools::system_tool("grim").filter(|p| p.is_file()) else {
        return json!({"supported": false, "thumbnails": {}});
    };
    state.thumb_seq = state.thumb_seq.wrapping_add(1).max(1);
    let seq = state.thumb_seq;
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
    let (windows, active_ws, _) = windows_snapshot(state, &query_monitors());
    let mut out = serde_json::Map::new();
    for w in &windows {
        let Some(id) = w["id"].as_str() else { continue };
        if let Some(ref set) = filter
            && !set.contains(id)
        {
            continue;
        }
        if w["minimized"] == true || !w["onActiveOutputWorkspace"].as_bool().unwrap_or(w["workspace"].as_i64() == Some(active_ws)) {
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
                    json!({"path": path, "width": tw, "height": th, "seq": seq}),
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
    let [left, top, right, bottom] = m.reserved;
    let (mx, my) = (m.x + left, m.y + top);
    let work_w = (m.logical_w() - left - right).max(200);
    let work_h = (m.logical_h() - top - bottom).max(200);
    let half_w = work_w / 2;
    let half_h = (work_h / 2).max(100);
    let (x, y, w, h) = match edge {
        "left" => (mx, my, half_w, work_h),
        "right" => (mx + half_w, my, work_w - half_w, work_h),
        "top" => (mx, my, work_w, half_h),
        "bottom" => (mx, my + half_h, work_w, work_h - half_h),
        "top-left" => (mx, my, half_w, half_h),
        "top-right" => (mx + half_w, my, work_w - half_w, half_h),
        "bottom-left" => (mx, my + half_h, half_w, work_h - half_h),
        "bottom-right" => (mx + half_w, my + half_h, work_w - half_w, work_h - half_h),
        "maximize" => return dispatch::action(addr, "maximize"),
        _ => return Err(format!("Onbekende snap-richting: {edge}")),
    };
    if client.is_some_and(|c| c["fullscreen"].as_i64().unwrap_or(0) != 0) {
        dispatch::action(addr, "restore")?;
    }
    if !client.is_some_and(|c| c["floating"] == true) {
        dispatch::action(addr, "float")?;
    }
    dispatch::rect(addr, x, y, w, h)?;
    dispatch::focus(addr)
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

    fn publish_backdrop(self: &Arc<Self>, update: &BackdropUpdate) {
        if update.notify {
            self.emit("nativeBackdrop.changed", &update.data);
        }
        if update.schedule_hold {
            self.schedule_blur_hold_expiry();
        }
        if update.schedule_drag {
            self.watch_drag_end();
        }
    }

    // Releasing the pointer need not change keyboard focus. While dragging, ask
    // only for the target. Refresh the full snapshot once it changes or vanishes.
    fn watch_drag_end(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(DRAG_POLL_MS), move || {
            let Some(b) = weak.upgrade() else { return glib::ControlFlow::Break };
            {
                let mut st = b.state.lock().unwrap_or_else(|e| e.into_inner());
                let Some((_, id)) = &st.dragged_app else {
                    st.drag_poll_pending = false;
                    return glib::ControlFlow::Break;
                };
                let reply = ipc::json("j/winpoint-draggedwindow");
                if dragged_address(reply.as_ref()).is_some_and(|current| id.eq_ignore_ascii_case(current)) {
                    return glib::ControlFlow::Continue;
                }
                st.drag_poll_pending = false;
            }
            b.sync_and_emit();
            glib::ControlFlow::Break
        });
    }

    fn schedule_blur_hold_expiry(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(FOCUS_BLUR_HOLD_MS + 15), move || {
            if let Some(b) = weak.upgrade() {
                b.sync_and_emit();
            }
        });
    }

    fn sync_and_emit(self: &Arc<Self>) {
        let monitors = query_monitors();
        let (win_fp, win_payload, focus_id, focus_changed, mon_fp, panel_geo, mons_json, desk_geo, desktops, backdrop_update) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            // Do not retain an old output after another tool restored or moved a window.
            let (windows, active_workspace, active_addr) = windows_snapshot(&st, &monitors);
            st.minimized_from.retain(|id, _| windows.iter().any(|w| w["id"] == *id && w["minimized"] == true));
            st.show_desktop_hidden.retain(|(id, _)| windows.iter().any(|w| w["id"] == *id && w["minimized"] == true));
            let desktops = workspaces_json(&mut st, active_workspace);
            let changed = desktops != st.last_workspaces;
            if changed { st.last_workspaces = desktops.clone(); }
            let win_payload = json!({"windows": windows, "activeWorkspace": active_workspace});
            let win_fp = win_payload.to_string();
            let focus_changed = st.last_focused != active_addr;
            if focus_changed {
                st.last_focused = active_addr.clone();
                if active_addr.is_some() {
                    st.start_open = false;
                }
            }
            let backdrop_update = st.read_backdrop(&windows, &monitors, false);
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
                changed.then_some(desktops),
                backdrop_update,
            )
        };
        if let Some(list) = desktops {
            self.emit("workspaces.changed", &list);
        }
        if win_fp {
            self.emit("windows.changed", &win_payload);
        }
        if focus_changed {
            self.emit("windows.focused", &json!({"id": focus_id}));
        }
        self.publish_backdrop(&backdrop_update);
        if mon_fp {
            self.emit("panel.geometry", &panel_geo);
            self.emit("panel.monitors", &mons_json);
            self.emit("desktop.geometry", &desk_geo);
        }
    }

    fn call(self: &Arc<Self>, method: &str, args: Value) -> String {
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
            "pointer.position" => match ipc::json("j/cursorpos").and_then(|at| pointer_on(&query_monitors(), &at)) {
                Some(v) => ok(v),
                None => err("unavailable", "no pointer position"),
            },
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
                let monitors = query_monitors();
                let mut update = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if args["layerShell"].as_bool() == Some(true) {
                        st.layer_shell = true;
                    }
                    if pid > 0 {
                        let is_shell = args["layerShell"] == true
                            && matches!(args["kind"].as_str(), Some("panel" | "start" | "flyout"));
                        if is_shell {
                            st.backdrop_pids.insert(pid);
                        } else if args["transparency"].as_bool() != Some(false)
                            && args["highContrast"].as_bool() != Some(true)
                        {
                            // Apps get Acrylic Liquid Glass via Hyprland + winpoint-acrylic.so (animated focus fade).
                            st.app_backdrop_pids.insert(pid);
                        } else {
                            st.app_backdrop_pids.remove(&pid);
                            st.app_blur_hold.remove(&pid);
                        }
                    }
                    if args.get("blur").is_some() {
                        st.backdrop_options = args;
                    }
                    let (cur_windows, _, _) = windows_snapshot(&st, &monitors);
                    st.read_backdrop(&cur_windows, &monitors, false)
                };
                self.publish_backdrop(&update);
                update.data["compositor"] = json!("hyprland");
                ok(update.data)
            }
            "nativeBackdrop.start" => {
                let open = match args.get("open").and_then(Value::as_bool) {
                    Some(b) => b,
                    None => args["phase"].as_str() == Some("open"),
                };
                let monitors = query_monitors();
                let update = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.start_open = open;
                    let (cur_windows, _, _) = windows_snapshot(&st, &monitors);
                    st.read_backdrop(&cur_windows, &monitors, true)
                };
                self.publish_backdrop(&update);
                ok(json!({"ok": true}))
            }
            "nativeBackdrop.flyout" => {
                let name = args["name"].as_str().unwrap_or("").to_owned();
                if !name.is_empty() {
                    let parsed: Vec<[i64; 4]> = args["rects"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|r| {
                                    let x = r["x"].as_i64()?;
                                    let y = r["y"].as_i64()?;
                                    let w = r["w"].as_i64()?;
                                    let h = r["h"].as_i64()?;
                                    (w > 1 && h > 1).then_some([x, y, w, h])
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if parsed.is_empty() {
                        st.flyout_rects.remove(&name);
                    } else {
                        st.flyout_rects.insert(name, parsed);
                    }
                    write_flyout_rects(&st.flyout_rects);
                }
                ok(json!({"ok": true}))
            }
            "windows.list" => {
                let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let (windows, active_workspace, _) = windows_snapshot(&st, &query_monitors());
                ok(json!({"supported": true, "windows": windows, "activeWorkspace": active_workspace}))
            }
            "windows.clones" => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                ok(set_clones(&args, &mut st))
            }
            "windows.thumbnails" => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                ok(capture_thumbnails(&args, &mut st))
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
                if is_special {
                    let ws_dest = stored_ws.or_else(|| client.and_then(original_workspace))
                        .or_else(|| query_monitors().iter().find(|m| Some(m.index) == client.and_then(|c| c["monitor"].as_i64()))
                            .map(|m| m.active).filter(|id| *id > 0))
                        .unwrap_or_else(|| active_workspace_index() + 1);
                    if let Err(e) = dispatch::move_to(&addr, &ws_dest.to_string()) {
                        return err("error", &e);
                    }
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.minimized_from.remove(&addr);
                    st.show_desktop_hidden.retain(|(k, _)| k != &addr);
                }
                if let Err(e) = dispatch::focus(&addr) {
                    return err("not_found", &e);
                }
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
                if client.is_some_and(is_special_minimized) {
                    return ok(json!({"ok": true}));
                }
                if let Err(e) = minimize(&addr, current_ws, client.and_then(original_workspace)) {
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
                if let Err(e) = dispatch::action(id, "close") {
                    return err("error", &e);
                }
                ok(json!({"ok": true}))
            }
            "windows.maximize" | "windows.toggleMaximize" => {
                let Some(id) = args["id"].as_str() else {
                    return err("bad_args", "Venster-id ontbreekt.");
                };
                let op = if method == "windows.maximize" { "maximize" } else { "toggle" };
                if let Err(e) = dispatch::action(id, op) { return err("error", &e); }
                ok(json!({"ok": true}))
            }
            "windows.setPinned" => {
                let Some(id) = args["id"].as_str() else {
                    return err("bad_args", "Venster-id ontbreekt.");
                };
                if let Err(e) = dispatch::action(id, "pin") {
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
                if let Err(e) = dispatch::move_to(id, &ws_idx.to_string()) {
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
                let mut failure = None;
                if prev.is_empty() {
                    let monitors = query_monitors();
                    let (windows, active, _) = windows_snapshot(&st, &monitors);
                    let clients = ipc::json("j/clients").and_then(|v| v.as_array().cloned()).unwrap_or_default();
                    for w in windows {
                        if w["minimized"] == true || !w["onActiveOutputWorkspace"].as_bool()
                            .unwrap_or(w["workspace"] == active) { continue; }
                        let Some(id) = w["id"].as_str() else { continue };
                        let ws = w["workspace"].as_i64().unwrap_or(active) + 1;
                        match minimize(id, ws, find_client(&clients, id).and_then(original_workspace)) {
                            Ok(()) => {
                                st.show_desktop_hidden.push((id.to_owned(), ws));
                                st.minimized_from.insert(id.to_owned(), ws);
                            }
                            Err(e) => failure = Some(e),
                        }
                    }
                } else {
                    for (addr, ws) in prev {
                        if let Err(e) = dispatch::move_to(&addr, &ws.to_string()) {
                            st.show_desktop_hidden.push((addr, ws));
                            failure = Some(e);
                        } else {
                            st.minimized_from.remove(&addr);
                        }
                    }
                }
                // sync_and_emit locks the same mutex. Never hold it across that call.
                drop(st);
                self.sync_and_emit();
                if let Some(e) = failure { return err("error", &e); }
                ok(json!({"ok": true}))
            }
            "workspaces.list" => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                ok(workspaces_json(&mut st, active_workspace_index()))
            }
            "workspaces.activate" => {
                let ws_id = args["index"].as_i64().unwrap_or(0).max(0) + 1;
                if let Err(e) = dispatch::workspace(ws_id) {
                    return err("error", &e);
                }
                ok(json!({"ok": true}))
            }
            "workspaces.create" => {
                let next_id = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    let snapshot = workspaces_json(&mut st, active_workspace_index());
                    let next_id = free_workspace(&snapshot);
                    if args["activate"] != true {
                        st.pending_workspaces.insert(next_id);
                    }
                    next_id
                };
                if args["activate"] == true && let Err(e) = dispatch::workspace(next_id) {
                    return err("error", &e);
                }
                self.sync_and_emit();
                ok(json!({"ok": true, "index": next_id - 1, "createdIndex": next_id - 1}))
            }
            "workspaces.close" => {
                let idx = args["index"].as_i64().unwrap_or(0).max(0) + 1;
                let pending = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.workspace_names.remove(&idx);
                    st.pending_workspaces.remove(&idx)
                };
                if pending {
                    self.sync_and_emit();
                    return ok(json!({"ok": true}));
                }
                let fallback = if idx > 1 { idx - 1 } else { 2 };
                let clients = ipc::json("j/clients")
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                for c in &clients {
                    if c["workspace"]["id"].as_i64() == Some(idx)
                        && let Some(addr) = c["address"].as_str()
                    {
                        if let Err(e) = dispatch::move_to(addr, &fallback.to_string()) {
                            return err("error", &e);
                        }
                    }
                }
                if active_workspace_index() + 1 == idx {
                    let _ = dispatch::workspace(fallback);
                }
                self.sync_and_emit();
                ok(json!({"ok": true}))
            }
            "workspaces.rename" => {
                let idx = args["index"].as_i64().unwrap_or(0).max(0) + 1;
                let name = args["name"].as_str().unwrap_or("").trim().to_owned();
                if !name.is_empty() {
                    let pending = self.state.lock().unwrap_or_else(|e| e.into_inner()).pending_workspaces.contains(&idx);
                    if !pending && let Err(e) = dispatch::rename(idx, &name) { return err("error", &e); }
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).workspace_names.insert(idx, name);
                    self.sync_and_emit();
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
            | "focusedmon"
            | "focusedmonv2"
            | "configreloaded"
            | "monitoradded"
            | "monitoraddedv2"
            | "monitorremoved"
            | "monitorremovedv2"
    )
}

/// Sync again when settings.json is written: Settings writes it through a temporary file, so a rename counts too.
fn watch_settings(bridge: &Arc<Bridge>) -> Option<gio::FileMonitor> {
    let dir = gio::File::for_path(crate::i18n::config_dir());
    let monitor = dir.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE).ok()?;
    let bridge = bridge.clone();
    monitor.connect_changed(move |_, file, other, _| {
        let settings = |f: Option<&gio::File>| f.and_then(|f| f.basename()).is_some_and(|name| name == std::path::Path::new("settings.json"));
        if (settings(Some(file)) || settings(other)) && !bridge.sync_queued.swap(true, Ordering::AcqRel) {
            let b = bridge.clone();
            glib::idle_add_once(move || {
                b.sync_queued.store(false, Ordering::Release);
                b.sync_and_emit();
            });
        }
    });
    Some(monitor)
}

fn spawn_event_watcher(bridge: Arc<Bridge>, stopped: Arc<AtomicBool>, main_loop: glib::MainLoop) {
    std::thread::Builder::new()
        .name("win11-hypr-events".into())
        .spawn(move || {
            let mut disconnected_at = Instant::now();
            while !stopped.load(Ordering::Relaxed) {
                let Some(stream) = ipc::socket_path(".socket2.sock")
                    .and_then(|path| UnixStream::connect(path).ok())
                else {
                    // This bridge is bound to one compositor instance. Release its D-Bus name
                    // when that instance exits, even if an SSH session keeps the user bus alive.
                    if disconnected_at.elapsed() >= Duration::from_secs(5)
                        && !ipc::socket_path(".socket.sock")
                            .is_some_and(|path| UnixStream::connect(path).is_ok())
                    {
                        glib::idle_add_once(move || main_loop.quit());
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(400));
                    continue;
                };
                // A reload may have reset WinPoint's focus policy while the socket was disconnected.
                dispatch::ensure_click_focus();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                while !stopped.load(Ordering::Relaxed) {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if line.starts_with("configreloaded>>") {
                                dispatch::ensure_click_focus();
                            }
                            if interesting_event(&line)
                                && !bridge.sync_queued.swap(true, Ordering::AcqRel)
                            {
                                let b = bridge.clone();
                                glib::idle_add_once(move || {
                                    b.sync_queued.store(false, Ordering::Release);
                                    b.sync_and_emit();
                                });
                            }
                        }
                    }
                }
                disconnected_at = Instant::now();
                std::thread::sleep(Duration::from_millis(250));
            }
        })
        .ok();
}

/// Start the Hyprland `GnomeBridge` D-Bus service (called via `winp-panel --hypr-bridge`).
pub(crate) fn run() -> Result<(), String> {
    if !ipc::available() {
        return Err(
            "Geen actieve Hyprland-sessie gevonden (HYPRLAND_INSTANCE_SIGNATURE ontbreekt).".into(),
        );
    }
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .map_err(|e| format!("D-Bus sessiebus onbereikbaar: {e}"))?;
    let node = gio::DBusNodeInfo::for_xml(BRIDGE_XML).map_err(|e| e.to_string())?;
    let iface = node
        .interfaces()
        .into_iter()
        .next()
        .ok_or("Ontbrekende D-Bus interface")?;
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
                    let a = params
                        .child_value(1)
                        .get::<String>()
                        .unwrap_or_else(|| "{}".into());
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

    // DBUS_NAME_FLAG_DO_NOT_QUEUE (4): an existing bridge owns the service until it exits.
    let reply = bus
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
            Some(&(SERVICE, 4u32).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
        )
        .map_err(|e| format!("Kan {SERVICE} niet claimen: {e}"))?;
    if !matches!(reply.child_value(0).get::<u32>(), Some(1 | 4)) {
        return Ok(());
    }

    let main_loop = glib::MainLoop::new(None, false);
    let stopped = Arc::new(AtomicBool::new(false));
    bridge.sync_and_emit();
    // A new main display (settings.json display.mainOutput) moves the taskbar and the desktop at once.
    let _settings = watch_settings(&bridge);
    spawn_event_watcher(bridge, stopped.clone(), main_loop.clone());
    main_loop.run();
    stopped.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragged_window_keeps_glass_until_release_and_then_fades_once() {
        let mut st = State::default();
        st.app_backdrop_pids.extend([7, 9]);
        let now = Instant::now();
        let hold = Duration::from_millis(FOCUS_BLUR_HOLD_MS);
        let mut windows = [
            json!({"pid":7, "id":"0x1", "title":"First"}),
            json!({"pid":7, "id":"0xab", "title":"Second", "focused":true}),
            json!({"pid":9, "id":"0xc", "title":"Other"}),
        ];
        let drag = json!({"address":"0xAB"});
        let id = dragged_address(Some(&drag));
        let start = st.update_backdrop(&windows, &[], id, now, false);
        assert!(start.schedule_drag);
        windows[1]["focused"] = json!(false);
        windows[2]["focused"] = json!(true);
        let switched = st.update_backdrop(&windows, &[], id, now, false);
        assert!(switched.notify && !switched.schedule_drag && !switched.schedule_hold);
        let still = st.update_backdrop(&windows, &[], id, now + 2 * hold, false);
        assert_eq!(still.data["windows"], json!([
            {"pid":7, "kind":"window", "blur":true, "movingTitle":"Second"},
            {"pid":9, "kind":"window", "blur":true},
        ]));
        assert!(!still.notify && !still.schedule_drag);
        let stop = st.update_backdrop(&windows, &[], None, now + 2 * hold, false);
        assert!(stop.notify && stop.schedule_hold && !stop.schedule_drag);
        assert!(stop.data["windows"][0].get("movingTitle").is_none());
        assert_eq!(stop.data["windows"][0]["blur"], true);
        let end = st.update_backdrop(&windows, &[], None, now + 3 * hold, false);
        assert!(end.notify && !end.schedule_hold && !end.schedule_drag);
        assert_eq!(end.data["windows"][0]["blur"], false);
        assert_eq!(end.data["windows"][1]["blur"], true);
    }

    #[test]
    fn missing_drag_plugin_or_unregistered_window_never_starts_polling() {
        let mut st = State::default();
        st.app_backdrop_pids.insert(7);
        let windows = [json!({"pid":7, "id":"0xa", "focused":true}), json!({"pid":8, "id":"0xb"})];
        for reply in [None, Some(Value::Null), Some(json!({"address":"0xb"})), Some(json!({"address":"0xff"}))] {
            let update = st.update_backdrop(&windows, &[], dragged_address(reply.as_ref()), Instant::now(), false);
            assert!(!update.schedule_drag && !st.drag_poll_pending);
            assert_eq!(update.data["windows"], json!([{"pid":7, "kind":"window", "blur":true}]));
        }
    }

    #[test]
    fn backdrop_focus_observed_before_socket_event_keeps_one_deadline() {
        let mut st = State::default();
        let now = Instant::now();
        let hold = Duration::from_millis(FOCUS_BLUR_HOLD_MS);
        let first = [json!({"pid": 7, "focused": true})];
        let second = [json!({"pid": 9, "focused": true})];
        st.app_backdrop_pids.insert(7);
        let initial = st.update_backdrop(&first, &[], None, now, false);
        assert!(initial.notify && !initial.schedule_hold);

        // The second app registers before the corresponding activewindow notification.
        st.app_backdrop_pids.insert(9);
        let configure = st.update_backdrop(&second, &[], None, now, false);
        assert!(configure.notify && configure.schedule_hold);
        assert_eq!(configure.data["windows"], json!([
            {"pid": 7, "kind": "window", "blur": true},
            {"pid": 9, "kind": "window", "blur": true},
        ]));
        let sync = st.update_backdrop(&second, &[], None, now + hold / 3, false);
        assert!(!sync.notify && !sync.schedule_hold);
        assert_eq!(sync.data, configure.data);
        let start = st.update_backdrop(&second, &[], None, now + hold / 2, true);
        assert!(start.notify && !start.schedule_hold);
        assert_eq!(st.app_blur_hold[&7], now + hold);
        let expired = st.update_backdrop(&second, &[], None, now + hold, false);
        assert!(expired.notify && !expired.schedule_hold);
        assert_eq!(expired.data["windows"][0]["blur"], false);
        assert_eq!(expired.data["windows"][1]["blur"], true);
    }

    #[test]
    fn backdrop_old_timer_cannot_cancel_refocus_or_a_new_hold() {
        let mut st = State::default();
        st.app_backdrop_pids.extend([7, 9]);
        let now = Instant::now();
        let hold = Duration::from_millis(FOCUS_BLUR_HOLD_MS);
        let first = [json!({"pid": 7, "focused": true})];
        let second = [json!({"pid": 9, "focused": true})];
        st.update_backdrop(&first, &[], None, now, false);
        let start = st.update_backdrop(&second, &[], None, now, true);
        assert!(start.notify && start.schedule_hold);
        let back = st.update_backdrop(&first, &[], None, now + hold / 2, false);
        // Both PIDs still have glass, but the focus changed and must be broadcast.
        assert_eq!(back.data["windows"], start.data["windows"]);
        assert!(back.notify && back.schedule_hold);
        assert!(back.data["serial"].as_i64() > start.data["serial"].as_i64());
        assert!(!st.app_blur_hold.contains_key(&7));
        let old_timer = st.update_backdrop(&first, &[], None, now + hold + Duration::from_millis(15), false);
        assert!(!old_timer.notify && !old_timer.schedule_hold);
        assert_eq!(old_timer.data, back.data);
        let expired = st.update_backdrop(&first, &[], None, now + hold + hold / 2, false);
        assert_eq!(expired.data["windows"][0]["blur"], true);
        assert_eq!(expired.data["windows"][1]["blur"], false);
    }

    #[test]
    fn parses_hypr_monitors_with_scale_and_primary() {
        let raw = vec![
            json!({"id": 0, "name": "DP-1", "x": 0, "y": 0, "width": 3840, "height": 2160, "scale": 2.0, "focused": true}),
            json!({"id": 1, "name": "HDMI-A-1", "x": 1920, "y": 0, "width": 1920, "height": 1080, "scale": 2.0, "focused": false, "transform": 1}),
            json!({"id": 2, "name": "eDP-1", "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0, "disabled": true}),
        ];
        let mons = parse_layout(&raw, None);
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
    fn task_view_preserves_sparse_ids_and_only_adds_requested_workspaces() {
        let mut st = State::default();
        let mut live = vec![json!({"id":11}), json!({"id":1}), json!({"id":-5})];
        let first = workspace_snapshot(&mut st, 0, &live);
        assert_eq!(first["count"], 2);
        assert_eq!(first["workspaces"][1]["index"], 10);
        assert_eq!(free_workspace(&first), 2);
        st.pending_workspaces.insert(2);
        let next = workspace_snapshot(&mut st, 0, &live);
        assert_eq!(next["count"], 3);
        assert_eq!(free_workspace(&next), 3);
        live.push(json!({"id":2}));
        assert_eq!(workspace_snapshot(&mut st, 1, &live)["count"], 3);
        assert!(st.pending_workspaces.is_empty());
        live.pop();
        let last = workspace_snapshot(&mut st, 10, &live);
        assert_eq!(last["count"], 2);
        assert_eq!(free_workspace(&last), 12);
    }

    #[test]
    fn preferred_monitor_can_disappear_and_return() {
        let left = json!({"id": 4, "name":"HDMI-A-2", "x":0, "y":0});
        let right = json!({"id": 9, "name":"DP-1", "x":1920, "y":0});
        let mut layout = vec![left, right.clone()];
        for (len, expected) in [(2,9), (1,4), (2,9)] {
            layout.resize(len, right.clone());
            let monitors = parse_layout(&layout, Some("DP-1"));
            assert_eq!(geometry_for_panel(&monitors)["monitor"], expected);
            assert_eq!(desktop_geometry_json(&monitors)["monitor"], expected);
            assert_eq!(monitors.iter().filter(|m| m.primary).count(), 1);
            let surfaces = backdrop_windows(&HashSet::from([5]), &monitors);
            assert!(!surfaces.iter().any(|w| w["kind"] == "window"));
            assert_eq!(surfaces.iter().filter(|w| w["kind"] == "taskbar-secondary").count(), len - 1);
        }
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

    #[test]
    fn bridge_xml_is_accepted_by_gio() {
        gio::DBusNodeInfo::for_xml(BRIDGE_XML).unwrap();
    }

    #[test]
    fn two_visible_workspaces_and_a_minimized_window() {
        let raw = [
            json!({"id":4,"name":"Left","x":0,"focused":true,"activeWorkspace":{"id":11}}),
            json!({"id":9,"name":"Right","x":1920,"activeWorkspace":{"id":1}}),
        ];
        let layout = parse_layout(&raw, Some("Right"));
        assert_eq!(geometry_for_panel(&layout)["monitor"], 9);
        assert_eq!(geometry_for_panel(&parse_layout(&raw, Some("Absent")))["monitor"], 4);
        for (workspace, shown) in [(0, true), (10, true), (1, false)] {
            let mut w = json!({"workspace":workspace,"monitor":9,"minimized":true});
            assign_output(&mut w, &layout);
            assert_eq!(w["onActiveOutputWorkspace"], shown);
            if workspace == 10 { assert_eq!(w["monitor"], 4); }
        }
        assert_eq!(original_workspace(&json!({"tags":["x","omarchy-minimized-from-11"]})), Some(11));
    }

    #[test]
    fn the_main_display_chosen_in_settings_is_read_from_settings_json() {
        let dir = std::env::temp_dir().join(format!("winp-main-output-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(chosen_output(&dir), None);
        std::fs::write(dir.join("settings.json"), r#"{"display":{"mainOutput":"HDMI-A-1"}}"#).unwrap();
        assert_eq!(chosen_output(&dir).as_deref(), Some("HDMI-A-1"));
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(dir.join("settings.json"), r#"{"display":{"mainOutput":""}}"#).unwrap();
        assert_eq!(chosen_output(&dir), None, "an empty choice is automatic again");
        let raw = [json!({"id":0,"name":"eDP-1","x":0,"y":0}), json!({"id":1,"name":"HDMI-A-1","x":1920,"y":0})];
        let layout = parse_layout(&raw, Some("HDMI-A-1"));
        assert_eq!(layout.iter().find(|m| m.primary).map(|m| m.name.as_str()), Some("HDMI-A-1"));
        assert_eq!(desktop_geometry_json(&layout)["monitor"], 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pointer_is_placed_on_the_monitor_under_it() {
        let raw = vec![
            json!({"id": 0, "name": "Virtual-1", "x": 0, "y": 0, "width": 1280, "height": 800, "scale": 1.0}),
            json!({"id": 1, "name": "DP-2", "x": -1280, "y": 32, "width": 2560, "height": 1600, "scale": 2.0}),
        ];
        let mons = parse_layout(&raw, None);
        let on = pointer_on(&mons, &json!({"x": 1235.5, "y": 400.0})).unwrap();
        assert_eq!((on["output"].as_str(), on["localX"].as_f64(), on["localY"].as_f64()), (Some("Virtual-1"), Some(1235.5), Some(400.0)));
        let on = pointer_on(&mons, &json!({"x": -1000.0, "y": 100.0})).unwrap();
        assert_eq!(
            (on["output"].as_str(), on["localX"].as_f64(), on["localY"].as_f64()),
            (Some("DP-2"), Some(280.0), Some(68.0)),
            "a scaled monitor left of the first one, lower: local in its own logical pixels"
        );
        assert!(pointer_on(&mons, &json!({"x": 5000.0, "y": 0.0})).is_none(), "beside every monitor: no answer");
    }
}
