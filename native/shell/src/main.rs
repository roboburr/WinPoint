//! Win11 GNOME native shell (GTK 4, D-G63): the taskbar with its flyouts, Start and the desktop in one process,
//! without WebKit. Content comes from the host's Rust services (`winp-panel --http-only`, see backend.rs); the
//! GNOME extension positions, blurs and focuses the windows (gnome.rs).
//!
//! Environment:
//!   WIN11_SHELL_SURFACES   comma list of surfaces to run (default "panel,start,desktop")
//!   WIN11_SHELL_BACKEND    "port:token" of a running backend instead of starting one (tests)
//!   WIN11_DEV_COMMAND / WIN11_DEV_REPORT   the harness's dev channel (dev.rs)
//!   WIN11_SHELL_ELEVATION  "0": no password prompt (polkit agent) under Hyprland (elevation.rs)
//!
//! shell.restartAll (Windows Update): the backend ends with a restart note and the shell execs itself again
//! (`restart`, backend.rs), so the taskbar runs the new build and the new GTK libraries.
mod audio;
mod backend;
mod core;
mod desktop;
mod dev;
mod elevation;
mod flyouts;
mod gnome;
mod icons;
mod panel;
mod start;
mod theme;
mod wayland;

use gtk::prelude::*;
use gtk::{gio, glib};

pub const PANEL_ID: &str = "io.github.win11shell.Panel";
pub const START_ID: &str = "io.github.win11shell.Start";
pub const DESKTOP_ID: &str = "io.github.win11shell.Desktop";

fn saved_shell_gpu() -> Option<bool> {
    let dir = std::env::var_os("WIN11_GNOME_CONFIG_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(glib::user_config_dir)
            .join("winp-gnome")
    });
    let raw = std::fs::read(dir.join("settings.json")).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    match val.get("winpoint")?.get("renderers")?.get("shell")?.as_str()? {
        "gpu" => Some(true),
        "cpu" => Some(false),
        _ => None,
    }
}

fn main() -> glib::ExitCode {
    // GPU by default (Ubuntu and Omarchy): leave GSK_RENDERER unset so GTK uses its hardware renderer (with
    // automatic fallback if no GPU works). Precedence: GSK_RENDERER, WIN11_SHELL_GL, settings.json
    // winpoint.renderers.shell, then GPU default.
    let use_cairo = match std::env::var("WIN11_SHELL_GL").as_deref() {
        Ok("1") => false,
        Ok("0") => true,
        _ => !saved_shell_gpu().unwrap_or(true),
    };
    if std::env::var_os("GSK_RENDERER").is_none() && use_cairo {
        // SAFETY: first thing in main, before GTK or any other thread starts.
        unsafe { std::env::set_var("GSK_RENDERER", "cairo") };
        // the user had none: the backend gives an app it launches the user's renderer, not our cairo (host
        // files/actions.rs GPU_KEYS); a marker that a WinPoint parent passed on is the user's already
        if std::env::var_os("WIN11SHELL_USER_GPU").is_none() {
            let user =
                std::env::var("GDK_DEBUG").map_or(serde_json::json!({}), |v| serde_json::json!({ "GDK_DEBUG": v }));
            unsafe { std::env::set_var("WIN11SHELL_USER_GPU", user.to_string()) };
        }
    }
    glib::set_prgname(Some(PANEL_ID));
    let app = gtk::Application::builder()
        .application_id(PANEL_ID)
        .flags(gio::ApplicationFlags::empty())
        .build();
    app.connect_startup(|app| {
        ensure_hypr_bridge();
        let backend = match backend::Backend::connect(core::backend_ready) {
            Ok(backend) => backend,
            Err(error) => {
                eprintln!("winp-shell: backend: {error}");
                app.quit();
                return;
            }
        };
        let shell = core::Shell::new(app, backend);
        shell.on("backend.restart", |_, _| restart());
        theme::install(&shell);
        elevation::install(&shell);
        let surfaces = std::env::var("WIN11_SHELL_SURFACES").unwrap_or_else(|_| "panel,start,desktop".into());
        let wanted = |s: &str| surfaces.split(',').any(|x| x.trim() == s);
        if wanted("panel") {
            panel::install(&shell);
        }
        if wanted("start") {
            start::install(&shell);
        }
        if wanted("desktop") {
            desktop::install(&shell);
        }
        dev::install(&shell);
        // The shell is resident: it lives as long as the session, whatever windows are mapped.
        std::mem::forget(app.hold());
    });
    // Resident: an activate (the extension's open_new_window when it comes back after the lock screen) only shows
    // the taskbar again if the extension closed it.
    app.connect_activate(|_| panel::show_again());
    app.run_with_args::<&str>(&[])
}

