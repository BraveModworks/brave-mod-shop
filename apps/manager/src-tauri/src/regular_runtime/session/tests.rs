use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

struct TestRoot(PathBuf);

impl TestRoot {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "bms-native-recovery-test-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn completed_marker(&self) {
        let name = "session-1-2";
        fs::create_dir(self.0.join(name)).unwrap();
        fs::write(self.0.join("pending"), name).unwrap();
        fs::write(
            self.0.join(name).join("runtime-complete"),
            "authenticated-stock-restoration-v1",
        )
        .unwrap();
    }
}

impl Drop for TestRoot {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("pending"));
        let _ = fs::remove_file(self.0.join("session-1-2").join("runtime-complete"));
        let _ = fs::remove_dir(self.0.join("session-1-2"));
        let _ = fs::remove_dir(&self.0);
    }
}

#[test]
fn recovery_blocks_mutations_even_with_no_session() {
    let root = TestRoot::new();
    fs::write(root.0.join("pending"), "unfinished").unwrap();
    let mut runtime = RegularRuntime::new(root.0.clone());
    assert_eq!(runtime.allow_mutation(), Err("native.recovery".into()));
    assert_eq!(runtime.status().phase, "recovery");
}

#[test]
fn observed_failure_cannot_be_cleared_by_completion_marker() {
    let root = TestRoot::new();
    root.completed_marker();
    let mut runtime = RegularRuntime::new(root.0.clone());
    runtime.fault = true;
    assert_eq!(runtime.status().phase, "recovery");
    assert!(runtime.pending().is_file());
    assert_eq!(runtime.allow_mutation(), Err("native.recovery".into()));
}

#[test]
fn restart_can_clear_a_completed_marker() {
    let root = TestRoot::new();
    root.completed_marker();
    let mut runtime = RegularRuntime::new(root.0.clone());
    assert!(runtime.allow_mutation().is_ok());
    assert!(!runtime.pending().exists());
}

#[test]
fn explicit_acknowledgement_accepts_missing_marker_but_not_directory() {
    let root = TestRoot::new();
    let marker = root.0.join("pending");
    assert!(remove_acknowledged_pending(&marker).is_ok());
    fs::write(&marker, "unfinished").unwrap();
    assert!(remove_acknowledged_pending(&marker).is_ok());
    fs::create_dir(&marker).unwrap();
    assert!(remove_acknowledged_pending(&marker).is_err());
    fs::remove_dir(marker).unwrap();
}

#[test]
fn polling_recovery_observes_late_authenticated_completion() {
    let root = TestRoot::new();
    let session = root.0.join("session-1-2");
    fs::create_dir(&session).unwrap();
    fs::write(root.0.join("pending"), "session-1-2").unwrap();
    let mut runtime = RegularRuntime::new(root.0.clone());
    assert_eq!(runtime.status().phase, "recovery");
    fs::write(
        session.join("runtime-complete"),
        "authenticated-stock-restoration-v1",
    )
    .unwrap();
    assert_eq!(runtime.status().phase, "off");
    assert!(!runtime.pending().exists());
}

#[test]
fn session_generation_is_monotonic_and_polling_is_not_a_new_session() {
    let root = TestRoot::new();
    let mut runtime = RegularRuntime::new(root.0.clone());
    let first = runtime.generation();
    runtime.status();
    assert_eq!(runtime.generation(), first);
    runtime.advance_generation().unwrap();
    assert_ne!(runtime.generation(), first);
}

#[test]
fn a_staged_runtime_supersedes_stale_consent_without_starting_brave() {
    let root = TestRoot::new();
    let mut runtime = RegularRuntime::new(root.0.clone());
    let bytes = b"MZ runtime fixture".to_vec();
    let digest = assets::sha256(&bytes);
    let make = |revision| {
        assets::Runtime::downloaded(
            assets::Pins {
                version: "158.1.100.62".into(),
                brave_sha256: digest.clone(),
                chrome_sha256: digest.clone(),
                controller_sha256: digest.clone(),
                launcher_sha256: digest.clone(),
                adapter_sha256: digest.clone(),
            },
            revision,
            [bytes.clone(), bytes.clone(), bytes.clone()],
        )
        .unwrap()
    };
    let approved_generation = runtime.generation();
    runtime.offer_update(make(2)).unwrap();
    assert_ne!(runtime.generation(), approved_generation);
    assert_eq!(runtime.status().phase, "off");
    assert!(runtime.status().runtime_update_ready);
    assert!(!runtime.pending().exists());
    let staged_generation = runtime.generation();
    runtime.offer_update(make(1)).unwrap();
    assert_eq!(runtime.generation(), staged_generation);
    runtime.reject_update(("158.1.100.62".into(), 2));
    assert!(!runtime.status().runtime_update_ready);
    runtime.offer_update(make(2)).unwrap();
    assert!(!runtime.status().runtime_update_ready);
    runtime.offer_update(make(3)).unwrap();
    assert!(runtime.status().runtime_update_ready);
}

#[test]
fn failed_controller_exit_is_attributed_to_the_mod_after_reopening_the_manager() {
    use std::{os::windows::process::CommandExt, process::Command};

    let root = TestRoot::new();
    let mut runtime = RegularRuntime::new(root.0.clone());
    runtime.set_crash_logging(true).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "regular_runtime::session::tests::controller_exit_fixture",
        ])
        .env("BMS_TEST_CONTROLLER_EXIT", "1")
        .creation_flags(0x0800_0000)
        .spawn()
        .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(23));

    runtime.session = Some(Session {
        package: Package {
            id: "org.example.tabs".into(),
            version: "1.0.0".into(),
        },
        child,
        control: None,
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
    });
    fs::write(runtime.pending(), "session-1-2").unwrap();
    assert_eq!(runtime.status().phase, "recovery");
    drop(runtime);

    let reopened = RegularRuntime::new(root.0.clone());
    let (events, recovery_pending, readable) = reopened.crash_diagnostics().unwrap();
    let last = serde_json::to_value(events.last().unwrap()).unwrap();
    assert!(recovery_pending && readable);
    assert_eq!(last["package"]["id"], "org.example.tabs");
    assert_eq!(last["detail"]["event"], "controllerExited");
    assert_eq!(last["detail"]["exitCode"], 23);
    assert_eq!(last["detail"]["restorationConfirmed"], false);
    reopened.set_crash_logging(false).unwrap();
}

#[test]
#[ignore = "child process fixture only"]
fn controller_exit_fixture() {
    if std::env::var("BMS_TEST_CONTROLLER_EXIT").as_deref() == Ok("1") {
        std::process::exit(23);
    }
}
