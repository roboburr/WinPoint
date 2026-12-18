//! Login screen (GDM) background wallpaper and display resolution management:
//! - `machine.login.screen.get` reads `/etc/dconf/db/winpoint-login*.d/00-background` and `/etc/xdg/monitors.xml`.
//! - `machine.login.screen.setBackground` writes `/usr/local/share/winpoint-login-background/` + dconf `com.ubuntu.login-screen`
//!   via `pkexec` (and runs `dconf update`).
//! - `machine.login.screen.setDisplay` writes `/etc/xdg/monitors.xml` (copied from `~/.config/monitors.xml` or generated for a
//!   specific monitor mode/scale) via `pkexec`.
use super::{Buses, bad, dry};
use crate::files::{ApiError, ApiResult};
use crate::i18n::{Lang, NO_PARAMS};
use crate::services::ServiceContext;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_PICTURE: u64 = 256 * 1024 * 1024;
const PROFILE_PATH: &str = "/etc/dconf/profile/gdm";
const DB_DIR: &str = "/etc/dconf/db/winpoint-login.d";
const BG_SHARE_DIR: &str = "/usr/local/share/winpoint-login-background";
const MONITORS_SYSTEM: &str = "/etc/xdg/monitors.xml";

#[derive(Clone, Debug, PartialEq)]
struct BgState {
    configured: bool,
    uri: String,
    path: String,
    color: String,
    size: String,
}

impl Default for BgState {
    fn default() -> Self {
        Self {
            configured: false,
            uri: String::new(),
            path: String::new(),
            color: "#0b2a4a".to_owned(),
            size: "cover".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MonitorMode {
    pub connector: String,
    pub vendor: String,
    pub product: String,
    pub serial: String,
    pub width: i64,
    pub height: i64,
    pub refresh: f64,
    pub scale: f64,
}

fn login_err(code: &str, lang: Lang, key: &str, params: &Value) -> ApiError {
    ApiError::tr(code, lang, key, params)
}

fn find_bin(name: &str) -> Option<PathBuf> {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for prefix in ["/usr/bin", "/bin"] {
        let p = Path::new(prefix).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn valid_hex_color(s: &str) -> Option<String> {
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("#{}", hex.to_ascii_lowercase()))
}

fn valid_size(s: &str) -> Option<&'static str> {
    match s {
        "default" => Some("default"),
        "cover" => Some("cover"),
        "contain" => Some("contain"),
        _ => None,
    }
}

fn unquote_dconf(v: &str) -> String {
    let t = v.trim();
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        t[1..t.len() - 1].to_owned()
    } else {
        t.to_owned()
    }
}

fn dconf_escape(s: &str) -> String {
    s.replace('\'', "\\'")
}

/// Find the active winpoint login dconf snippet under `/etc/dconf/db/winpoint-login*.d`.
fn read_bg_state(b: &Buses) -> BgState {
    let mut candidates = vec![b.file(DB_DIR).join("00-background")];
    if let Ok(rd) = fs::read_dir(b.file("/etc/dconf/db")) {
        let mut extra: Vec<PathBuf> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("winpoint-login") && name.ends_with(".d") && name != "winpoint-login.d" {
                    Some(e.path().join("00-background"))
                } else {
                    None
                }
            })
            .collect();
        extra.sort();
        candidates.extend(extra);
    }

    for path in candidates {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let mut state = BgState::default();
        let mut in_section = false;
        let mut any_key = false;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_section = line == "[com/ubuntu/login-screen]";
                continue;
            }
            if !in_section {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let val = unquote_dconf(v);
            match k.trim() {
                "background-picture-uri" => {
                    state.uri = val.clone();
                    if let Some(p) = val.strip_prefix("file://") {
                        state.path = p.to_owned();
                    }
                    any_key = true;
                }
                "background-color" => {
                    if let Some(c) = valid_hex_color(&val) {
                        state.color = c;
                    }
                    any_key = true;
                }
                "background-size" => {
                    if let Some(sz) = valid_size(&val) {
                        state.size = sz.to_owned();
                    }
                    any_key = true;
                }
                _ => {}
            }
        }
        if any_key {
            state.configured = !state.uri.is_empty() || !state.color.is_empty();
            return state;
        }
    }
    BgState::default()
}

fn child_text<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<String> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
        .and_then(|n| n.text())
        .map(|s| s.trim().to_owned())
}

