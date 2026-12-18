//! Hyprland IPC socket client (`.socket.sock` commands and `.socket2.sock` event path).
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

fn runtime_root() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() })))
}

/// Resolve `.socket.sock` or `.socket2.sock` for the running Hyprland instance.
pub(crate) fn socket_path(name: &str) -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
        .ok()
        .filter(|s| !s.is_empty())?;
    let primary = runtime_root().join("hypr").join(&sig).join(name);
    if primary.exists() {
        return Some(primary);
    }
    let fallback = PathBuf::from("/tmp/hypr").join(sig).join(name);
    fallback.exists().then_some(fallback)
}

pub(crate) fn available() -> bool {
    socket_path(".socket.sock").is_some()
}

/// Send one command to Hyprland `.socket.sock` (`j/clients`, `dispatch ...`, `keyword ...`).
pub(crate) fn request(command: &str) -> Option<String> {
    let mut stream = UnixStream::connect(socket_path(".socket.sock")?).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(3))).ok()?;
    stream.write_all(command.as_bytes()).ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()?;
    let mut out = String::new();
    stream.take(4 * 1024 * 1024).read_to_string(&mut out).ok()?;
    Some(out)
}

/// Query JSON from `.socket.sock`.
pub(crate) fn json(command: &str) -> Option<Value> {
    request(command).and_then(|text| serde_json::from_str::<Value>(&text).ok())
}

/// Run a Hyprland `dispatch` command and check `"ok"`.
pub(crate) fn dispatch(args: &str) -> Result<(), String> {
    let reply = request(&format!("dispatch {args}"))
        .ok_or_else(|| format!("Hyprland socket unreachable for dispatch {args}"))?;
    let trimmed = reply.trim();
    if trimmed == "ok" || trimmed.is_empty() {
        Ok(())
    } else {
        Err(trimmed.to_owned())
    }
}

/// Run a `[[BATCH]]` of Hyprland commands joined by `;`.
pub(crate) fn batch(commands: &[String]) -> Option<String> {
    if commands.is_empty() {
        return Some("ok".into());
    }
    request(&format!("[[BATCH]]{}", commands.join(";")))
}

