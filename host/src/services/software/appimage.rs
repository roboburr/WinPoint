//! Only the installer-owned executable, optional icon, and generated launcher are ever removed.
use super::{Paths, Tools, common::*};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const MAX_DESKTOP_BYTES: usize = 128 * 1024;
const MAX_LIST_BYTES: usize = 2 * 1024 * 1024;
const MAX_PNG_BYTES: usize = 2 * 1024 * 1024;
const MAX_SVG_BYTES: usize = 1024 * 1024;
const MAX_ICON_DIM: u32 = 2048;
const MAX_SYMLINK_HOPS: usize = 8;
const MAX_DESKTOP_CANDIDATES: usize = 20;
const MAX_ICON_CANDIDATES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
struct SquashEntry {
    kind: char,
    size: u64,
    path: String,
    link: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct DesktopMeta {
    name: String,
    comment: String,
    version: String,
    categories: String,
    terminal: bool,
    startup_wm_class: String,
    icon_key: String,
    desktop_stem: String,
}

fn manifest(paths: &Paths) -> std::io::Result<Value> {
    match read_json(&paths.state.join("appimages.json"), 2 << 20) {
        Ok(v) if v["version"] == 1 && v["apps"].is_object() => Ok(v),
        Ok(_) => Err(std::io::Error::other("Invalid AppImage manifest")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({"version":1,"apps":{}})),
        Err(e) => Err(e),
    }
}
fn expected_id(desktop: &str) -> Option<&str> {
    desktop
        .strip_prefix("win11shell-appimage-")?
        .strip_suffix(".desktop")
        .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn icon_file_name(value: &Value) -> Option<&str> {
    value["icon"]
        .as_str()
        .filter(|s| matches!(*s, "icon.png" | "icon.svg"))
}
fn image_path(paths: &Paths, id: &str) -> PathBuf {
    paths.managed.join(id).join("application.AppImage")
}
fn desktop_path(paths: &Paths, id: &str) -> PathBuf {
    paths
        .applications
        .join(format!("win11shell-appimage-{id}.desktop"))
}
fn exec(path: &Path) -> String {
    let s = path.to_string_lossy();
    let s = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$")
        .replace('%', "%%");
    format!("\"{s}\" %U")
}
fn clean_line(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}
fn sanitize_categories(raw: &str) -> String {
    let mut parts = Vec::new();
    for part in raw.split(';') {
        let p = part.trim();
        if !p.is_empty()
            && p.len() <= 64
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            parts.push(p);
            if parts.len() >= 12 {
                break;
            }
        }
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("{};", parts.join(";"))
    }
}
fn elf_squashfs_offset_from_reader<R: Read + Seek>(r: &mut R, file_len: u64) -> Option<u64> {
    let mut h = [0u8; 64];
    r.seek(SeekFrom::Start(0)).ok()?;
    r.read_exact(&mut h).ok()?;
    if !h.starts_with(b"\x7fELF") || h.get(8..10) != Some(b"AI") || h.get(10) != Some(&2) {
        return None;
    }
    let class = h[4];
    let be = match h[5] {
        1 => false,
        2 => true,
        _ => return None,
    };
    let read_u16 = |b: &[u8]| {
        if be {
            u16::from_be_bytes([b[0], b[1]])
        } else {
            u16::from_le_bytes([b[0], b[1]])
        }
    };
    let read_u32 = |b: &[u8]| {
        if be {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        }
    };
    let read_u64 = |b: &[u8]| {
        let arr: [u8; 8] = b.try_into().ok()?;
        Some(if be {
            u64::from_be_bytes(arr)
        } else {
            u64::from_le_bytes(arr)
        })
    };
    let (shoff, shentsize, mut shnum) = match class {
        1 => (
            read_u32(&h[32..36]) as u64,
            read_u16(&h[46..48]) as u64,
            read_u16(&h[48..50]) as u64,
        ),
        2 => (
            read_u64(&h[40..48])?,
            read_u16(&h[58..60]) as u64,
            read_u16(&h[60..62]) as u64,
        ),
        _ => return None,
    };
    if shoff == 0 || shentsize == 0 {
        return None;
    }
    if shnum == 0 {
        // Extended section header count lives in sh_size of section header 0.
        if shoff.checked_add(shentsize)? > file_len {
            return None;
        }
        r.seek(SeekFrom::Start(shoff)).ok()?;
        shnum = match class {
            1 if shentsize >= 24 => {
                let mut sh0 = [0u8; 24];
                r.read_exact(&mut sh0).ok()?;
                read_u32(&sh0[20..24]) as u64
            }
            2 if shentsize >= 40 => {
                let mut sh0 = [0u8; 40];
                r.read_exact(&mut sh0).ok()?;
                read_u64(&sh0[32..40])?
            }
            _ => return None,
        };
    }
    if shnum == 0 {
        return None;
    }
    let offset = shoff.checked_add(shentsize.checked_mul(shnum)?)?;
    if offset == 0 || offset.checked_add(4)? > file_len {
        return None;
    }
    let mut magic = [0u8; 4];
    r.seek(SeekFrom::Start(offset)).ok()?;
    r.read_exact(&mut magic).ok()?;
    (magic == *b"hsqs" || magic == *b"sqsh").then_some(offset)
}
fn elf_squashfs_offset(path: &Path) -> Option<u64> {
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file() {
        return None;
    }
    elf_squashfs_offset_from_reader(&mut f, m.len())
}
fn safe_squashfs_rel(s: &str) -> Option<String> {
    if s.is_empty()
        || s.len() > 512
        || s.starts_with('/')
        || s.starts_with('-')
        || s.contains(['\0', '\\', '*', '?', '[', ']'])
        || s.chars().any(char::is_control)
    {
        return None;
    }
    let mut parts = Vec::new();
    for seg in s.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
        parts.push(seg);
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
fn safe_icon_key(s: &str) -> Option<&str> {
    let s = s.trim();
    if s.is_empty()
        || s.len() > 256
        || s.starts_with('-')
        || s == "."
        || s == ".."
        || s.contains(['/', '\\', '\0', '*', '?', '[', ']'])
        || s.chars().any(char::is_control)
    {
        return None;
    }
    Some(s)
}
fn resolve_link(link_path: &str, target: &str) -> Option<String> {
    if target.is_empty()
        || target.len() > 512
        || target.starts_with('/')
        || target.contains(['\0', '\\', '*', '?', '[', ']'])
        || target.chars().any(char::is_control)
    {
        return None;
    }
    let mut parts = match link_path.rsplit_once('/') {
        Some((parent, _)) => parent.split('/').collect::<Vec<_>>(),
        None => Vec::new(),
    };
    for seg in target.split('/') {
        match seg {
            "" | "." => continue,
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return None;
    }
    safe_squashfs_rel(&parts.join("/"))
}
fn split_ws_token(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start_matches(' ');
    let idx = s.find(' ')?;
    let (head, tail) = s.split_at(idx);
    (!head.is_empty()).then_some((head, tail))
}
fn parse_ll_line(line: &str) -> Option<SquashEntry> {
    let (mode, rest) = split_ws_token(line)?;
    let kind = mode.chars().next()?;
    let (_owner, rest) = split_ws_token(rest)?;
    let (size_tok, rest) = split_ws_token(rest)?;
    let size = if kind == 'b' || kind == 'c' {
        return None;
    } else {
        size_tok.parse::<u64>().ok()?
    };
    let (_date, rest) = split_ws_token(rest)?;
    let (_time, rest) = split_ws_token(rest)?;
    let raw = rest.strip_prefix(' ')?;
    let (raw_path, link) = if kind == 'l' {
        let (p, t) = raw.split_once(" -> ")?;
        (p, Some(t.to_string()))
    } else {
        (raw, None)
    };
    let rel = raw_path.strip_prefix("squashfs-root/")?;
    let path = safe_squashfs_rel(rel)?;
    Some(SquashEntry {
        kind,
        size,
        path,
        link,
    })
}
fn run_unsquashfs_ll(
    tools: &Tools,
    path: &Path,
    offset: u64,
    max_depth: Option<u32>,
    targets: &[&str],
) -> Option<Vec<SquashEntry>> {
    let mut cmd = Command::new(&tools.unsquashfs);
    cmd.args(["-no-progress", "-processors", "1", "-o", &offset.to_string()]);
    if let Some(depth) = max_depth {
        cmd.args(["-max-depth", &depth.to_string()]);
    }
    cmd.arg("-ll").arg(path);
    for target in targets {
        cmd.arg(safe_squashfs_rel(target)?);
    }
    let bytes = bounded(cmd, Duration::from_secs(5), MAX_LIST_BYTES).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.lines().filter_map(parse_ll_line).collect())
}
fn cache_ll(
    tools: &Tools,
    path: &Path,
    offset: u64,
    max_depth: Option<u32>,
    targets: &[&str],
    cache: &mut HashMap<String, SquashEntry>,
) -> Vec<SquashEntry> {
    let entries = run_unsquashfs_ll(tools, path, offset, max_depth, targets).unwrap_or_default();
    for entry in &entries {
        cache.insert(entry.path.clone(), entry.clone());
    }
    entries
}
fn resolve_regular_file(
    tools: &Tools,
    path: &Path,
    offset: u64,
    start: &str,
    max_size: u64,
    cache: &mut HashMap<String, SquashEntry>,
) -> Option<SquashEntry> {
    let mut current = safe_squashfs_rel(start)?;
    for _ in 0..=MAX_SYMLINK_HOPS {
        if !cache.contains_key(&current) {
            cache_ll(tools, path, offset, None, &[&current], cache);
        }
        let entry = cache.get(&current)?.clone();
        match entry.kind {
            '-' => return (entry.size <= max_size).then_some(entry),
            'l' => {
                let next = resolve_link(&current, entry.link.as_deref()?)?;
                if next == current {
                    return None;
                }
                current = next;
            }
            _ => return None,
        }
    }
    None
}
fn cat_regular_file(
    tools: &Tools,
    path: &Path,
    offset: u64,
    entry: &SquashEntry,
    max_bytes: usize,
) -> Option<Vec<u8>> {
    if entry.kind != '-' || entry.size > max_bytes as u64 {
        return None;
    }
    let rel = safe_squashfs_rel(&entry.path)?;
    let mut cmd = Command::new(&tools.unsquashfs);
    cmd.args([
        "-no-progress",
        "-processors",
        "1",
        "-o",
        &offset.to_string(),
        "-cat",
    ])
    .arg(path)
    .arg(rel);
    bounded(cmd, Duration::from_secs(5), max_bytes).ok()
}
fn parse_desktop_bytes(bytes: &[u8], rel_path: &str) -> Option<DesktopMeta> {
    let key = glib::KeyFile::new();
    let text = std::str::from_utf8(bytes).ok()?;
    key.load_from_data(text, glib::KeyFileFlags::NONE).ok()?;
    if let Ok(entry_type) = key.string("Desktop Entry", "Type") {
        if entry_type.trim() != "Application" {
            return None;
        }
    }
    if key.boolean("Desktop Entry", "NoDisplay").unwrap_or(false) {
        return None;
    }
    let field = |name: &str, max: usize| {
        key.string("Desktop Entry", name)
            .ok()
            .map(|s| clean_line(&s, max))
            .unwrap_or_default()
    };
    let desktop_stem = Path::new(rel_path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(DesktopMeta {
        name: field("Name", 200),
        comment: field("Comment", 2000),
        version: field("X-AppImage-Version", 100),
        categories: sanitize_categories(&field("Categories", 512)),
        terminal: key.boolean("Desktop Entry", "Terminal").unwrap_or(false),
        startup_wm_class: field("StartupWMClass", 200),
        icon_key: field("Icon", 256),
        desktop_stem,
    })
}
fn load_desktop_meta(
    tools: &Tools,
    path: &Path,
    offset: u64,
    root_entries: &[SquashEntry],
    cache: &mut HashMap<String, SquashEntry>,
) -> Option<DesktopMeta> {
    let is_desktop = |p: &str| p.ends_with(".desktop") && !p.starts_with('.');
    let mut candidates = root_entries
        .iter()
        .filter(|e| !e.path.contains('/') && is_desktop(&e.path) && matches!(e.kind, '-' | 'l'))
        .map(|e| e.path.clone())
        .collect::<Vec<_>>();
    candidates.sort();
    for group in 0..2 {
        let list = if group == 0 {
            candidates.clone()
        } else {
            let apps = cache_ll(
                tools,
                path,
                offset,
                Some(4),
                &["usr/share/applications"],
                cache,
            );
            let mut next = apps
                .into_iter()
                .filter(|e| {
                    e.path.starts_with("usr/share/applications/")
                        && e.path.matches('/').count() == 3
                        && e.path.ends_with(".desktop")
                        && matches!(e.kind, '-' | 'l')
                })
                .map(|e| e.path)
                .collect::<Vec<_>>();
            next.sort();
            next
        };
        for rel in list.into_iter().take(MAX_DESKTOP_CANDIDATES) {
            let Some(entry) =
                resolve_regular_file(tools, path, offset, &rel, MAX_DESKTOP_BYTES as u64, cache)
            else {
                continue;
            };
            let Some(bytes) = cat_regular_file(tools, path, offset, &entry, MAX_DESKTOP_BYTES)
            else {
                continue;
            };
            if let Some(meta) = parse_desktop_bytes(&bytes, &rel) {
                return Some(meta);
            }
        }
    }
    None
}
fn hicolor_rank(size_dir: &str, ext: &str) -> u32 {
    match (size_dir, ext) {
        ("256x256", "png") => 0,
        ("256x256@2", "png") => 1,
        ("512x512", "png") => 2,
        ("192x192", "png") => 3,
        ("128x128", "png") => 4,
        ("128x128@2", "png") => 5,
        ("scalable", "svg") => 6,
        ("96x96", "png") => 7,
        ("64x64", "png") => 8,
        ("48x48", "png") => 9,
        ("32x32", "png") => 10,
        (_, "png") => 11,
        (_, "svg") => 12,
        _ => 13,
    }
}
fn validate_svg_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.is_empty() || bytes.len() > MAX_SVG_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let lower = text.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") {
        return None;
    }
    let doc = roxmltree::Document::parse(text).ok()?;
    if !doc.root_element().tag_name().name().eq_ignore_ascii_case("svg") {
        return None;
    }
    for node in doc.descendants().filter(|n| n.is_element()) {
        let tag = node.tag_name().name();
        if ["script", "foreignobject", "iframe", "embed", "object"]
            .iter()
            .any(|bad| tag.eq_ignore_ascii_case(bad))
        {
            return None;
        }
        for attr in node.attributes() {
            let name = attr.name().to_ascii_lowercase();
            let val = attr.value().trim();
            if name.starts_with("on") {
                return None;
            }
            if name == "href" && !val.is_empty() && !val.starts_with('#') {
                return None;
            }
            if name == "style" {
                let s = val.to_ascii_lowercase();
                if ["http:", "https:", "file:", "ftp:", "data:"]
                    .iter()
                    .any(|p| s.contains(p))
                {
                    return None;
                }
                let mut rest = s.as_str();
                while let Some(idx) = rest.find("url(") {
                    let after = rest[idx + 4..].trim_start().trim_start_matches(['\'', '"']);
                    if !after.starts_with('#') {
                        return None;
                    }
                    rest = &rest[idx + 4..];
                }
            }
        }
    }
    Some("svg")
}
fn validate_icon_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 24
        && bytes.len() <= MAX_PNG_BYTES
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && &bytes[12..16] == b"IHDR"
    {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return ((1..=MAX_ICON_DIM).contains(&w) && (1..=MAX_ICON_DIM).contains(&h))
            .then_some("png");
    }
    validate_svg_bytes(bytes)
}
fn icon_candidates(
    tools: &Tools,
    path: &Path,
    offset: u64,
    root_entries: &[SquashEntry],
    meta: Option<&DesktopMeta>,
    cache: &mut HashMap<String, SquashEntry>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |cand: String| {
        if !out.contains(&cand) {
            out.push(cand);
        }
    };
    if root_entries
        .iter()
        .any(|e| e.path == ".DirIcon" && matches!(e.kind, '-' | 'l'))
    {
        push_unique(".DirIcon".into());
    }
    let key = meta.and_then(|m| safe_icon_key(&m.icon_key));
    if let Some(icon_key) = key {
        for cand in [
            format!("{icon_key}.png"),
            format!("{icon_key}.svg"),
            icon_key.to_string(),
        ] {
            if root_entries
                .iter()
                .any(|e| e.path == cand && matches!(e.kind, '-' | 'l'))
            {
                push_unique(cand);
            }
        }
        let hicolor = cache_ll(
            tools,
            path,
            offset,
            Some(7),
            &["usr/share/icons/hicolor"],
            cache,
        );
        let mut ranked = Vec::new();
        for e in hicolor {
            if !matches!(e.kind, '-' | 'l') {
                continue;
            }
            let Some(rest) = e.path.strip_prefix("usr/share/icons/hicolor/") else {
                continue;
            };
            let parts = rest.split('/').collect::<Vec<_>>();
            if parts.len() != 3 || parts[1] != "apps" {
                continue;
            }
            let (size_dir, file) = (parts[0], parts[2]);
            let Some((stem, ext)) = file.rsplit_once('.') else {
                continue;
            };
            let ext_lower = ext.to_ascii_lowercase();
            if !matches!(ext_lower.as_str(), "png" | "svg") {
                continue;
            }
            let exact = if stem == icon_key {
                0u32
            } else if stem.eq_ignore_ascii_case(icon_key) {
                1u32
            } else {
                continue;
            };
            ranked.push((hicolor_rank(size_dir, &ext_lower), exact, e.path));
        }
        ranked.sort();
        for (_, _, p) in ranked {
            push_unique(p);
        }
    }
    if let Some(stem) = meta
        .map(|m| m.desktop_stem.as_str())
        .filter(|s| !s.is_empty())
    {
        for ext in ["png", "svg"] {
            let cand = format!("{stem}.{ext}");
            if root_entries
                .iter()
                .any(|e| e.path == cand && matches!(e.kind, '-' | 'l'))
            {
                push_unique(cand);
            }
        }
    }
    let mut root_imgs = root_entries
        .iter()
        .filter(|e| {
            !e.path.contains('/')
                && !e.path.starts_with('.')
                && matches!(e.kind, '-' | 'l')
                && Path::new(&e.path)
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("png") || x.eq_ignore_ascii_case("svg"))
        })
        .map(|e| e.path.clone())
        .collect::<Vec<_>>();
    root_imgs.sort();
    if root_imgs.len() == 1 {
        push_unique(root_imgs.remove(0));
    }
    out
}
pub(super) fn worker_inspect(path: &Path, tools: &Tools) -> Result<Value, String> {
    let offset = elf_squashfs_offset(path).ok_or("No embedded squashfs")?;
    let mut cache = HashMap::new();
    let root_entries = cache_ll(tools, path, offset, Some(1), &[], &mut cache);
    if root_entries.is_empty() {
        return Err("Empty AppImage archive".into());
    }
    let meta = load_desktop_meta(tools, path, offset, &root_entries, &mut cache)
        .ok_or("No desktop entry found")?;
    Ok(json!({
        "name": meta.name,
        "version": meta.version,
        "description": meta.comment,
        "categories": meta.categories,
        "terminal": meta.terminal,
        "startupWmClass": meta.startup_wm_class,
    }))
}
pub(super) fn worker_extract_icon(path: &Path, tools: &Tools) -> Result<Vec<u8>, String> {
    let offset = elf_squashfs_offset(path).ok_or("No embedded squashfs")?;
    let mut cache = HashMap::new();
    let root_entries = cache_ll(tools, path, offset, Some(1), &[], &mut cache);
    if root_entries.is_empty() {
        return Err("Empty AppImage archive".into());
    }
    let meta = load_desktop_meta(tools, path, offset, &root_entries, &mut cache);
    let candidates = icon_candidates(tools, path, offset, &root_entries, meta.as_ref(), &mut cache);
    for cand in candidates.into_iter().take(MAX_ICON_CANDIDATES) {
        let Some(entry) =
            resolve_regular_file(tools, path, offset, &cand, MAX_PNG_BYTES as u64, &mut cache)
        else {
            continue;
        };
        let Some(bytes) = cat_regular_file(tools, path, offset, &entry, MAX_PNG_BYTES) else {
            continue;
        };
        if validate_icon_bytes(&bytes).is_some() {
            return Ok(bytes);
        }
    }
    Err("No valid icon found".into())
}
fn extract_icon(path: &Path, tools: &Tools) -> Option<(&'static str, Vec<u8>)> {
    let _slot = super::worker::metadata_slot();
    let mut cmd = super::worker::command(&tools.worker, path);
    cmd.arg("--extract-appimage-icon").arg(path);
    let bytes = bounded(cmd, Duration::from_secs(12), MAX_PNG_BYTES).ok()?;
    let ext = validate_icon_bytes(&bytes)?;
    Some((ext, bytes))
}

