//! File type and identity checks shared between Explorer and winp-launch.
use serde_json::{Value, json};
use std::{
    ffi::CString,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

pub(crate) fn installation_package(ext: &str) -> bool {
    matches!(ext, "deb" | "flatpak" | "flatpakref" | "snap" | "appimage")
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Shell {
        interpreter: &'static str,
        option: Option<String>,
    },
    AppImage {
        machine: u16,
        class: u8,
        endian: u8,
    },
}
impl Kind {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Shell { .. } => "shell",
            Self::AppImage { .. } => "appimage",
        }
    }
}

/// Use known shell interpreters directly, never interpret the script's pathname
/// as shell code or resolve an interpreter through a script-controlled PATH.
fn shell_kind(header: &[u8]) -> Option<Kind> {
    let line = header
        .strip_prefix(b"#!")?
        .split(|byte| *byte == b'\n')
        .next()?;
    let mut parts = std::str::from_utf8(line).ok()?.split_ascii_whitespace();
    let shell = match parts.next()? {
        "/usr/bin/env" | "/bin/env" => parts.next()?,
        absolute => absolute
            .strip_prefix("/bin/")
            .or_else(|| absolute.strip_prefix("/usr/bin/"))?,
    };
    let interpreter = match shell {
        "sh" => "/bin/sh",
        "bash" => "/bin/bash",
        "dash" => "/bin/dash",
        "zsh" => "/bin/zsh",
        _ => return None,
    };
    // These standard shell flags preserve ordinary shebang semantics. -c and
    // flags which source a different file are intentionally not recognised.
    let option = parts.next().map(|option| {
        option
            .strip_prefix('-')
            .filter(|flags| {
                !flags.is_empty() && flags.chars().all(|c| matches!(c, 'e' | 'u' | 'x' | 'f'))
            })
            .map(|_| option.to_owned())
    });
    if matches!(option, Some(None)) || parts.next().is_some() {
        return None;
    }
    Some(Kind::Shell {
        interpreter,
        option: option.flatten(),
    })
}

fn appimage_kind(header: &[u8]) -> Option<Kind> {
    if !header.starts_with(b"\x7fELF")
        || header.get(8..10) != Some(b"AI")
        || !header
            .get(10)
            .is_some_and(|version| matches!(version, 1 | 2))
    {
        return None;
    }
    let class = *header.get(4)?;
    let endian = *header.get(5)?;
    let expected_size = match class {
        1 => 52,
        2 => 64,
        _ => return None,
    };
    if header.len() < expected_size || header[6] != 1 {
        return None;
    }
    let read_u16 = |offset: usize| {
        let bytes = [header[offset], header[offset + 1]];
        match endian {
            1 => Some(u16::from_le_bytes(bytes)),
            2 => Some(u16::from_be_bytes(bytes)),
            _ => None,
        }
    };
    if !matches!(read_u16(16)?, 2 | 3) {
        return None;
    }
    let machine = read_u16(18)?;
    Some(Kind::AppImage {
        machine,
        class,
        endian,
    })
}

pub(crate) struct Candidate {
    path: PathBuf,
    file: File,
    pub(crate) kind: Kind,
    metadata: Metadata,
}

/// Reopen after confirmation and compare the file identity, including ctime so
/// a changed size, content, permissions, or replaced inode cannot silently run.
fn identity(metadata: &Metadata) -> String {
    json!([
        metadata.dev(),
        metadata.ino(),
        metadata.len(),
        metadata.mtime(),
        metadata.mtime_nsec(),
        metadata.ctime(),
        metadata.ctime_nsec(),
        metadata.mode()
    ])
    .to_string()
}
pub(crate) fn read_candidate(path: &Path) -> io::Result<Option<Candidate>> {
    let ext = extension(path);
    if !matches!(ext.as_str(), "sh" | "bash" | "appimage") || !path.is_file() {
        return Ok(None);
    }
    let real_path = path.canonicalize()?;
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&real_path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Ok(None);
    }
    const HEADER_SIZE: usize = 256;
    let mut limited = (&mut file).take(HEADER_SIZE as u64);
    let mut bytes = Vec::new();
    limited.read_to_end(&mut bytes)?;
    // A shell shebang must be complete within Linux's shebang buffer. Do not
    // guess what an over-long first line might mean.
    let kind = if ext == "appimage" {
        appimage_kind(&bytes)
    } else if bytes.contains(&b'\n') || bytes.len() < HEADER_SIZE {
        shell_kind(&bytes)
    } else {
        None
    };
    Ok(kind.map(|kind| Candidate {
        path: real_path,
        file,
        metadata,
        kind,
    }))
}