pub(crate) fn parse_primary_monitor(xml: &str) -> Option<MonitorMode> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "monitors" {
        return None;
    }
    let mut fallback = None;
    for cfg in root.children().filter(|n| n.is_element() && n.tag_name().name() == "configuration") {
        for lm in cfg.children().filter(|n| n.is_element() && n.tag_name().name() == "logicalmonitor") {
            let is_primary = child_text(lm, "primary").as_deref() == Some("yes");
            let scale = child_text(lm, "scale").and_then(|s| s.parse::<f64>().ok()).unwrap_or(1.0);
            for mon in lm.children().filter(|n| n.is_element() && n.tag_name().name() == "monitor") {
                let Some(spec) = mon.children().find(|n| n.is_element() && n.tag_name().name() == "monitorspec") else {
                    continue;
                };
                let Some(mode) = mon.children().find(|n| n.is_element() && n.tag_name().name() == "mode") else {
                    continue;
                };
                let connector = child_text(spec, "connector").unwrap_or_default();
                let (Some(w), Some(h)) = (
                    child_text(mode, "width").and_then(|s| s.parse::<i64>().ok()),
                    child_text(mode, "height").and_then(|s| s.parse::<i64>().ok()),
                ) else {
                    continue;
                };
                let refresh = child_text(mode, "rate").and_then(|s| s.parse::<f64>().ok()).unwrap_or(60.0);
                let parsed = MonitorMode {
                    connector,
                    vendor: child_text(spec, "vendor").unwrap_or_default(),
                    product: child_text(spec, "product").unwrap_or_default(),
                    serial: child_text(spec, "serial").unwrap_or_default(),
                    width: w,
                    height: h,
                    refresh,
                    scale,
                };
                if is_primary {
                    return Some(parsed);
                }
                if fallback.is_none() {
                    fallback = Some(parsed);
                }
            }
        }
    }
    fallback
}

fn user_monitors_path(ctx: &ServiceContext) -> PathBuf {
    ctx.config_dir
        .parent()
        .map(|p| p.join("monitors.xml"))
        .unwrap_or_else(|| glib::user_config_dir().join("monitors.xml"))
}

pub(crate) fn get(ctx: &ServiceContext, b: &Buses) -> Value {
    let bg = read_bg_state(b);
    let sys_monitors_path = b.file(MONITORS_SYSTEM);
    let sys_xml = fs::read_to_string(&sys_monitors_path).ok();
    let primary = sys_xml.as_deref().and_then(parse_primary_monitor);
    let has_user_cfg = user_monitors_path(ctx).is_file();

    json!({
        "available": find_bin("pkexec").is_some(),
        "dconfAvailable": find_bin("dconf").is_some(),
        "background": {
            "configured": bg.configured,
            "uri": bg.uri,
            "path": bg.path,
            "color": bg.color,
            "size": bg.size,
        },
        "monitors": {
            "configured": sys_monitors_path.is_file() && primary.is_some(),
            "hasUserConfig": has_user_cfg,
            "primary": primary.map(|m| json!({
                "connector": m.connector,
                "vendor": m.vendor,
                "product": m.product,
                "serial": m.serial,
                "width": m.width,
                "height": m.height,
                "refresh": m.refresh,
                "scale": m.scale,
            })),
        }
    })
}

fn run_pkexec(args: &[&str], lang: Lang) -> Result<(), ApiError> {
    let Some(pkexec) = find_bin("pkexec") else {
        return Err(login_err("unsupported", lang, "machine.login.noAdmin", NO_PARAMS));
    };
    let mut cmd = Command::new(pkexec);
    cmd.env_clear();
    for k in [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
        "XAUTHORITY",
        "PATH",
        "LANG",
    ] {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    cmd.args(args);
    let out = cmd
        .output()
        .map_err(|e| ApiError::new("failed", &e.to_string()))?;
    let rc = out.status.code().unwrap_or(1);
    if rc == 126 {
        return Err(login_err("cancelled", lang, "machine.login.adminCancelled", NO_PARAMS));
    }
    if rc == 127 {
        return Err(login_err("denied", lang, "machine.login.adminDenied", NO_PARAMS));
    }
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let detail = err.trim();
        let detail = if detail.is_empty() {
            format!("exit {rc}")
        } else {
            detail.to_owned()
        };
        return Err(login_err("failed", lang, "machine.login.applyFailed", &json!({"detail": detail})));
    }
    Ok(())
}

fn dark_mode_hint(settings: &Value) -> bool {
    match settings["theme"]["mode"].as_str() {
        Some("light") => false,
        Some("dark") => true,
        _ => true,
    }
}