/// `shell.restartAll` reached the backend (backend.rs): exec winp-shell again, the installed build with the same
/// arguments, which starts a new backend. The pid, GNOME's launch scope and the Panel identity stay; the windows
/// are gone only while the new image starts. When the exec fails the shell stays, on a new backend, with its
/// Panel name taken back (`after_failed_exec`).
fn restart() {
    let shell = core::shell();
    let Some(note) = shell.backend.take_restart() else {
        shell.backend.answer_restart(true);
        return;
    };
    let error = exec_self(&shell.app, note.token.as_deref());
    eprintln!("winp-shell: restart: {error}; staying on a new backend");
    after_failed_exec(&shell.app);
    shell.backend.answer_restart(true);
}

/// The shell stays after a failed exec: undo what `exec_self` and `Command::exec` changed. The Panel id back on the
/// session bus (exec_self released it for the new image; GApplication's objects are still exported on this
/// connection, so the name is all that is missing): the extension's org.gtk.Actions calls (task view, the power
/// dialog) reach this process again and a later launch of the Panel is not a second taskbar. SIGPIPE ignored again,
/// as Rust's runtime set it at start (a failed `Command::exec` leaves it at SIG_DFL). The same as native/kit
/// app.rs `after_failed_exec` (the shell has no kit dependency).
fn after_failed_exec(app: &gtk::Application) {
    // SAFETY: signal(2) with SIG_IGN; nothing in this process installs a SIGPIPE handler of its own
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    let (Some(bus), Some(id)) = (app.dbus_connection(), app.application_id()) else { return };
    // flags 4: DBUS_NAME_FLAG_DO_NOT_QUEUE
    let reply = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&(id.as_str(), 4u32).to_variant()),
        Some(glib::VariantTy::new("(u)").expect("static type")),
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    );
    match reply.map(|r| r.child_value(0).get::<u32>()) {
        // 1 PRIMARY_OWNER, 4 ALREADY_OWNER
        Ok(Some(1 | 4)) => {}
        Ok(code) => eprintln!("winp-shell: restart: {id} was taken by another instance while the exec failed (RequestName {code:?})"),
        Err(error) => eprintln!("winp-shell: restart: taking {id} back: {error}"),
    }
}

/// The binary a restart execs: this one's path (a binary replaced by rename shows as "<path> (deleted)": that
/// path holds the new build), or the running image when the path is gone (host lib.rs exec_target).
fn exec_target() -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt;
    let path = std::env::current_exe().ok().map(|exe| match exe.as_os_str().as_bytes().strip_suffix(b" (deleted)") {
        Some(path) => std::path::PathBuf::from(std::ffi::OsStr::from_bytes(path)),
        None => exe,
    });
    match path {
        Some(path) if path.is_file() => path,
        _ => std::path::PathBuf::from("/proc/self/exe"),
    }
}

fn exec_self(app: &gtk::Application, token: Option<&str>) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let target = exec_target();
    // the new image must become the primary instance of the Panel id again
    if let (Some(bus), Some(id)) = (app.dbus_connection(), app.application_id()) {
        let _ = bus.call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "ReleaseName",
            Some(&(id.as_str(),).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
        );
        let _ = bus.flush_sync(gio::Cancellable::NONE);
    }
    let mut command = std::process::Command::new(&target);
    command.args(std::env::args_os().skip(1)).env_remove("XDG_ACTIVATION_TOKEN").env_remove("DESKTOP_STARTUP_ID");
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token).env("DESKTOP_STARTUP_ID", token);
    }
    command.exec()
}