fn native_appimage(machine: u16, class: u8, endian: u8) -> bool {
    endian == 1
        && match std::env::consts::ARCH {
            "x86_64" => (machine == 62 && class == 2) || (machine == 3 && class == 1),
            "aarch64" => machine == 183 && class == 2,
            _ => false,
        }
}
fn may_execute(path: &Path) -> bool {
    CString::new(path.as_os_str().as_bytes())
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0)
}

impl Candidate {
    /// Whether a one-time run is possible, whether it requires explicit chmod
    /// permission, and any reason the action is unavailable.
    pub(crate) fn permission(&self) -> (bool, bool, Option<&'static str>) {
        match self.kind {
            Kind::Shell { interpreter, .. } => {
                if may_execute(Path::new(interpreter)) {
                    (true, false, None)
                } else {
                    (false, false, Some("files_launch.scriptInterpreterMissing"))
                }
            }
            Kind::AppImage {
                machine,
                class,
                endian,
            } => {
                if !native_appimage(machine, class, endian) {
                    return (false, false, Some("files_launch.appImageArchitecture"));
                }
                let mode = self.metadata.mode();
                if mode & 0o6000 != 0 {
                    return (false, false, Some("files_launch.appImagePermissions"));
                }
                if may_execute(&self.path) {
                    (true, false, None)
                } else if self.metadata.uid() == unsafe { libc::geteuid() } && mode & 0o100 == 0 {
                    (true, true, None)
                } else {
                    (false, false, Some("files_launch.appImagePermissions"))
                }
            }
        }
    }
    pub(crate) fn unchanged(&self) -> bool {
        fs::metadata(&self.path).is_ok_and(|current| identity(&current) == identity(&self.metadata))
            && self
                .file
                .metadata()
                .is_ok_and(|current| identity(&current) == identity(&self.metadata))
    }
    pub(crate) fn identity(&self) -> String {
        identity(&self.metadata)
    }

