//! Stage independently reviewed assets in a dedicated session directory.
//! Arm recovery only immediately before launching the approved controller.
use super::{
    assets,
    recovery::{checked_root, remove_acknowledged_pending},
    Package, Session,
};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};

const NO_WINDOW: u32 = 0x0800_0000;

pub(super) struct Prepared {
    directory: PathBuf,
    host: PathBuf,
    package: PathBuf,
    pins: assets::Pins,
    revision: u32,
    group_border: Option<bool>,
}

impl Prepared {
    pub(super) fn new(root: &Path, bytes: &[u8], runtime: &assets::Runtime) -> io::Result<Self> {
        checked_root(root)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let directory = root.join(format!("session-{}-{stamp}", std::process::id()));
        fs::create_dir(&directory)?;
        let host = directory.join("host");
        fs::create_dir(&host)?;
        runtime.stage(&directory, &host)?;
        let package = host.join("tab-policy.bmsdev");
        assets::write_new(&package, bytes)?;
        assets::write_new(&host.join(".bms-regular-preview"), b"")?;
        Ok(Self {
            directory,
            host,
            package,
            pins: runtime.pins.clone(),
            revision: runtime.revision,
            group_border: runtime.features.group_border,
        })
    }

    pub(super) fn spawn(
        self,
        root: &Path,
        package: Package,
        digest: &str,
        max_stack_members: u16,
    ) -> io::Result<Session> {
        let name = self
            .directory
            .file_name()
            .and_then(|part| part.to_str())
            .ok_or_else(|| io::Error::other("invalid session directory name"))?;
        let pending = root.join("pending");
        // Never overwrite an earlier fault, even if another instance starts.
        assets::write_new(&pending, name.as_bytes())?;
        let mut command = Command::new(self.directory.join("bms-regular-host.exe"));
        command
            .arg(&self.host)
            .arg(&self.pins.version)
            .arg(&self.package)
            .arg(digest)
            .arg(&self.pins.launcher_sha256)
            .arg(&self.pins.adapter_sha256)
            .arg(&self.pins.brave_sha256)
            .arg(&self.pins.chrome_sha256)
            .arg(&self.pins.controller_sha256)
            .arg(self.host.join("runtime-state"))
            .arg("--managed-session");
        if max_stack_members != 0 {
            command.arg(format!("--max-stack-members={max_stack_members}"));
        }
        let child = command
            .current_dir(&self.directory)
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let child = match child {
            Ok(child) => child,
            Err(error) => {
                // No child was created and no grant was possible. A failure
                // to remove this exact new marker remains fail-closed.
                let _ = remove_acknowledged_pending(&pending);
                return Err(error);
            }
        };
        approve(child, package, self.pins, self.revision, self.group_border)
    }
}

fn approve(
    mut child: Child,
    package: Package,
    pins: assets::Pins,
    revision: u32,
    group_border: Option<bool>,
) -> io::Result<Session> {
    let running = Arc::new(AtomicBool::new(false));
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("missing runtime status pipe"))?;
    let observer = Arc::clone(&running);
    std::thread::Builder::new()
        .name("regular-runtime-status".into())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::with_capacity(128);
            loop {
                line.clear();
                // Only bounded fixed status messages are consumed, never
                // browsing data, package text or arbitrary command output.
                match (&mut reader).take(1024).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_)
                        if line == b"BMS_REGULAR_RUNNING_V1\n"
                            || line == b"BMS_REGULAR_RUNNING_V1\r\n" =>
                    {
                        observer.store(true, Ordering::Release);
                    }
                    Ok(_) => {}
                }
            }
        })?;
    let mut control = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("missing runtime control pipe"))?;
    control.write_all(b"ENABLE\n")?;
    control.flush()?;
    Ok(Session {
        package,
        child,
        control: Some(control),
        running,
        scope_reported: false,
        pins,
        revision,
        group_border,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn without_controller(root: &Path) -> Prepared {
        let directory = root.join("session-1-2");
        fs::create_dir(&directory).unwrap();
        let host = directory.join("host");
        fs::create_dir(&host).unwrap();
        Prepared {
            directory,
            package: host.join("tab-policy.bmsdev"),
            host,
            revision: 0,
            group_border: None,
            pins: assets::Pins {
                version: "158.1.100.62".into(),
                brave_sha256: "00".repeat(32),
                chrome_sha256: "00".repeat(32),
                controller_sha256: "00".repeat(32),
                launcher_sha256: "00".repeat(32),
                adapter_sha256: "00".repeat(32),
            },
        }
    }

    #[test]
    fn missing_controller_does_not_leave_phantom_recovery() {
        let root = tempfile::tempdir().unwrap();
        let prepared = without_controller(root.path());
        assert!(prepared
            .spawn(
                root.path(),
                Package {
                    id: "github.repository.r123".into(),
                    version: "1.0.0".into()
                },
                "00",
                0
            )
            .is_err());
        assert!(!root.path().join("pending").exists());
    }

    #[test]
    fn existing_recovery_marker_prevents_controller_launch() {
        let root = tempfile::tempdir().unwrap();
        let prepared = without_controller(root.path());
        let marker = root.path().join("pending");
        fs::write(&marker, "session-3-4").unwrap();
        assert!(prepared
            .spawn(
                root.path(),
                Package {
                    id: "github.repository.r123".into(),
                    version: "1.0.0".into()
                },
                "00",
                0
            )
            .is_err());
        assert_eq!(fs::read_to_string(marker).unwrap(), "session-3-4");
    }
}