fn resolve_image_path(ctx: &ServiceContext, raw: &str, dark: bool, follow: bool) -> Result<PathBuf, ApiError> {
    let lang = ctx.lang();
    let file = if let Some(id) = raw.strip_prefix("builtin:") {
        let id = crate::wallpaper::builtin_id(id);
        let resolved_id = if follow && (id.starts_with("lotus-") || id.starts_with("flow-")) {
            let family = id.split('-').next().unwrap_or(id);
            let mode = if dark { "dark" } else { "light" };
            format!("{family}-{mode}")
        } else {
            id.to_owned()
        };
        if resolved_id.contains('/') || resolved_id.contains('\\') || resolved_id.contains("..") {
            return Err(login_err("bad_args", lang, "machine.login.badImage", NO_PARAMS));
        }
        ctx.ui.join("assets/wallpapers").join(format!("{resolved_id}.svg"))
    } else if raw.starts_with("file://") {
        url::Url::parse(raw)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .ok_or_else(|| login_err("bad_args", lang, "machine.login.badImage", NO_PARAMS))?
    } else if let Some(rest) = raw.strip_prefix("~/") {
        glib::home_dir().join(rest)
    } else {
        PathBuf::from(raw)
    };
    let Ok(meta) = fs::metadata(&file) else {
        return Err(login_err("bad_args", lang, "machine.login.badImage", NO_PARAMS));
    };
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_PICTURE {
        return Err(login_err("bad_args", lang, "machine.login.badImage", NO_PARAMS));
    }
    Ok(file)
}

fn stage_dir(prefix: &str) -> Result<PathBuf, ApiError> {
    let unique = format!(
        "{prefix}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let dir = std::env::temp_dir().join(unique);
    fs::create_dir_all(&dir).map_err(|e| ApiError::new("failed", &e.to_string()))?;
    Ok(dir)
}

fn prepare_login_image(src: &Path, stage: &Path, lang: Lang) -> Result<(PathBuf, &'static str), ApiError> {
    let ext = src
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "svg" {
        let out = stage.join("background.png");
        let pix = gdk_pixbuf::Pixbuf::from_file_at_scale(src, 3840, 2160, true)
            .map_err(|_| login_err("bad_args", lang, "machine.login.badImage", NO_PARAMS))?;
        pix.savev(&out, "png", &[])
            .map_err(|_| login_err("bad_args", lang, "machine.login.badImage", NO_PARAMS))?;
        return Ok((out, "background.png"));
    }
    let _ = gdk_pixbuf::Pixbuf::from_file(src)
        .map_err(|_| login_err("bad_args", lang, "machine.login.badImage", NO_PARAMS))?;
    let keep_ext = match ext.as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        "bmp" => "bmp",
        "gif" => "gif",
        _ => "png",
    };
    let name: &'static str = match keep_ext {
        "png" => "background.png",
        "jpg" => "background.jpg",
        "webp" => "background.webp",
        "bmp" => "background.bmp",
        "gif" => "background.gif",
        _ => "background.png",
    };
    let out = stage.join(name);
    if keep_ext == ext || (keep_ext == "jpg" && ext == "jpeg") {
        fs::copy(src, &out).map_err(|e| ApiError::new("failed", &e.to_string()))?;
    } else {
        let pix = gdk_pixbuf::Pixbuf::from_file(src)
            .map_err(|_| login_err("bad_args", lang, "machine.login.badImage", NO_PARAMS))?;
        pix.savev(&out, "png", &[])
            .map_err(|_| login_err("bad_args", lang, "machine.login.badImage", NO_PARAMS))?;
        return Ok((out, "background.png"));
    }
    Ok((out, name))
}

