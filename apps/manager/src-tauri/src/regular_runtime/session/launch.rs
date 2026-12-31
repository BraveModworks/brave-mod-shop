//! Stage independently reviewed assets in a dedicated session directory.
//! Arm recovery only immediately before launching the approved controller.
use super::{
    super::{
        plan::{ApprovedSet, Member},
        recovery::{checked_root, remove_acknowledged_pending},
    },
    assets, Package, Session,
};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};

const NO_WINDOW: u32 = 0x0800_0000;

pub(super) type Controller = Child;
pub(super) type Control = ChildStdin;

pub(super) struct Palette {
    _pin: fs::File,
    receipt: PathBuf,
    expected: [u8; 12],
}

impl Palette {
    fn stage(host: &Path, theme: bms_sdk::ThemePolicy) -> io::Result<Self> {
        let expected: [u8; 12] = [
            theme.surface,
            theme.foreground,
            theme.accent,
            theme.accent_foreground,
        ]
        .map(|color| color.channels())
        .as_flattened()
        .try_into()
        .expect("four RGB triples");
        let path = host.join("bmw-stack-palette-v1.rgb");
        // Deny replacement or editing while the adapter consumes the exact
        // consented colors. No theme package or executable enters the host.
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(1)
            .open(&path)?;
        file.write_all(&expected)?;
        file.sync_all()?;
        drop(file);
        let mut pin = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(0x0020_0000)
            .open(&path)?;
        let mut actual = [0; 12];
        pin.read_exact(&mut actual)?;
        let meta = pin.metadata()?;
        if actual != expected || meta.len() != 12 || meta.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("invalid stack palette"));
        }
        Ok(Self {
            _pin: pin,
            expected,
            receipt: host.join("bmw-stack-palette-v1.ready"),
        })
    }

    pub(super) fn acknowledged(&self) -> bool {
        let Ok(mut file) = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(0x0020_0000)
            .open(&self.receipt)
        else {
            return false;
        };
        let mut actual = [0; 12];
        file.metadata().is_ok_and(|meta| {
            meta.is_file() && meta.file_attributes() & 0x400 == 0 && meta.len() == 12
        }) && file.read_exact(&mut actual).is_ok()
            && actual == self.expected
    }
}

pub(super) struct Prepared {
    members: Vec<Member>,
    palette: Option<Palette>,
    directory: PathBuf,
    host: PathBuf,
    package: PathBuf,
    pins: assets::Pins,
    revision: u32,
    group_border: Option<bool>,
}