pub(super) fn record(paths: &Paths, desktop: &str) -> Option<Value> {
    let id = expected_id(desktop)?;
    let value = manifest(paths).ok()?["apps"][id].clone();
    if value["id"] == id && value["desktopId"] == desktop {
        Some(value)
    } else {
        None
    }
}
pub(super) fn validate(paths: &Paths, value: &Value) -> Result<(), String> {
    let id = value["id"]
        .as_str()
        .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Invalid managed AppImage id")?;
    if !value["icon"].is_null() && icon_file_name(value).is_none() {
        return Err("Invalid managed AppImage icon".into());
    }
    let dir = paths.managed.join(id);
    let metadata = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
    if !metadata.is_dir()
        || metadata.file_type().is_symlink()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o022 != 0
    {
        return Err("The managed application directory changed".into());
    }
    let path = image_path(paths, id);
    if let Ok(m) = fs::symlink_metadata(&path) {
        if !m.is_file()
            || m.file_type().is_symlink()
            || m.uid() != unsafe { libc::geteuid() }
            || m.nlink() != 1
        {
            return Err("The managed application file changed".into());
        }
    }
    if let Some(icon_name) = icon_file_name(value) {
        let icon_path = dir.join(icon_name);
        if let Ok(m) = fs::symlink_metadata(&icon_path) {
            if !m.is_file()
                || m.file_type().is_symlink()
                || m.uid() != unsafe { libc::geteuid() }
                || m.nlink() != 1
            {
                return Err("The managed application icon changed".into());
            }
        }
    }
    let path = desktop_path(paths, id);
    if let Ok(m) = fs::symlink_metadata(&path) {
        if !m.is_file()
            || m.file_type().is_symlink()
            || m.uid() != unsafe { libc::geteuid() }
            || m.nlink() != 1
        {
            return Err("The managed application launcher changed".into());
        }
        let key = glib::KeyFile::new();
        key.load_from_file(&path, glib::KeyFileFlags::NONE)
            .map_err(|e| e.to_string())?;
        if key
            .string("Desktop Entry", "X-Win11Shell-AppImageId")
            .ok()
            .as_deref()
            != Some(id)
            || key.string("Desktop Entry", "Exec").ok().as_deref()
                != Some(exec(&image_path(paths, id)).as_str())
        {
            return Err("The managed application launcher changed".into());
        }
    }
    Ok(())
}
pub(super) fn install(
    paths: &Paths,
    tools: &Tools,
    stage: &Path,
    info: &Value,
    cancel: &AtomicBool,
    update: &dyn Fn(u32),
) -> Result<Value, String> {
    private_dir(&paths.managed).map_err(|e| e.to_string())?;
    user_dir(&paths.applications).map_err(|e| e.to_string())?;
    let ident = id().map_err(|e| e.to_string())?;
    let dir = paths.managed.join(&ident);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|e| e.to_string())?;
    let created_desktop = std::cell::Cell::new(false);
    let created_target = std::cell::Cell::new(false);
    let created_icon: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    let target = image_path(paths, &ident);
    let desktop = desktop_path(paths, &ident);
    let result = (|| {
        let mut source = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(stage)
            .map_err(|e| e.to_string())?;
        let size = source.metadata().map_err(|e| e.to_string())?.len();
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&target)
            .map_err(|e| e.to_string())?;
        created_target.set(true);
        let mut checksum =
            glib::Checksum::new(glib::ChecksumType::Sha256).ok_or("SHA256 unavailable")?;
        let mut buffer = [0u8; 128 * 1024];
        let (mut done, mut last) = (0u64, 0u32);
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err("cancelled_copy".into());
            }
            let n = source.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            checksum.update(&buffer[..n]);
            done += n as u64;
            let pc = ((done.saturating_mul(90)) / size.max(1)) as u32;
            if pc != last {
                update(pc.min(90));
                last = pc;
            }
        }
        if checksum.string().as_deref() != info["_sha256"].as_str() {
            return Err("The installation file changed".into());
        }
        out.set_permissions(fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
        out.sync_all().map_err(|e| e.to_string())?;
        drop(out);
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled_copy".into());
        }
        let mut icon_name: Option<String> = None;
        let mut icon_entry = "application-x-executable".to_string();
        if let Some((ext, bytes)) = extract_icon(&target, tools) {
            let file_name = format!("icon.{ext}");
            let icon_target = dir.join(&file_name);
            if atomic_new(&icon_target, &bytes, 0o644).is_ok() {
                icon_entry = icon_target.to_string_lossy().into_owned();
                *created_icon.borrow_mut() = Some(icon_target);
                icon_name = Some(file_name);
            }
        }
        update(95);
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled_copy".into());
        }
        let title = clean_line(info["name"].as_str().unwrap_or("AppImage"), 200);
        let title = if title.is_empty() {
            "AppImage".to_string()
        } else {
            title
        };
        let categories = info["_categories"]
            .as_str()
            .map(sanitize_categories)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Utility;".to_string());
        let terminal = if info["_terminal"] == true {
            "true"
        } else {
            "false"
        };
        let key = glib::KeyFile::new();
        for (k, v) in [
            ("Type", "Application"),
            ("Name", title.as_str()),
            ("Exec", exec(&target).as_str()),
            ("TryExec", target.to_string_lossy().as_ref()),
            ("Icon", icon_entry.as_str()),
            ("Terminal", terminal),
            ("Categories", categories.as_str()),
            ("X-Win11Shell-AppImageId", ident.as_str()),
        ] {
            key.set_string("Desktop Entry", k, v);
        }
        if let Some(comment) = info["_comment"]
            .as_str()
            .map(|s| clean_line(s, 2000))
            .filter(|s| !s.is_empty())
        {
            key.set_string("Desktop Entry", "Comment", &comment);
        }
        if let Some(wm_class) = info["_startupWmClass"]
            .as_str()
            .map(|s| clean_line(s, 200))
            .filter(|s| !s.is_empty())
        {
            key.set_string("Desktop Entry", "StartupWMClass", &wm_class);
        }
        let _lock = lock(&paths.state).map_err(|e| e.to_string())?;
        if desktop.exists() {
            return Err("Application launcher already exists".into());
        }
        atomic_new(&desktop, key.to_data().as_bytes(), 0o644).map_err(|e| e.to_string())?;
        created_desktop.set(true);
        let mut record = json!({"id":ident,"desktopId":format!("win11shell-appimage-{ident}.desktop"),"name":title,"version":info["version"],"sha256":info["_sha256"],"installedAt":now()});
        if let Some(icon_file) = icon_name {
            record["icon"] = json!(icon_file);
        }
        let mut all = manifest(paths).map_err(|e| e.to_string())?;
        all["apps"][&ident] = record.clone();
        write_json(&paths.state.join("appimages.json"), &all).map_err(|e| e.to_string())?;
        Ok(record)
    })();
    if result.is_err() {
        if created_desktop.get() {
            let _ = fs::remove_file(&desktop);
        }
        if let Some(icon_path) = created_icon.borrow().as_ref() {
            let _ = fs::remove_file(icon_path);
        }
        if created_target.get() {
            let _ = fs::remove_file(&target);
        }
        let _ = fs::remove_dir(&dir);
    }
    result
}
pub(super) fn remove(paths: &Paths, value: &Value) -> Result<(), String> {
    let _lock = lock(&paths.state).map_err(|e| e.to_string())?;
    let id = value["id"].as_str().ok_or("Invalid application")?;
    let mut all = manifest(paths).map_err(|e| e.to_string())?;
    if all["apps"][id].is_null() {
        return Err("The managed application is no longer registered".into());
    }
    let stored = all["apps"][id].clone();
    validate(paths, &stored)?;
    let mut targets = vec![desktop_path(paths, id), image_path(paths, id)];
    if let Some(icon_name) = icon_file_name(&stored) {
        targets.push(paths.managed.join(id).join(icon_name));
    }
    for path in targets {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    } // Unexpected files, including user documents, are deliberately left in the directory.
    let _ = fs::remove_dir(paths.managed.join(id));
    all["apps"].as_object_mut().unwrap().remove(id);
    write_json(&paths.state.join("appimages.json"), &all).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_elf64_appimage(ai_ver: u8, be: bool, shoff: u64, shent: u16, shnum: u16, magic: &[u8; 4]) -> Vec<u8> {
        let mut buf = vec![0u8; (shoff + (shent as u64) * (shnum as u64) + 16) as usize];
        buf[0..4].copy_from_slice(b"\x7fELF");
        buf[4] = 2;
        buf[5] = if be { 2 } else { 1 };
        buf[8..10].copy_from_slice(b"AI");
        buf[10] = ai_ver;
        if be {
            buf[40..48].copy_from_slice(&shoff.to_be_bytes());
            buf[58..60].copy_from_slice(&shent.to_be_bytes());
            buf[60..62].copy_from_slice(&shnum.to_be_bytes());
        } else {
            buf[40..48].copy_from_slice(&shoff.to_le_bytes());
            buf[58..60].copy_from_slice(&shent.to_le_bytes());
            buf[60..62].copy_from_slice(&shnum.to_le_bytes());
        }
        let off = (shoff + (shent as u64) * (shnum as u64)) as usize;
        buf[off..off + 4].copy_from_slice(magic);
        buf
    }

    #[test]
    fn elf_offset_parsing() {
        let data = make_elf64_appimage(2, false, 128, 64, 3, b"hsqs");
        let len = data.len() as u64;
        assert_eq!(elf_squashfs_offset_from_reader(&mut Cursor::new(&data), len), Some(320));

        let data_be = make_elf64_appimage(2, true, 128, 64, 2, b"sqsh");
        let len_be = data_be.len() as u64;
        assert_eq!(elf_squashfs_offset_from_reader(&mut Cursor::new(&data_be), len_be), Some(256));

        // Extended section count (e_shnum == 0 -> sh_size in section header 0)
        let mut ext = vec![0u8; 128 + 64 * 2 + 8];
        ext[0..4].copy_from_slice(b"\x7fELF");
        ext[4] = 2;
        ext[5] = 1;
        ext[8..11].copy_from_slice(b"AI\x02");
        ext[40..48].copy_from_slice(&128u64.to_le_bytes());
        ext[58..60].copy_from_slice(&64u16.to_le_bytes());
        ext[128 + 32..128 + 40].copy_from_slice(&2u64.to_le_bytes());
        ext[256..260].copy_from_slice(b"hsqs");
        let ext_len = ext.len() as u64;
        assert_eq!(elf_squashfs_offset_from_reader(&mut Cursor::new(&ext), ext_len), Some(256));

        // ELF32 big-endian
        let mut e32 = vec![0u8; 64 + 40 * 2 + 4];
        e32[0..4].copy_from_slice(b"\x7fELF");
        e32[4] = 1;
        e32[5] = 2;
        e32[8..11].copy_from_slice(b"AI\x02");
        e32[32..36].copy_from_slice(&64u32.to_be_bytes());
        e32[46..48].copy_from_slice(&40u16.to_be_bytes());
        e32[48..50].copy_from_slice(&2u16.to_be_bytes());
        e32[144..148].copy_from_slice(b"sqsh");
        let e32_len = e32.len() as u64;
        assert_eq!(elf_squashfs_offset_from_reader(&mut Cursor::new(&e32), e32_len), Some(144));

        // Type 1 and bad magic rejected
        let t1 = make_elf64_appimage(1, false, 128, 64, 1, b"hsqs");
        let t1_len = t1.len() as u64;
        assert_eq!(elf_squashfs_offset_from_reader(&mut Cursor::new(&t1), t1_len), None);
        let bad = make_elf64_appimage(2, false, 128, 64, 1, b"NOPE");
        let bad_len = bad.len() as u64;
        assert_eq!(elf_squashfs_offset_from_reader(&mut Cursor::new(&bad), bad_len), None);

        // Overflowing header fields rejected
        let mut ovf = vec![0u8; 64];
        ovf[0..4].copy_from_slice(b"\x7fELF");
        ovf[4] = 2;
        ovf[5] = 1;
        ovf[8..11].copy_from_slice(b"AI\x02");
        ovf[40..48].copy_from_slice(&u64::MAX.to_le_bytes());
        ovf[58..60].copy_from_slice(&64u16.to_le_bytes());
        ovf[60..62].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(elf_squashfs_offset_from_reader(&mut Cursor::new(&ovf), 64), None);
    }

    #[test]
    fn path_and_link_validation() {
        assert_eq!(safe_squashfs_rel(".DirIcon").as_deref(), Some(".DirIcon"));
        assert_eq!(
            safe_squashfs_rel("usr/share/icons/hicolor/256x256/apps/My App.png").as_deref(),
            Some("usr/share/icons/hicolor/256x256/apps/My App.png")
        );
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../b",
            "-flag",
            "a*b",
            "a?b",
            "a[0]",
            "a\\b",
            "a\nb",
            "a//b",
        ] {
            assert_eq!(safe_squashfs_rel(bad), None, "expected reject for {bad:?}");
        }
        assert_eq!(safe_icon_key("whatrust"), Some("whatrust"));
        assert_eq!(safe_icon_key("../whatrust"), None);
        assert_eq!(safe_icon_key("a/b"), None);

        assert_eq!(resolve_link(".DirIcon", "whatRust.png").as_deref(), Some("whatRust.png"));
        assert_eq!(
            resolve_link("usr/share/applications/a.png", "../icons/hicolor/128x128/apps/a.png")
                .as_deref(),
            Some("usr/share/icons/hicolor/128x128/apps/a.png")
        );
        assert_eq!(resolve_link("usr/a.png", "../../etc/passwd"), None);
        assert_eq!(resolve_link("a.png", "/etc/passwd"), None);
    }

    #[test]
    fn parse_ll_and_desktop() {
        let root = "drwxr-xr-x root/root               174 2026-11-26 22:50 squashfs-root";
        assert_eq!(parse_ll_line(root), None);
        let file = "-rw-r--r-- root/root              6259 2026-11-26 22:48 squashfs-root/My App.png";
        assert_eq!(
            parse_ll_line(file),
            Some(SquashEntry {
                kind: '-',
                size: 6259,
                path: "My App.png".into(),
                link: None
            })
        );
        let sym = "lrwxrwxrwx root/root                12 2026-11-26 22:50 squashfs-root/.DirIcon -> whatRust.png";
        assert_eq!(
            parse_ll_line(sym),
            Some(SquashEntry {
                kind: 'l',
                size: 12,
                path: ".DirIcon".into(),
                link: Some("whatRust.png".into())
            })
        );
        let dev = "crw-rw-rw- root/root              1, 3 2026-11-26 22:50 squashfs-root/dev/null";
        assert_eq!(parse_ll_line(dev), None);

        let whatrust = b"[Desktop Entry]\nCategories=\nExec=whatrust\nStartupWMClass=whatrust\nIcon=whatrust\nName=whatRust\nTerminal=false\nType=Application\n";
        let m = parse_desktop_bytes(whatrust, "usr/share/applications/whatRust.desktop").unwrap();
        assert_eq!(m.name, "whatRust");
        assert_eq!(m.startup_wm_class, "whatrust");
        assert_eq!(m.icon_key, "whatrust");
        assert_eq!(m.categories, "");
        assert!(!m.terminal);

        let sunshine = b"[Desktop Entry]\nCategories=RemoteAccess;Network;bad/cat;ok-cat;\nComment=Self-hosted game stream host\nIcon=sunshine\nName=Sunshine\nTerminal=true\nType=Application\nX-AppImage-Version=2026.914.233613\n";
        let s = parse_desktop_bytes(sunshine, "dev.lizardbyte.app.Sunshine.desktop").unwrap();
        assert_eq!(s.name, "Sunshine");
        assert_eq!(s.version, "2026.914.233613");
        assert_eq!(s.comment, "Self-hosted game stream host");
        assert_eq!(s.categories, "RemoteAccess;Network;ok-cat;");
        assert!(s.terminal);

        let hidden = b"[Desktop Entry]\nType=Application\nName=Hidden\nNoDisplay=true\n";
        assert_eq!(parse_desktop_bytes(hidden, "hidden.desktop"), None);
    }

    #[test]
    fn icon_validation() {
        let mut png = vec![0u8; 32];
        png[0..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&256u32.to_be_bytes());
        png[20..24].copy_from_slice(&256u32.to_be_bytes());
        assert_eq!(validate_icon_bytes(&png), Some("png"));

        png[16..20].copy_from_slice(&4096u32.to_be_bytes());
        assert_eq!(validate_icon_bytes(&png), None);

        let good_svg = br##"<svg xmlns="http://www.w3.org/2000/svg"><defs><linearGradient id="g"/></defs><rect href="#g" style="fill:url(#g)"/></svg>"##;
        assert_eq!(validate_icon_bytes(good_svg), Some("svg"));

        for bad_svg in [
            br#"<!DOCTYPE svg><svg xmlns="http://www.w3.org/2000/svg"/>"#.as_slice(),
            br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#,
            br#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"/>"#,
            br#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><image xlink:href="https://example.com/a.png"/></svg>"#,
            br#"<svg xmlns="http://www.w3.org/2000/svg"><rect style="fill:url(https://example.com/a)"/></svg>"#,
        ] {
            assert_eq!(validate_icon_bytes(bad_svg), None);
        }
    }

    #[test]
    fn manifest_validate_and_remove_with_icon() {
        let root = std::env::temp_dir().join(format!("winpoint-appimage-test-{}", id().unwrap()));
        let paths = Paths {
            state: root.join("state"),
            cache: root.join("cache"),
            plans: root.join("plans"),
            jobs: root.join("jobs"),
            staging: root.join("staging"),
            operations: root.join("ops"),
            managed: root.join("managed"),
            applications: root.join("applications"),
        };
        private_dir(&paths.state).unwrap();
        private_dir(&paths.managed).unwrap();
        user_dir(&paths.applications).unwrap();

        let ident = "0123456789abcdef0123456789abcdef";
        let app_dir = paths.managed.join(ident);
        fs::DirBuilder::new().mode(0o700).create(&app_dir).unwrap();
        fs::write(app_dir.join("application.AppImage"), b"bin").unwrap();
        fs::write(app_dir.join("icon.png"), b"png").unwrap();
        let desktop_id = format!("win11shell-appimage-{ident}.desktop");
        let desktop_content = format!(
            "[Desktop Entry]\nType=Application\nName=Demo\nExec={}\nIcon={}\nX-Win11Shell-AppImageId={ident}\n",
            exec(&image_path(&paths, ident)),
            app_dir.join("icon.png").display()
        );
        fs::write(paths.applications.join(&desktop_id), desktop_content).unwrap();

        let rec = json!({"id": ident, "desktopId": desktop_id, "name": "Demo", "icon": "icon.png"});
        write_json(&paths.state.join("appimages.json"), &json!({"version": 1, "apps": { ident: rec }})).unwrap();
        assert!(validate(&paths, &rec).is_ok());

        // Bad icon name in manifest must be rejected
        let mut bad_rec = rec.clone();
        bad_rec["icon"] = json!("../evil.png");
        assert!(validate(&paths, &bad_rec).is_err());

        // Removal deletes icon, binary, launcher, and empty dir
        remove(&paths, &rec).unwrap();
        assert!(!app_dir.exists());
        assert!(!paths.applications.join(&desktop_id).exists());

        // Old record without "icon" field still validates and removes cleanly
        fs::DirBuilder::new().mode(0o700).create(&app_dir).unwrap();
        fs::write(app_dir.join("application.AppImage"), b"bin").unwrap();
        fs::write(
            paths.applications.join(&desktop_id),
            format!(
                "[Desktop Entry]\nType=Application\nName=Old\nExec={}\nX-Win11Shell-AppImageId={ident}\n",
                exec(&image_path(&paths, ident))
            ),
        )
        .unwrap();
        let old_rec = json!({"id": ident, "desktopId": desktop_id, "name": "Old"});
        write_json(&paths.state.join("appimages.json"), &json!({"version": 1, "apps": { ident: old_rec }})).unwrap();
        assert!(validate(&paths, &old_rec).is_ok());
        remove(&paths, &old_rec).unwrap();
        assert!(!app_dir.exists());

        let _ = fs::remove_dir_all(&root);
    }
}