/// A bridge started by an earlier release may outlive the shell and retain its D-Bus name.
/// Only stop an obsolete instance of our own installed bridge. A pidfd keeps the signal tied to
/// that process even if its numeric PID is reused.
fn stop_stale_hypr_bridge(bus: &gio::DBusConnection, sibling: &std::path::Path) -> bool {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

    let Ok(reply) = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetConnectionUnixProcessID",
        Some(&("io.github.win11shell.GnomeBridge",).to_variant()),
        Some(glib::VariantTy::new("(u)").expect("static type")),
        gio::DBusCallFlags::NONE,
        500,
        gio::Cancellable::NONE,
    ) else {
        return false;
    };
    let Some(pid) = reply.child_value(0).get::<u32>() else {
        return false;
    };
    if pid == 0 {
        return false;
    }
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd < 0 {
        return false;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    let proc = std::path::PathBuf::from(format!("/proc/{pid}"));
    let (Ok(installed), Ok(running), Ok(path), Ok(args)) = (
        std::fs::canonicalize(sibling),
        std::fs::metadata(proc.join("exe")),
        std::fs::read_link(proc.join("exe")),
        std::fs::read(proc.join("cmdline")),
    ) else {
        return false;
    };
    let path = path.as_os_str().as_bytes();
    let path = path.strip_suffix(b" (deleted)").unwrap_or(path);
    if path != installed.as_os_str().as_bytes()
        || args.split(|b| *b == 0).nth(1) != Some(b"--hypr-bridge".as_slice())
    {
        return false;
    }
    let Ok(current) = std::fs::metadata(&installed) else {
        return false;
    };
    let stale_binary = (running.dev(), running.ino()) != (current.dev(), current.ino());
    let stale_session = std::fs::read(proc.join("environ")).ok().is_some_and(|env| {
        let previous = env
            .split(|b| *b == 0)
            .find_map(|s| s.strip_prefix(b"HYPRLAND_INSTANCE_SIGNATURE="));
        previous.is_some_and(|sig| {
            let current = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE");
            if !current.is_some_and(|s| s.as_bytes() != sig) {
                return false;
            }
            let sig = std::ffi::OsStr::from_bytes(sig);
            let runtime = std::env::var_os("XDG_RUNTIME_DIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| {
                    std::path::PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() }))
                });
            ![
                runtime.join("hypr").join(sig),
                std::path::Path::new("/tmp/hypr").join(sig),
            ]
            .iter()
            .any(|dir| std::os::unix::net::UnixStream::connect(dir.join(".socket.sock")).is_ok())
        })
    });
    if !stale_binary && !stale_session {
        return false;
    }
    unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            fd.as_raw_fd(),
            libc::SIGTERM,
            std::ptr::null::<libc::siginfo_t>(),
            0,
        ) == 0
    }
}

/// Under Hyprland, start the sibling `winp-panel --hypr-bridge` daemon when the D-Bus name is free.
fn ensure_hypr_bridge() {
    if !wayland::is_hyprland() {
        return;
    }
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return;
    };
    let owned = |bus: &gio::DBusConnection| {
        bus.call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&("io.github.win11shell.GnomeBridge",).to_variant()),
            Some(glib::VariantTy::new("(b)").expect("static type")),
            gio::DBusCallFlags::NONE,
            500,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|r| r.child_value(0).get::<bool>())
        .unwrap_or(false)
    };
    let sibling = exec_target().with_file_name("winp-panel");
    if !sibling.is_file() {
        return;
    }
    if owned(&bus) {
        if !stop_stale_hypr_bridge(&bus, &sibling) {
            return;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1500);
        while owned(&bus) {
            if std::time::Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }
    let parent = std::process::id();
    let mut cmd = std::process::Command::new(&sibling);
    cmd.arg("--hypr-bridge");
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(move || {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            if libc::getppid() as u32 != parent {
                libc::_exit(0);
            }
            Ok(())
        });
    }
    let Ok(mut child) = cmd.spawn() else {
        return;
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1500);
    while std::time::Instant::now() < deadline {
        if owned(&bus) {
            // Keep child running until shell exits (PR_SET_PDEATHSIG cleans it up).
            std::mem::forget(child);
            return;
        }
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    std::mem::forget(child);
}
