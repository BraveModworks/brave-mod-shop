//! Start Brave with the reviewed adapter and talk to it over a private socket.
//! There is no separate controller on Linux: the manager holds the other end,
//! and the adapter restores Brave by itself when that end goes away.
use super::{
    super::{
        browser::{self, Process},
        install,
        plan::{ApprovedSet, Member},
        recovery::{checked_root, remove_acknowledged_pending, COMPLETE, RESTORED},
    },
    assets, Package, Session,
};
use std::{
    fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const ADAPTER: &str = "brave-modworks-adapter.so";
/// Brave loads the adapter before anything else, so a session that is still
/// silent after this long never got one.
const START_LIMIT: Duration = Duration::from_secs(30);

const MAGIC: [u8; 4] = *b"BMW1";
const MAX_MESSAGE: usize = 256;
// To Brave.
const ACTIVATE: u32 = 1;
const RESTORE: u32 = 2;
// From Brave. Everything else is a diagnostic note and is not kept.
const PREPARED: u32 = 0x80;
const ACTIVATED: u32 = 0x81;
const RESTORED_STOCK: u32 = 0x82;
const READY: u32 = 0x83;
const PROCESS: u32 = 0x84;
const CLOSING: u32 = 0x85;

/// What the adapter has said so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Report {
    pub(super) process: Option<u32>,
    prepared: Option<bool>,
    activated: Option<bool>,
    restored: Option<bool>,
    /// Brave is ending normally.
    pub(super) closing: bool,
    /// Nobody holds the other end any more.
    ended: bool,
}

pub(super) type Shared = Arc<Mutex<Report>>;

pub(super) fn read(report: &Shared) -> MutexGuard<'_, Report> {
    report.lock().unwrap_or_else(|e| e.into_inner())
}

fn frame(kind: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(12 + payload.len());
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&kind.to_le_bytes());
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

fn message(socket: &mut impl Read) -> io::Result<(u32, Vec<u8>)> {
    let mut header = [0; 12];
    socket.read_exact(&mut header)?;
    let field = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().expect("four bytes"));
    let length = field(8) as usize;
    if header[..4] != MAGIC || length > MAX_MESSAGE {
        return Err(io::Error::other("unexpected adapter message"));
    }
    let mut payload = vec![0; length];
    socket.read_exact(&mut payload)?;
    Ok((field(4), payload))
}

/// The writing side. Whole frames only, whichever thread sends them.
type Writer = Arc<Mutex<UnixStream>>;

fn send(writer: &Writer, bytes: &[u8]) -> io::Result<()> {
    writer
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .write_all(bytes)
}

/// Dropping it asks Brave to return to its stock layout.
pub(super) struct Control(Writer);

impl Drop for Control {
    fn drop(&mut self) {
        let _ = send(&self.0, &frame(RESTORE, &[]));
    }
}

pub(super) struct Exit {
    restored: bool,
}

impl Exit {
    pub(super) fn success(&self) -> bool {
        self.restored
    }

    pub(super) fn code(&self) -> Option<i32> {
        None
    }
}

/// The manager's end of one browser session.
pub(super) struct Controller {
    socket: UnixStream,
    pub(super) report: Shared,
    directory: PathBuf,
    launched: Instant,
    browser: Option<Process>,
}

