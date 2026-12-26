//! Runs the real process chain: a controller starts a launcher, which starts
//! and waits for `brave.exe`. All three are copies of this test executable.
use super::super::{launch, *};
use super::*;
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{Mutex, MutexGuard},
    thread::sleep,
    time::Instant,
};

const FIXTURE: &str = "regular_runtime::session::ended::tests::process_fixture";
const ACCESS_VIOLATION: u32 = 0xC000_0005;
/// Fixtures share the `brave.exe` name that idle checks look for.
static PROCESSES: Mutex<()> = Mutex::new(());

fn fixture(exe: &Path, role: &str, directory: &Path) -> Command {
    let mut command = Command::new(exe);
    command
        .args(["--ignored", "--exact", FIXTURE])
        .env("BMS_TEST_ROLE", role)
        .env("BMS_TEST_SESSION", directory)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}

#[test]
#[ignore = "child process fixture only"]
fn process_fixture() {
    let Ok(role) = std::env::var("BMS_TEST_ROLE") else {
        return;
    };
    let directory = PathBuf::from(std::env::var_os("BMS_TEST_SESSION").unwrap());
    let started = Instant::now();
    match role.as_str() {
        "controller" => {
            let mut child = fixture(
                &directory.join("host").join(LAUNCHER),
                "launcher",
                &directory,
            )
            .spawn()
            .unwrap();
            // The real controller fails as soon as its launcher is gone.
            while child.try_wait().unwrap().is_none()
                && !directory.join("lose-controller").exists()
                && started.elapsed().as_secs() < 60
            {
                sleep(Duration::from_millis(10));
            }
            std::process::exit(1);
        }
        "launcher" => {
            let status = fixture(&directory.join(BROWSER), "browser", &directory)
                .spawn()
                .unwrap()
                .wait()
                .unwrap();
            std::process::exit(i32::from(!status.success()));
        }
        "browser" => {
            fs::write(directory.join("ready"), b"").unwrap();
            while started.elapsed().as_secs() < 60 {
                if let Some(code) = fs::read_to_string(directory.join("exit"))
                    .ok()
                    .and_then(|text| text.strip_suffix('.')?.parse::<u32>().ok())
                {
                    std::process::exit(code as i32);
                }
                sleep(Duration::from_millis(10));
            }
        }
        _ => unreachable!(),
    }
}

struct Chain {
    root: tempfile::TempDir,
    directory: PathBuf,
    runtime: RegularRuntime,
    _serial: MutexGuard<'static, ()>,
}

impl Chain {
    fn new() -> Self {
        Self::start(true)
    }

    fn start(confirmed: bool) -> Self {
        let serial = PROCESSES.lock().unwrap_or_else(|e| e.into_inner());
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("session-1-2");
        fs::create_dir_all(directory.join("host")).unwrap();
        let this = std::env::current_exe().unwrap();
        for copy in [
            directory.join(BROWSER),
            directory.join("host").join(LAUNCHER),
        ] {
            fs::copy(&this, copy).unwrap();
        }
        fs::write(root.path().join("pending"), "session-1-2").unwrap();
        let mut runtime = RegularRuntime::new(root.path().to_owned());
        let child = fixture(&this, "controller", &directory)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut session = launch::tests::session(child, &directory);
        session.running.store(confirmed, Ordering::Release);
        session.scope_reported = confirmed;
        runtime.session = Some(session);
        let mut chain = Self {
            root,
            directory,
            runtime,
            _serial: serial,
        };
        let ready = chain.directory.join("ready");
        chain.until("the browser to start", |_| ready.exists());
        let phase = if confirmed { "running" } else { "starting" };
        assert_eq!(chain.runtime.status().phase, phase);
        chain
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut RegularRuntime) -> bool) {
        let started = Instant::now();
        while !done(&mut self.runtime) {
            assert!(started.elapsed().as_secs() < 20, "timed out for {what}");
            sleep(Duration::from_millis(10));
        }
    }

    fn end_browser(&self, code: u32) {
        fs::write(self.directory.join("exit"), format!("{code}.")).unwrap();
    }

    fn pending(&self) -> bool {
        self.root.path().join("pending").exists()
    }

    fn controller_gone(&mut self) {
        self.until("the controller to exit", |runtime| {
            runtime.status();
            runtime.session.is_none()
        });
    }
}

impl Drop for Chain {
    fn drop(&mut self) {
        self.end_browser(0);
        // Release the copied executables before the directory is removed.
        if let Some((watch, _)) = &self.runtime.lost {
            let started = Instant::now();
            while watch.browser() == Browser::Open && started.elapsed().as_secs() < 10 {
                sleep(Duration::from_millis(10));
            }
        }
        if let Some(session) = self.runtime.session.as_mut() {
            let _ = session.child.wait();
        }
    }
}

#[test]
fn closing_brave_is_not_a_failure() {
    // Zero is a normal close. One is Task Manager or a forced sign-out.
    for code in [0, 1] {
        let mut chain = Chain::new();
        assert!(chain.runtime.status().browser_running);
        chain.end_browser(code);
        chain.controller_gone();
        let status = chain.runtime.status();
        assert_eq!((status.phase, status.failure), ("off", None));
        assert!(!chain.pending());
        assert!(chain.runtime.allow_mutation().is_ok());
    }
}

#[test]
fn closing_brave_before_mods_are_confirmed_explains_itself_without_recovery() {
    let mut chain = Chain::start(false);
    chain.end_browser(0);
    chain.controller_gone();
    let status = chain.runtime.status();
    assert_eq!(
        (status.phase, status.failure),
        ("off", Some("native.activationClosed"))
    );
    assert!(!chain.pending());
}