pub(crate) fn set_background(
    ctx: &ServiceContext,
    b: &Buses,
    args: &Value,
    lang: Lang,
    dry_run: bool,
) -> ApiResult {
    let reset = args["reset"] == true;
    if reset {
        if dry_run {
            return dry();
        }
        let stage = stage_dir("winpoint-gdm-reset")?;
        let profile = stage.join("gdm");
        fs::write(&profile, "user-db:user\nfile-db:/var/lib/gdm3/greeter-dconf-defaults\n")
            .map_err(|e| ApiError::new("failed", &e.to_string()))?;
        let script = r#"
set -e
rm -rf /etc/dconf/db/winpoint-login /etc/dconf/db/winpoint-login.d /etc/dconf/db/winpoint-login-background-* /usr/local/share/winpoint-login-background /usr/local/share/winpoint-login-background-*
install -d -m 755 /etc/dconf/profile
install -o root -g root -m 644 -- "$1" /etc/dconf/profile/gdm
if command -v dconf >/dev/null 2>&1; then
  dconf update
fi
"#;
        let res = run_pkexec(&["/bin/sh", "-c", script, "winpoint-gdm-reset", &profile.to_string_lossy()], lang);
        let _ = fs::remove_dir_all(&stage);
        res?;
        return Ok(json!({ "ok": true, "screen": get(ctx, b) }));
    }

    let size = match args["size"].as_str() {
        Some(s) => valid_size(s).ok_or_else(|| bad(lang))?,
        None => "cover",
    };
    let mut color = match args["color"].as_str() {
        Some(c) => valid_hex_color(c).ok_or_else(|| bad(lang))?,
        None => "#0b2a4a".to_owned(),
    };

    let from_desktop = args["fromDesktop"] == true;
    let source_image: Option<PathBuf> = if from_desktop {
        let s = ctx.settings();
        let wp = &s["wallpaper"];
        let dark = dark_mode_hint(&s);
        let follow = wp["followTheme"] != false;
        if let Some(c) = wp["color"].as_str().and_then(valid_hex_color) {
            color = c;
        }
        if wp["type"] == "color" {
            None
        } else {
            let raw = if dark && follow {
                wp["pathDark"]
                    .as_str()
                    .filter(|p| !p.is_empty())
                    .or_else(|| wp["path"].as_str())
                    .unwrap_or("builtin:lotus-dark")
            } else {
                wp["path"].as_str().unwrap_or("builtin:lotus-dark")
            };
            Some(resolve_image_path(ctx, raw, dark, follow)?)
        }
    } else if let Some(raw) = args["path"].as_str().filter(|s| !s.is_empty()) {
        let s = ctx.settings();
        Some(resolve_image_path(ctx, raw, dark_mode_hint(&s), s["wallpaper"]["followTheme"] != false)?)
    } else if args["color"].as_str().is_some() {
        None
    } else {
        return Err(bad(lang));
    };

    if dry_run {
        return dry();
    }

    let stage = stage_dir("winpoint-gdm-bg")?;
    let res = (|| -> Result<(), ApiError> {
        let (img_path, dest_name, uri) = if let Some(src) = &source_image {
            let (staged_img, dest_name) = prepare_login_image(src, &stage, lang)?;
            let uri = format!("file://{BG_SHARE_DIR}/{dest_name}");
            (Some(staged_img), dest_name, uri)
        } else {
            (None, "", String::new())
        };
        let ini_content = format!(
            "[com/ubuntu/login-screen]\nbackground-picture-uri='{}'\nbackground-color='{}'\nbackground-repeat='no-repeat'\nbackground-size='{}'\n",
            dconf_escape(&uri),
            dconf_escape(&color),
            size
        );
        let lock_content = concat!(
            "/com/ubuntu/login-screen/background-picture-uri\n",
            "/com/ubuntu/login-screen/background-color\n",
            "/com/ubuntu/login-screen/background-repeat\n",
            "/com/ubuntu/login-screen/background-size\n",
        );
        let profile_content = "user-db:user\nsystem-db:winpoint-login\nfile-db:/var/lib/gdm3/greeter-dconf-defaults\n";

        let p_prof = stage.join("gdm");
        let p_ini = stage.join("00-background");
        let p_lock = stage.join("00-background.lock");
        fs::write(&p_prof, profile_content).map_err(|e| ApiError::new("failed", &e.to_string()))?;
        fs::write(&p_ini, ini_content).map_err(|e| ApiError::new("failed", &e.to_string()))?;
        fs::write(&p_lock, lock_content).map_err(|e| ApiError::new("failed", &e.to_string()))?;

        let script = format!(
            r#"
set -e
rm -rf /etc/dconf/db/winpoint-login-background-* /usr/local/share/winpoint-login-background-*
install -d -m 755 "{DB_DIR}" "{DB_DIR}/locks" "{BG_SHARE_DIR}" /etc/dconf/profile
rm -f "{BG_SHARE_DIR}/background."*
if [ -n "${{5:-}}" ] && [ -f "$5" ]; then
  install -o root -g root -m 644 -- "$5" "{BG_SHARE_DIR}/$4"
fi
install -o root -g root -m 644 -- "$1" "{PROFILE_PATH}"
install -o root -g root -m 644 -- "$2" "{DB_DIR}/00-background"
install -o root -g root -m 644 -- "$3" "{DB_DIR}/locks/00-background"
if command -v dconf >/dev/null 2>&1; then
  dconf update
fi
"#
        );
        let p_img = img_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        run_pkexec(
            &[
                "/bin/sh",
                "-c",
                &script,
                "winpoint-gdm-bg",
                &p_prof.to_string_lossy(),
                &p_ini.to_string_lossy(),
                &p_lock.to_string_lossy(),
                dest_name,
                &p_img,
            ],
            lang,
        )
    })();
    let _ = fs::remove_dir_all(&stage);
    res?;
    Ok(json!({ "ok": true, "screen": get(ctx, b) }))
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn format_scale(scale: f64) -> String {
    let rounded = (scale * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 1e-4 {
        format!("{}", rounded.round() as i64)
    } else {
        format!("{rounded:.2}").trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

pub(crate) fn build_monitors_xml(mode: &MonitorMode, existing_xml: Option<&str>) -> String {
    let mut configs = Vec::new();
    let new_cfg = format!(
        "  <configuration>\n    <layoutmode>logical</layoutmode>\n    <logicalmonitor>\n      <x>0</x>\n      <y>0</y>\n      <scale>{}</scale>\n      <primary>yes</primary>\n      <monitor>\n        <monitorspec>\n          <connector>{}</connector>\n          <vendor>{}</vendor>\n          <product>{}</product>\n          <serial>{}</serial>\n        </monitorspec>\n        <mode>\n          <width>{}</width>\n          <height>{}</height>\n          <rate>{:.3}</rate>\n        </mode>\n      </monitor>\n    </logicalmonitor>\n  </configuration>",
        format_scale(mode.scale),
        xml_escape(&mode.connector),
        xml_escape(&mode.vendor),
        xml_escape(&mode.product),
        xml_escape(&mode.serial),
        mode.width,
        mode.height,
        mode.refresh
    );
    configs.push(new_cfg);

    // Keep fallback configurations for other connectors (for example docked vs undocked outputs).
    if let Some(xml) = existing_xml
        && let Ok(doc) = roxmltree::Document::parse(xml)
    {
        for cfg in doc
            .root_element()
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "configuration")
        {
            let has_same = cfg
                .descendants()
                .any(|n| n.is_element() && n.tag_name().name() == "connector" && n.text().map(str::trim) == Some(mode.connector.as_str()));
            if !has_same {
                let raw = xml[cfg.range()].trim();
                if !raw.is_empty() {
                    configs.push(format!("  {raw}"));
                }
            }
        }
    }

    format!("<monitors version=\"2\">\n{}\n</monitors>\n", configs.join("\n"))
}

pub(crate) fn set_display(
    ctx: &ServiceContext,
    b: &Buses,
    args: &Value,
    lang: Lang,
    dry_run: bool,
) -> ApiResult {
    if args["reset"] == true {
        if dry_run {
            return dry();
        }
        run_pkexec(&["/bin/rm", "-f", "--", MONITORS_SYSTEM], lang)?;
        return Ok(json!({ "ok": true, "screen": get(ctx, b) }));
    }

    let xml = if args["fromUser"] == true {
        let path = user_monitors_path(ctx);
        let text = fs::read_to_string(&path)
            .map_err(|_| login_err("not_found", lang, "machine.login.noUserMonitors", NO_PARAMS))?;
        if parse_primary_monitor(&text).is_none() {
            return Err(login_err("bad_args", lang, "machine.login.noUserMonitors", NO_PARAMS));
        }
        text
    } else {
        let connector = args["connector"].as_str().map(str::trim).unwrap_or("");
        let width = args["width"].as_i64().unwrap_or(0);
        let height = args["height"].as_i64().unwrap_or(0);
        let refresh = args["refresh"].as_f64().unwrap_or(60.0);
        let scale = args["scale"].as_f64().unwrap_or(1.0);
        if connector.is_empty()
            || connector.chars().any(|c| c.is_control() || c.is_whitespace())
            || !(320..=16384).contains(&width)
            || !(200..=16384).contains(&height)
            || !refresh.is_finite()
            || !(10.0..=1000.0).contains(&refresh)
            || !scale.is_finite()
            || !(0.5..=4.0).contains(&scale)
        {
            return Err(bad(lang));
        }
        let vendor = args["vendor"].as_str().unwrap_or("").trim().to_owned();
        let product = args["product"].as_str().unwrap_or("").trim().to_owned();
        let serial = args["serial"].as_str().unwrap_or("").trim().to_owned();
        let existing = fs::read_to_string(b.file(MONITORS_SYSTEM))
            .ok()
            .or_else(|| fs::read_to_string(user_monitors_path(ctx)).ok());
        let mode = MonitorMode {
            connector: connector.to_owned(),
            vendor,
            product,
            serial,
            width,
            height,
            refresh,
            scale,
        };
        let xml = build_monitors_xml(&mode, existing.as_deref());
        if parse_primary_monitor(&xml).is_none() {
            return Err(ApiError::new("failed", "invalid generated monitors.xml"));
        }
        xml
    };

    if dry_run {
        return dry();
    }

    let stage = stage_dir("winpoint-gdm-mon")?;
    let res = (|| -> Result<(), ApiError> {
        let p_xml = stage.join("monitors.xml");
        fs::write(&p_xml, xml).map_err(|e| ApiError::new("failed", &e.to_string()))?;
        let script = format!(
            "set -e\ninstall -d -m 755 /etc/xdg\ninstall -o root -g root -m 644 -- \"$1\" \"{MONITORS_SYSTEM}\"\n"
        );
        run_pkexec(&["/bin/sh", "-c", &script, "winpoint-gdm-mon", &p_xml.to_string_lossy()], lang)
    })();
    let _ = fs::remove_dir_all(&stage);
    res?;
    Ok(json!({ "ok": true, "screen": get(ctx, b) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitors_xml_round_trip_and_fallback_preservation() {
        let existing = r#"<monitors version="2">
  <configuration>
    <layoutmode>logical</layoutmode>
    <logicalmonitor>
      <x>0</x>
      <y>0</y>
      <scale>1</scale>
      <primary>yes</primary>
      <monitor>
        <monitorspec>
          <connector>DP-1</connector>
          <vendor>TSB</vendor>
          <product>TV</product>
          <serial>0x1</serial>
        </monitorspec>
        <mode>
          <width>1920</width>
          <height>1080</height>
          <rate>60.000</rate>
        </mode>
      </monitor>
    </logicalmonitor>
  </configuration>
  <configuration>
    <layoutmode>logical</layoutmode>
    <logicalmonitor>
      <x>0</x>
      <y>0</y>
      <scale>1.25</scale>
      <primary>yes</primary>
      <monitor>
        <monitorspec>
          <connector>HDMI-1</connector>
          <vendor>DEL</vendor>
          <product>U2723QE</product>
          <serial>ABC</serial>
        </monitorspec>
        <mode>
          <width>3840</width>
          <height>2160</height>
          <rate>59.997</rate>
        </mode>
      </monitor>
    </logicalmonitor>
  </configuration>
</monitors>"#;
        let updated = build_monitors_xml(
            &MonitorMode {
                connector: "DP-1".into(),
                vendor: "TSB".into(),
                product: "TV".into(),
                serial: "0x1".into(),
                width: 3840,
                height: 2160,
                refresh: 120.0,
                scale: 1.5,
            },
            Some(existing),
        );
        let parsed = parse_primary_monitor(&updated).expect("primary monitor parses back");
        assert_eq!(parsed.connector, "DP-1");
        assert_eq!((parsed.width, parsed.height), (3840, 2160));
        assert!((parsed.scale - 1.5).abs() < 1e-6);
        assert!(updated.contains("HDMI-1"), "other connector fallback kept");
    }

    #[test]
    fn reads_dconf_background_from_fixture_root() {
        let dir = stage_dir("greeter-test").unwrap();
        let db = dir.join("etc/dconf/db/winpoint-login.d");
        fs::create_dir_all(&db).unwrap();
        fs::write(
            db.join("00-background"),
            "[com/ubuntu/login-screen]\nbackground-picture-uri='file:///usr/local/share/winpoint-login-background/background.png'\nbackground-color='#112233'\nbackground-size='contain'\n",
        )
        .unwrap();
        let b = Buses {
            root: Some(dir.clone()),
            ..Buses::default()
        };
        let state = read_bg_state(&b);
        assert!(state.configured);
        assert_eq!(state.path, "/usr/local/share/winpoint-login-background/background.png");
        assert_eq!(state.color, "#112233");
        assert_eq!(state.size, "contain");
        let _ = fs::remove_dir_all(&dir);
    }
}