impl Prepared {
    pub(super) fn new(
        root: &Path,
        bytes: &[u8],
        runtime: &assets::Runtime,
        set: &ApprovedSet,
    ) -> io::Result<Self> {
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
            members: set.members.clone(),
            palette: set
                .theme
                .map(|theme| Palette::stage(&host, theme))
                .transpose()?,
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
        if let Some(palette) = &self.palette {
            command.arg(format!(
                "--stack-palette-sha256={}",
                assets::sha256(&palette.expected)
            ));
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
        approve(child, package, self)
    }
}

fn approve(mut child: Child, package: Package, prepared: Prepared) -> io::Result<Session> {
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
        members: prepared.members,
        palette: prepared.palette,
        pins: prepared.pins,
        revision: prepared.revision,
        group_border: prepared.group_border,
        directory: prepared.directory,
        watch: None,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A session whose native changes were already confirmed.
    pub(in super::super) fn session(mut child: Child, directory: &Path) -> Session {
        Session {
            package: Package {
                id: "org.example.tabs".into(),
                version: "1.0.0".into(),
            },
            members: Vec::new(),
            palette: None,
            control: child.stdin.take(),
            running: Arc::new(AtomicBool::new(true)),
            scope_reported: true,
            pins: assets::Pins {
                version: "158.1.100.62".into(),
                brave_sha256: String::new(),
                chrome_sha256: String::new(),
                controller_sha256: String::new(),
                launcher_sha256: String::new(),
                adapter_sha256: String::new(),
            },
            revision: 1,
            group_border: None,
            directory: directory.to_owned(),
            watch: None,
            child,
        }
    }

    #[test]
    fn only_a_matching_complete_palette_receipt_can_confirm_activation() {
        let root = tempfile::tempdir().unwrap();
        let theme = bms_sdk::load_directory(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../sdk/examples/chrome-theme"),
        )
        .unwrap()
        .theme()
        .unwrap();
        let palette = Palette::stage(root.path(), theme).unwrap();
        assert_eq!(
            palette.expected,
            [32, 36, 42, 255, 255, 255, 255, 209, 102, 32, 36, 42]
        );
        assert!(!palette.acknowledged());
        assert!(fs::write(root.path().join("bmw-stack-palette-v1.rgb"), [0; 12]).is_err());
        for invalid in [vec![0; 12], palette.expected[..11].to_vec(), vec![0; 13]] {
            fs::write(&palette.receipt, invalid).unwrap();
            assert!(!palette.acknowledged());
        }
        fs::write(&palette.receipt, palette.expected).unwrap();
        assert!(palette.acknowledged());
    }

    fn without_controller(root: &Path) -> Prepared {
        let directory = root.join("session-1-2");
        fs::create_dir(&directory).unwrap();
        let host = directory.join("host");
        fs::create_dir(&host).unwrap();
        Prepared {
            members: Vec::new(),
            palette: None,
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
    #[ignore = "child process fixture only"]
    fn layout_ready_fixture() {
        if std::env::var("BMS_TEST_LAYOUT_READY").as_deref() == Ok("1") {
            let mut input = io::stdin().lock();
            let mut consent = [0; 7];
            input.read_exact(&mut consent).unwrap();
            assert_eq!(&consent, b"ENABLE\n");
            let mut out = io::stdout().lock();
            out.write_all(b"\nBMS_REGULAR_RUNNING_V1\n").unwrap();
            out.flush().unwrap();
            assert_eq!(input.read(&mut [0]).unwrap(), 0);
        }
    }

    #[test]
    fn layout_ready_alone_cannot_activate_a_partial_set() {
        for matched in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let mut runtime = super::super::RegularRuntime::new(root.path().to_owned());
            let mut prepared = without_controller(root.path());
            let theme = bms_sdk::load_directory(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../sdk/examples/chrome-theme"),
            )
            .unwrap()
            .theme()
            .unwrap();
            let palette = Palette::stage(&prepared.host, theme).unwrap();
            if matched {
                fs::write(&palette.receipt, palette.expected).unwrap();
            }
            prepared.palette = Some(palette);
            prepared.members = ["layout", "theme"]
                .map(|id| Member {
                    id: id.into(),
                    sha256: "ab".repeat(32),
                })
                .to_vec();
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "--nocapture",
                    "regular_runtime::session::launch::tests::layout_ready_fixture",
                ])
                .env("BMS_TEST_LAYOUT_READY", "1")
                .creation_flags(NO_WINDOW)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let session = approve(
                child,
                Package {
                    id: "layout".into(),
                    version: "1.0.0".into(),
                },
                prepared,
            )
            .unwrap();
            let signal = Arc::clone(&session.running);
            runtime.session = Some(session);
            let start = std::time::Instant::now();
            while !signal.load(Ordering::Acquire) {
                assert!(
                    start.elapsed().as_secs() < 30,
                    "layout fixture did not report readiness"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let status = runtime.status();
            if matched {
                assert_eq!(status.phase, "running");
                assert_eq!(status.members.len(), 2);
                runtime.stop();
            } else {
                assert_ne!(status.phase, "running");
                assert!(status.members.is_empty());
                assert_eq!(status.failure, Some("native.activationRecovery"));
            }
            if let Some(session) = runtime.session.as_mut() {
                assert!(session.control.is_none());
                assert!(session.child.wait().unwrap().success());
            }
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