#[test]
fn a_crash_stays_visible_until_it_is_acknowledged() {
    let mut chain = Chain::new();
    chain.end_browser(ACCESS_VIOLATION);
    chain.controller_gone();
    let status = chain.runtime.status();
    assert_eq!(status.phase, "recovery");
    assert_eq!(status.failure, Some("native.browserCrashed"));
    // The crashed browser is gone, so nothing has to be closed or reopened.
    assert!(!status.recovery_restart);
    // Reopening the manager must not quietly drop it either.
    let mut reopened = RegularRuntime::new(chain.root.path().to_owned());
    assert_eq!(reopened.status().phase, "recovery");
    assert!(chain.pending());
    chain
        .runtime
        .recover_and_restart(false, &|_| panic!("unexpected step"))
        .unwrap();
    let status = chain.runtime.status();
    assert_eq!((status.phase, status.failure), ("off", None));
    assert!(!chain.pending());
}

#[test]
fn losing_the_controller_needs_recovery_only_while_brave_is_open() {
    let mut chain = Chain::new();
    fs::write(chain.directory.join("lose-controller"), b"").unwrap();
    chain.controller_gone();
    let status = chain.runtime.status();
    assert_eq!(status.phase, "recovery");
    assert!(status.browser_running && status.recovery_restart);
    // Consent that did not mention a restart cannot close an open Brave.
    assert_eq!(
        chain.runtime.recover_and_restart(false, &|_| {}),
        Err("native.closeBrave".into())
    );
    assert_eq!(
        chain.runtime.allow_mutation(),
        Err("native.recovery".into())
    );
    chain.end_browser(0);
    chain.until("the lost session to retire", |runtime| {
        runtime.status().phase == "off"
    });
    assert!(!chain.pending());
}

#[test]
fn a_start_that_fails_in_an_open_brave_needs_recovery() {
    let mut chain = Chain::start(false);
    fs::write(chain.directory.join("lose-controller"), b"").unwrap();
    chain.controller_gone();
    let status = chain.runtime.status();
    // The fixture browser has no windows, so its scaling is not the cause.
    assert_eq!(
        (status.phase, status.failure),
        ("recovery", Some("native.activationRecovery"))
    );
    assert!(chain.runtime.rejected_update.is_some());
}

#[test]
fn scaling_is_the_cause_only_when_no_window_has_the_supported_one() {
    assert!(unsupported_scaling(&[120]));
    assert!(unsupported_scaling(&[144, 192]));
    assert!(!unsupported_scaling(&[144, 96]));
    // An unreadable or missing window proves nothing.
    assert!(!unsupported_scaling(&[]));
    assert!(!unsupported_scaling(&[0]));
}

#[test]
fn a_session_ended_by_a_shutdown_is_over_at_the_next_start() {
    let mut chain = Chain::new();
    let mut reopened = RegularRuntime::new(chain.root.path().to_owned());
    // Brave still holds the changes, whatever happened to the old manager.
    assert_eq!(reopened.status().phase, "recovery");
    chain.end_browser(1);
    let session = chain.runtime.session.as_mut().unwrap();
    session.child.wait().unwrap();
    chain.until("the recorded browser to exit", |_| {
        reopened.status().phase == "off"
    });
    assert!(!chain.pending());
    chain.runtime.session = None;
}

#[test]
fn a_session_record_never_matches_a_reused_process_id() {
    let current = Process::open(std::process::id()).unwrap().identity;
    assert!(!gone(current));
    assert!(gone(Identity {
        created: current.created + 1,
        ..current
    }));
    // Never a valid Windows process ID.
    assert!(gone(Identity { pid: 3, ..current }));
}

#[test]
fn damaged_or_unconfirmed_sessions_still_need_recovery() {
    let _serial = PROCESSES.lock().unwrap_or_else(|e| e.into_inner());
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("session-1-2");
    let host = directory.join("host");
    fs::create_dir_all(&host).unwrap();
    fs::write(root.path().join("pending"), "session-1-2").unwrap();
    assert!(!previous_over(root.path()));
    fs::write(host.join(TRACE), "standalone: native callbacks installed\n").unwrap();
    assert!(!previous_over(root.path()));
    // Sessions from older managers have no record. The adapter's confirmation
    // counts once nothing that could hold the changes is running.
    fs::write(host.join(TRACE), format!("{SCOPE_READY}\r\nother\r\n")).unwrap();
    assert_eq!(
        previous_over(root.path()),
        RuntimeTabPreview::require_regular_recovery_idle().is_ok()
    );
    let gone = "3 1 3 1";
    for (record, over) in [
        (format!("{HEADER} {gone}"), true),
        (format!("{HEADER} {gone} 1"), false),
        (format!("{HEADER} 3 1"), false),
        (format!("{HEADER} x 1 3 1"), false),
        (gone.to_owned(), false),
        (String::new(), false),
    ] {
        fs::write(directory.join(RECORD), &record).unwrap();
        assert_eq!(previous_over(root.path()), over, "{record:?}");
    }
    fs::write(directory.join(RECORD), format!("{HEADER} {gone}")).unwrap();
    record_crash(&directory);
    assert!(!previous_over(root.path()));
    fs::write(root.path().join("pending"), "..").unwrap();
    assert!(!previous_over(root.path()));
}

#[test]
fn only_exception_codes_count_as_a_crash() {
    for code in [0, 1, 2, 21, 0x4001_0004] {
        assert!(!is_crash(code), "{code:#x}");
    }
    for code in [ACCESS_VIOLATION, 0xC000_0409, 0x8000_0003, 0xE000_0008] {
        assert!(is_crash(code), "{code:#x}");
    }
}