    /// Add just the owner execute bit to the checked file. Keep the existing
    /// file descriptor so a pathname swap cannot change the program we start.
    fn grant_permission(&self) -> io::Result<()> {
        self.file
            .set_permissions(fs::Permissions::from_mode(self.metadata.mode() | 0o100))?;
        let changed = self.file.metadata()?;
        if !fs::metadata(&self.path).is_ok_and(|current| identity(&current) == identity(&changed))
            || !may_execute(&self.path)
        {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(())
    }

    fn command(&self) -> Command {
        let fd = self.file.as_raw_fd();
        let fd_path = format!("/proc/self/fd/{fd}");
        let mut command = match &self.kind {
            Kind::Shell {
                interpreter,
                option,
            } => {
                let mut command = Command::new(interpreter);
                command.args(option.as_slice()).arg(fd_path);
                command
            }
            Kind::AppImage { .. } => {
                let mut command = Command::new(fd_path);
                command.arg0(&self.path);
                command
            }
        };
        if let Some(parent) = self.path.parent() {
            command.current_dir(parent);
        }
        // The helper has already entered the external app's systemd unit.
        // A child reads or executes this very inode even if its name was
        // replaced. The descriptor is close-on-exec everywhere except the
        // newly spawned child, and the original working directory is kept.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command
    }
}

/// The detached launcher repeats identity and permission checks and then
/// executes through the opened descriptor. The outer API also checks the
/// identity so callers can immediately show actionable stale-file errors.
#[allow(dead_code)] // called by the standalone winp-launch binary
pub(crate) fn run(request: &Value, lang: crate::i18n::Lang) -> Result<(), String> {
    let tr = |key| crate::i18n::tr(lang, key);
    let path = request["path"]
        .as_str()
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| tr("files_launch.notRunnableProgram"))?;
    let candidate = read_candidate(path)
        .map_err(|cause| cause.to_string())?
        .ok_or_else(|| tr("files_launch.notRunnableProgram"))?;
    if request["identity"].as_str() != Some(&candidate.identity()) || !candidate.unchanged() {
        return Err(tr("files_launch.programChanged"));
    }
    let (can_run, needs_permission, reason) = candidate.permission();
    if !can_run {
        return Err(tr(reason.unwrap_or("files_launch.notRunnableProgram")));
    }
    if needs_permission {
        if request["allowExecute"] != true {
            return Err(tr("files_launch.executePermissionRequired"));
        }
        candidate
            .grant_permission()
            .map_err(|_| tr("files_launch.appImagePermissions"))?;
    }
    // Spawn in the helper's app unit. It contains the external environment
    // prepared by launch_gio and no backend memory limit.
    candidate
        .command()
        .spawn()
        .map_err(|cause| cause.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NUMBER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "winp-downloaded-program-{}-{}",
                std::process::id(),
                NUMBER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn recognized_shells_and_safe_flags_only() {
        assert_eq!(
            shell_kind(b"#!/bin/sh\nexit 0\n"),
            Some(Kind::Shell {
                interpreter: "/bin/sh",
                option: None
            })
        );
        assert_eq!(
            shell_kind(b"#!/bin/bash -eu\nexit 0\n"),
            Some(Kind::Shell {
                interpreter: "/bin/bash",
                option: Some("-eu".into())
            })
        );
        assert_eq!(
            shell_kind(b"#!/usr/bin/env bash\nexit 0\n"),
            Some(Kind::Shell {
                interpreter: "/bin/bash",
                option: None
            })
        );
        for invalid in [
            b"#!/bin/sh -c\n".as_slice(),
            b"#!/usr/bin/env bash --rcfile\n",
            b"#!/tmp/sh\n",
            b"plain text\n",
        ] {
            assert_eq!(shell_kind(invalid), None);
        }
    }

    #[test]
    fn shell_script_without_execute_permission_runs_from_confirmed_fd() {
        let temp = Temp::new();
        let script = temp.0.join("installer ; quoted ' path.sh");
        fs::write(&script, "#!/bin/sh\nprintf correct > result\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o600)).unwrap();
        let candidate = read_candidate(&script).unwrap().unwrap();
        assert_eq!(candidate.permission(), (true, false, None));
        let original_identity = candidate.identity();
        // A replaced pathname cannot be executed through the opened descriptor.
        fs::rename(&script, temp.0.join("confirmed.sh")).unwrap();
        fs::write(&script, "#!/bin/sh\nprintf replacement > result\n").unwrap();
        assert_ne!(
            original_identity,
            read_candidate(&script).unwrap().unwrap().identity()
        );
        assert!(!candidate.unchanged());
        assert!(candidate.command().status().unwrap().success());
        assert_eq!(
            fs::read_to_string(temp.0.join("result")).unwrap(),
            "correct"
        );
        assert_eq!(
            fs::metadata(temp.0.join("confirmed.sh")).unwrap().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn rejects_modified_script_and_missing_identity_before_spawning() {
        let temp = Temp::new();
        let script = temp.0.join("setup.sh");
        fs::write(&script, "#!/bin/sh\ntouch must-not-run\n").unwrap();
        let candidate = read_candidate(&script).unwrap().unwrap();
        let lang = crate::i18n::Lang::En;
        assert!(run(&json!({"path":script}), lang).is_err());
        fs::write(&script, "#!/bin/sh\ntouch must-not-run-2\n").unwrap();
        assert!(
            run(
                &json!({"path":script,"identity":candidate.identity()}),
                lang
            )
            .is_err()
        );
        assert!(!temp.0.join("must-not-run").exists());
        assert!(!temp.0.join("must-not-run-2").exists());
    }

    #[test]
    fn appimage_signature_and_permission_changes_are_explicit() {
        let temp = Temp::new();
        let path = temp.0.join("fixture.AppImage");
        // Use the system's harmless ELF program for the native class/arch, with
        // only its reserved AppImage identification bytes set. No test fixture
        // invokes a downloaded binary or installs anything.
        let mut elf = fs::read("/bin/sh").unwrap();
        elf[8..11].copy_from_slice(b"AI\x02");
        fs::write(&path, &elf).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let candidate = read_candidate(&path).unwrap().unwrap();
        assert_eq!(candidate.kind.name(), "appimage");
        assert_eq!(candidate.permission(), (true, true, None));
        let lang = crate::i18n::Lang::En;
        assert!(run(&json!({"path":path,"identity":candidate.identity()}), lang).is_err());
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o640);
        candidate.grant_permission().unwrap();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o740);
        let mut command = candidate.command();
        command
            .stdin(std::process::Stdio::null())
            .env_remove("BASH_ENV")
            .env_remove("ENV");
        assert!(command.status().unwrap().success());
        elf[8] = 0;
        fs::write(&path, &elf).unwrap();
        assert!(read_candidate(&path).unwrap().is_none());
    }

    #[test]
    fn package_routes_are_case_insensitive_and_do_not_classify_as_scripts() {
        for path in ["x.DEB", "x.flatpak", "x.Flatpakref", "x.snap", "x.APPIMAGE"] {
            assert!(installation_package(&extension(Path::new(path))));
        }
        assert!(!installation_package("sh"));
    }
}