impl Controller {
    /// How the session ended, or `None` while it goes on.
    pub(super) fn try_wait(&mut self) -> io::Result<Option<Exit>> {
        let report = *read(&self.report);
        if self.browser.is_none() {
            self.browser = report.process.and_then(|pid| Process::open(pid).ok());
        }
        let restored = if report.restored == Some(false) {
            false
        } else if report.restored == Some(true)
            || report.prepared == Some(false)
            || report.activated == Some(false)
            || (report.process.is_none() && (report.ended || self.launched.elapsed() > START_LIMIT))
        {
            // Restored, refused before anything changed, or never loaded. A
            // late adapter finds the socket closed and changes nothing.
            fs::write(self.directory.join(COMPLETE), RESTORED)?;
            true
        } else if report.closing || report.ended || self.browser.as_ref().is_none_or(Process::gone)
        {
            if report.process.is_none() {
                return Ok(None);
            }
            false
        } else {
            return Ok(None);
        };
        Ok(Some(Exit { restored }))
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        // Ends the reader and tells the adapter that nobody is left.
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

fn follow(
    mut socket: UnixStream,
    writer: &Writer,
    activation: &[u8],
    report: &Shared,
    running: &AtomicBool,
) {
    while let Ok((kind, payload)) = message(&mut socket) {
        let Ok(value) = <[u8; 4]>::try_from(payload.as_slice()).map(u32::from_le_bytes) else {
            continue;
        };
        let yes = value == 1;
        match kind {
            PROCESS => read(report).process = Some(value),
            PREPARED => {
                read(report).prepared = Some(yes);
                if yes && send(writer, activation).is_err() {
                    break;
                }
            }
            ACTIVATED => read(report).activated = Some(yes),
            READY if yes && read(report).activated == Some(true) => {
                running.store(true, Ordering::Release);
            }
            RESTORED_STOCK => read(report).restored = Some(yes),
            CLOSING => read(report).closing = true,
            _ => {}
        }
    }
    read(report).ended = true;
}

/// Colors travel with the package. The adapter refuses the whole activation
/// if it cannot use them, so readiness covers both.
pub(super) struct Palette([u8; 12]);

impl Palette {
    fn new(theme: bms_sdk::ThemePolicy) -> Self {
        let colors = [
            theme.surface,
            theme.foreground,
            theme.accent,
            theme.accent_foreground,
        ];
        Self(
            colors
                .map(|color| color.channels())
                .as_flattened()
                .try_into()
                .expect("four RGB triples"),
        )
    }

    pub(super) fn acknowledged(&self) -> bool {
        true
    }
}

pub(super) struct Prepared {
    members: Vec<Member>,
    palette: Option<Palette>,
    directory: PathBuf,
    adapter: PathBuf,
    launcher: PathBuf,
    package: Vec<u8>,
    stamp: u64,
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
        let launcher =
            install::launcher().ok_or_else(|| io::Error::other("Brave is no longer installed"))?;
        checked_root(root)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let directory = root.join(format!("session-{}-{stamp}", std::process::id()));
        fs::create_dir(&directory)?;
        let adapter = directory.join(ADAPTER);
        runtime.stage(&adapter)?;
        Ok(Self {
            members: set.members.clone(),
            palette: set.theme.map(Palette::new),
            adapter,
            directory,
            launcher,
            package: bytes.to_vec(),
            stamp: stamp as u64,
            pins: runtime.pins.clone(),
            revision: runtime.revision,
            group_border: runtime.features.group_border,
        })
    }

    /// The package with everything the adapter needs to check it again.
    fn activation(&self, digest: &str, max_stack_members: u16) -> io::Result<Vec<u8>> {
        let digest =
            assets::decode_digest(digest).ok_or_else(|| io::Error::other("invalid digest"))?;
        let mut payload = digest.to_vec();
        payload.extend_from_slice(&1u64.to_le_bytes()); // the regular profile
        payload.extend_from_slice(&self.stamp.max(1).to_le_bytes());
        payload.extend_from_slice(&u32::from(max_stack_members).to_le_bytes());
        payload.extend_from_slice(&u32::from(self.palette.is_some()).to_le_bytes());
        payload.extend_from_slice(&self.palette.as_ref().map_or([0; 12], |p| p.0));
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(&self.package);
        Ok(frame(ACTIVATE, &payload))
    }

    pub(super) fn spawn(
        self,
        root: &Path,
        package: Package,
        digest: &str,
        max_stack_members: u16,
    ) -> io::Result<Session> {
        let activation = self.activation(digest, max_stack_members)?;
        let name = self
            .directory
            .file_name()
            .and_then(|part| part.to_str())
            .ok_or_else(|| io::Error::other("invalid session directory name"))?;
        let (ours, theirs) = UnixStream::pair()?;
        let pending = root.join("pending");
        // Never overwrite an earlier fault, even if another instance starts.
        assets::write_new(&pending, name.as_bytes())?;
        if let Err(error) = browser::start(&self.launcher, Some((theirs, &self.adapter))) {
            // Nothing was started, so nothing can have changed. A failure to
            // remove this exact new marker remains fail-closed.
            let _ = remove_acknowledged_pending(&pending);
            return Err(error);
        }
        self.approve(package, ours, activation)
    }

    fn approve(
        self,
        package: Package,
        ours: UnixStream,
        activation: Vec<u8>,
    ) -> io::Result<Session> {
        // Brave reads as soon as its first window appears.
        ours.set_write_timeout(Some(START_LIMIT))?;
        let writer = Arc::new(Mutex::new(ours.try_clone()?));
        let running = Arc::new(AtomicBool::new(false));
        let report = Shared::default();
        let (reader, replies) = (ours.try_clone()?, writer.clone());
        let (seen, signal) = (report.clone(), running.clone());
        thread::Builder::new()
            .name("regular-runtime-status".into())
            .spawn(move || follow(reader, &replies, &activation, &seen, &signal))?;
        Ok(Session {
            package,
            control: Some(Control(writer)),
            child: Controller {
                socket: ours,
                report,
                directory: self.directory.clone(),
                launched: Instant::now(),
                browser: None,
            },
            running,
            scope_reported: false,
            members: self.members,
            palette: self.palette,
            pins: self.pins,
            revision: self.revision,
            group_border: self.group_border,
            directory: self.directory,
            watch: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    struct Brave {
        root: tempfile::TempDir,
        socket: UnixStream,
        session: Session,
    }

    /// A session whose browser is played by the test.
    fn brave() -> Brave {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("session-1-2");
        fs::create_dir(&directory).unwrap();
        let prepared = Prepared {
            members: vec![Member {
                id: "tabs".into(),
                sha256: "ab".repeat(32),
            }],
            palette: Some(Palette([7; 12])),
            adapter: directory.join(ADAPTER),
            directory,
            launcher: "/nonexistent".into(),
            package: b"package".to_vec(),
            stamp: 9,
            pins: assets::Pins {
                version: "159.1.101.68".into(),
                build_id: "ab".repeat(20),
                adapter_sha256: "ab".repeat(32),
            },
            revision: 1,
            group_border: Some(true),
        };
        let activation = prepared.activation(&"cd".repeat(32), 4).unwrap();
        let (ours, theirs) = UnixStream::pair().unwrap();
        theirs
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let package = Package {
            id: "tabs".into(),
            version: "1.0.0".into(),
        };
        Brave {
            root,
            socket: theirs,
            session: prepared.approve(package, ours, activation).unwrap(),
        }
    }

    impl Brave {
        fn say(&mut self, kind: u32, value: u32) {
            self.socket
                .write_all(&frame(kind, &value.to_le_bytes()))
                .unwrap();
        }

        fn exit(&mut self) -> Exit {
            for _ in 0..1000 {
                if let Some(exit) = self.session.child.try_wait().unwrap() {
                    return exit;
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("the session did not end");
        }

        fn complete(&self) -> bool {
            fs::read_to_string(self.root.path().join("session-1-2").join(COMPLETE))
                .is_ok_and(|text| text == RESTORED)
        }

        fn activate(&mut self) {
            self.say(PROCESS, std::process::id());
            self.say(PREPARED, 1);
            message_of(&mut self.socket, ACTIVATE);
            self.say(ACTIVATED, 1);
            self.say(READY, 1);
            while !self.session.running.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn message_of(socket: &mut UnixStream, kind: u32) -> Vec<u8> {
        let (found, payload) = message(socket).unwrap();
        assert_eq!(found, kind);
        payload
    }

    #[test]
    fn mods_run_only_after_every_step_and_dropping_control_restores() {
        let mut brave = brave();
        brave.say(PROCESS, std::process::id());
        brave.say(READY, 1); // too early to mean anything
        brave.say(PREPARED, 1);
        let payload = message_of(&mut brave.socket, ACTIVATE);
        assert_eq!(payload[..32], [0xcd; 32]);
        assert_eq!(payload[32..40], 1u64.to_le_bytes());
        assert_eq!(payload[40..48], 9u64.to_le_bytes());
        assert_eq!(payload[48..52], 4u32.to_le_bytes());
        assert_eq!(payload[52..56], 1u32.to_le_bytes());
        assert_eq!(payload[56..68], [7; 12]);
        assert_eq!(payload[68..72], [0; 4]);
        assert_eq!(&payload[72..], b"package");
        assert!(!brave.session.running.load(Ordering::Acquire));
        brave.say(ACTIVATED, 1);
        brave.say(READY, 1);
        while !brave.session.running.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(brave.session.child.try_wait().unwrap().is_none());
        assert!(!brave.complete());

        drop(brave.session.control.take());
        message_of(&mut brave.socket, RESTORE);
        brave.say(RESTORED_STOCK, 1);
        assert!(brave.exit().success() && brave.complete());
    }

    #[test]
    fn a_refusal_counts_as_unchanged_and_a_failed_restore_does_not() {
        let mut refused = brave();
        refused.say(PROCESS, std::process::id());
        refused.say(PREPARED, 0);
        assert!(refused.exit().success() && refused.complete());
        assert!(!refused.session.running.load(Ordering::Acquire));

        let mut rejected = brave();
        rejected.say(PROCESS, std::process::id());
        rejected.say(PREPARED, 1);
        message_of(&mut rejected.socket, ACTIVATE);
        rejected.say(ACTIVATED, 0);
        assert!(rejected.exit().success() && rejected.complete());

        let mut failed = brave();
        failed.activate();
        failed.say(RESTORED_STOCK, 0);
        assert!(!failed.exit().success() && !failed.complete());
    }

    #[test]
    fn a_browser_that_ends_or_never_loads_the_adapter_is_noticed() {
        let mut closed = brave();
        closed.activate();
        closed.say(CLOSING, 0);
        assert!(!closed.exit().success() && !closed.complete());
        assert!(read(&closed.session.child.report).closing);

        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let mut crashed = brave();
        crashed.say(PROCESS, child.id());
        crashed.say(PREPARED, 1);
        message_of(&mut crashed.socket, ACTIVATE);
        assert!(crashed.session.child.try_wait().unwrap().is_none());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!crashed.exit().success() && !crashed.complete());

        // Brave started without ever loading the adapter.
        let mut silent = brave();
        silent.socket.shutdown(Shutdown::Both).unwrap();
        assert!(silent.exit().success() && silent.complete());
    }

    #[test]
    fn unexpected_bytes_end_the_conversation() {
        for bytes in [&b"HTTP/1.1 200 OK"[..], &frame(PROCESS, &[0; 300])] {
            assert!(message(&mut &bytes[..]).is_err());
        }
        let mut brave = brave();
        brave.say(PROCESS, 0);
        brave.say(PREPARED, 7);
        assert!(brave.exit().success());
        assert!(!brave.session.running.load(Ordering::Acquire));
    }
}
