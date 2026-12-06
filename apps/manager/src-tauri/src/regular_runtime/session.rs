//! Owns the manager's private control pipe and durable recovery marker.
//! Never terminates a browser or its process job.
use super::{assets, RegularStatus};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};

const REPARSE: u32 = 0x400;
const NO_WINDOW: u32 = 0x0800_0000;

struct Session {
    id: String,
    child: Child,
    control: Option<ChildStdin>,
    running: Arc<AtomicBool>,
}

pub(crate) struct RegularRuntime {
    root: PathBuf,
    session: Option<Session>,
    fault: bool,
}

impl RegularRuntime {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            session: None,
            fault: false,
        }
    }

    fn pending(&self) -> PathBuf {
        self.root.join("pending")
    }

    fn recovery_required(&self) -> bool {
        self.fault
            || !matches!(self.pending().symlink_metadata(),
            Err(error) if error.kind() == io::ErrorKind::NotFound)
    }

    fn completed_previous(&self) -> bool {
        // A successful authenticated Stop remains observable even if the
        // manager closed before it could reap the controller.
        let Ok(name) = bounded_text(&self.pending(), 128) else {
            return false;
        };
        let Some(suffix) = name.strip_prefix("session-") else {
            return false;
        };
        let Some((pid, stamp)) = suffix.split_once('-') else {
            return false;
        };
        if pid.is_empty()
            || stamp.is_empty()
            || !pid.bytes().all(|b| b.is_ascii_digit())
            || !stamp.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
        let session = self.root.join(name);
        check_ancestors(&session).is_ok()
            && bounded_text(&session.join("runtime-complete"), 128)
                .is_ok_and(|text| text == "authenticated-stock-restoration-v1")
    }

    fn clear_completed(&mut self) {
        if self.session.is_none()
            && self.completed_previous()
            && fs::remove_file(self.pending()).is_ok()
        {
            self.fault = false;
        }
    }

    fn poll(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.child.try_wait() {
            Ok(None) => {}
            Ok(Some(exit)) => {
                self.session = None;
                // Only the pinned supervisor's successful authenticated Stop
                // may clear this marker. A crash or refused stop retains it.
                self.fault = !exit.success()
                    || !self.completed_previous()
                    || fs::remove_file(self.pending()).is_err();
            }
            Err(_) => {
                session.control.take();
                self.fault = true;
            }
        }
    }

    pub fn status(&mut self) -> RegularStatus {
        self.poll();
        self.clear_completed();
        let (phase, id) = match &self.session {
            Some(session) if session.control.is_none() => ("stopping", Some(session.id.clone())),
            Some(session) if session.running.load(Ordering::Acquire) => {
                ("running", Some(session.id.clone()))
            }
            Some(session) => ("starting", Some(session.id.clone())),
            None if self.recovery_required() => ("recovery", None),
            None => ("off", None),
        };
        RegularStatus {
            available: assets::available(),
            phase,
            id,
        }
    }

    pub fn busy(&mut self) -> bool {
        self.poll();
        self.session.is_some()
    }

    pub fn preflight(&mut self) -> Result<(), String> {
        if !assets::available() {
            return Err("native.runtimeUnavailable".into());
        }
        if self.busy() {
            return Err("native.busy".into());
        }
        self.clear_completed();
        if self.recovery_required() {
            return Err("native.recovery".into());
        }
        bms_supervisor::RuntimeTabPreview::require_regular_browser_closed()
            .map_err(|_| "native.closeBrave".to_string())
    }

    pub fn start(&mut self, id: String, digest: &str, bytes: &[u8]) -> Result<(), String> {
        self.preflight()?;
        if !assets::sha256(bytes).eq_ignore_ascii_case(digest) {
            return Err("native.selectionChanged".into());
        }
        self.session = Some(
            self.launch(id, digest, bytes)
                .map_err(|_| "native.startFailed".to_string())?,
        );
        Ok(())
    }

    fn launch(&self, id: String, digest: &str, bytes: &[u8]) -> io::Result<Session> {
        checked_root(&self.root)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let session = self
            .root
            .join(format!("session-{}-{stamp}", std::process::id()));
        fs::create_dir(&session)?;
        let host = session.join("host");
        fs::create_dir(&host)?;
        let pins = assets::stage(&session, &host)?;
        let package = host.join("tab-policy.bmsdev");
        assets::write_new(&package, bytes)?;
        assets::write_new(&host.join(".bms-regular-preview"), b"")?;
        // Arm before the child can grant native policy. Never overwrite an
        // earlier fault, even if a different manager instance is running.
        let name = session
            .file_name()
            .and_then(|part| part.to_str())
            .ok_or_else(|| io::Error::other("invalid session directory name"))?;
        assets::write_new(&self.pending(), name.as_bytes())?;
        let mut child = Command::new(session.join("bms-regular-host.exe"))
            .arg(&host)
            .arg(pins.version)
            .arg(&package)
            .arg(digest)
            .arg(pins.launcher_sha256)
            .arg(pins.adapter_sha256)
            .arg(pins.brave_sha256)
            .arg(pins.chrome_sha256)
            .arg(pins.controller_sha256)
            .arg(host.join("runtime-state"))
            .arg("--managed-session")
            .current_dir(&session)
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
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
                    // browser data, package text or arbitrary command output.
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
            id,
            child,
            control: Some(control),
            running,
        })
    }

    pub fn stop(&mut self) {
        self.poll();
        if let Some(session) = self.session.as_mut() {
            // Closing the private pipe requests authenticated restoration.
            session.control.take();
        }
    }

    pub fn recover(&mut self) -> Result<(), String> {
        if self.busy() {
            return Err("native.busy".into());
        }
        if !self.recovery_required() {
            return Ok(());
        }
        bms_supervisor::RuntimeTabPreview::require_regular_recovery_idle()
            .map_err(|_| "native.closeBrave".to_string())?;
        check_ancestors(&self.root).map_err(|_| "native.recovery")?;
        // Retain prior session files and recovery evidence. Explicit native
        // consent and a closed browser are required before clearing the lock.
        fs::remove_file(self.pending()).map_err(|_| "native.recovery")?;
        self.fault = false;
        Ok(())
    }
}

fn bounded_text(path: &Path, max: u64) -> io::Result<String> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.file_attributes() & REPARSE != 0 || meta.len() > max {
        return Err(io::Error::other("invalid runtime state marker"));
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(max + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > max {
        return Err(io::Error::other("runtime marker exceeds bound"));
    }
    Ok(text)
}

fn checked_root(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(io::Error::other("relative runtime directory"));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing runtime parent"))?;
    check_ancestors(parent)?;
    match fs::create_dir(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    check_ancestors(path)
}

fn check_ancestors(path: &Path) -> io::Result<()> {
    for part in path.ancestors().filter(|part| !part.as_os_str().is_empty()) {
        let meta = fs::symlink_metadata(part)?;
        if !meta.is_dir() || meta.file_attributes() & REPARSE != 0 {
            return Err(io::Error::other("redirected runtime directory"));
        }
    }
    Ok(())
}
