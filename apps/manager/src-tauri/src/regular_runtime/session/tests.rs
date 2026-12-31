use super::super::compatibility::{Features, Trust};
use super::*;
use std::borrow::Cow;
use std::time::{SystemTime, UNIX_EPOCH};

fn pins(version: &str, digest: &str) -> assets::Pins {
    assets::Pins {
        version: version.into(),
        #[cfg(target_os = "linux")]
        build_id: "ab".repeat(20),
        #[cfg(windows)]
        brave_sha256: digest.into(),
        #[cfg(windows)]
        chrome_sha256: digest.into(),
        #[cfg(windows)]
        controller_sha256: digest.into(),
        #[cfg(windows)]
        launcher_sha256: digest.into(),
        adapter_sha256: digest.into(),
    }
}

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
    // After a crash, a closed browser alone does not end recovery.
    fs::write(session.join("browser-crashed"), "").unwrap();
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
    assert_eq!(runtime.status().generation, first);
    assert_eq!(runtime.generation(), first);
    runtime.advance_generation().unwrap();
    assert_ne!(runtime.status().generation, first);
}

#[test]
fn progress_names_do_not_include_an_unconfirmed_running_event() {
    let steps = [
        Step::Checking,
        Step::Restoring,
        Step::Closing,
        Step::Preparing,
        Step::Launching,
        Step::Confirming,
    ];
    assert_eq!(
        serde_json::to_value(steps).unwrap(),
        serde_json::json!([
            "checking",
            "restoring",
            "closing",
            "preparing",
            "launching",
            "confirming"
        ])
    );
}

#[test]
fn an_idle_stop_does_not_invent_a_restart_or_restoration() {
    let root = TestRoot::new();
    let mut runtime = RegularRuntime::new(root.0.clone());
    runtime
        .stop_and_restart(false, &|_| panic!("unexpected step"))
        .unwrap();
}

#[test]
fn a_staged_runtime_supersedes_stale_consent_without_starting_brave() {
    let root = TestRoot::new();
    let mut runtime = RegularRuntime::new(root.0.clone());
    let bytes = [assets::IMAGE, b" runtime fixture"].concat();
    let digest = assets::sha256(&bytes);
    let make = |revision| {
        assets::Runtime::downloaded(
            pins("158.1.100.62", &digest),
            revision,
            Features::legacy(Trust::Github),
            [(); assets::COUNT].map(|()| Cow::Owned(bytes.clone())),
        )
        .unwrap()
    };
    let approved_generation = runtime.generation();
    runtime.offer_update(make(2)).unwrap();
    assert_ne!(runtime.generation(), approved_generation);
    assert_eq!(runtime.status().phase, "off");
    assert!(!runtime.status().runtime_update_ready);
    assert!(runtime.next_runtime.is_some());
    assert!(!runtime.pending().exists());
    let staged_generation = runtime.generation();
    runtime.offer_update(make(1)).unwrap();
    assert_eq!(runtime.generation(), staged_generation);
    runtime.reject_update(("158.1.100.62".into(), 2));
    assert!(!runtime.status().runtime_update_ready);
    runtime.offer_update(make(2)).unwrap();
    assert!(!runtime.status().runtime_update_ready);
    runtime.offer_update(make(3)).unwrap();
    assert!(!runtime.status().runtime_update_ready);
    assert_eq!(runtime.next_runtime.as_ref().unwrap().revision, 3);
}

#[test]
fn changed_install_invalidates_consent_and_no_stale_result_can_mark_it_ready() {
    let root = tempfile::tempdir().unwrap();
    let mut runtime = RegularRuntime::new(root.path().join("store"));
    let build = "159.1.101.63";
    let bytes = [assets::IMAGE, b" test"].concat();
    let digest = assets::sha256(&bytes);
    let fixture = |version: &str| {
        Arc::new(
            assets::Runtime::downloaded(
                pins(version, &digest),
                1,
                Features::legacy(Trust::Github),
                [(); assets::COUNT].map(|()| Cow::Owned(bytes.clone())),
            )
            .unwrap(),
        )
    };
    // An unrelated embedded build enables the feature without touching a real installation.
    runtime.embedded_runtime = Some(fixture("158.1.100.62"));
    #[cfg(windows)]
    let (exe, observe) = {
        let exe = root.path().join("brave.exe");
        fs::write(&exe, b"MZ test").unwrap();
        fs::create_dir(root.path().join(build)).unwrap();
        fs::write(root.path().join(build).join("chrome.dll"), b"MZ test").unwrap();
        (exe, |previous: &Installation, version: &str| {
            install::observe_in(root.path(), previous, |_| Some(version.into()))
        })
    };
    #[cfg(target_os = "linux")]
    let (exe, observe) = {
        install::tests::package_in(root.path(), b"program");
        let exe = root.path().join("opt/brave.com/brave/brave");
        (exe, |previous: &Installation, version: &str| {
            install::observe_in(root.path(), previous, false, |_| {
                (version == build).then(|| install::tests::measured(version))
            })
        })
    };
    let observed = observe(&Installation::Checking, build);
    runtime.update_installation(observed.clone()).unwrap();
    let installed = runtime.installed_build().unwrap().clone();
    assert_eq!(runtime.status().compatibility, "unsupported");
    assert_eq!(runtime.status().runtime_lookup, "waiting");
    let generation = runtime.generation();
    runtime.update_installation(observed).unwrap();
    for state in ["checking", "failed", "checking", "complete"] {
        runtime.set_runtime_lookup(&installed, state);
        assert_eq!(runtime.status().runtime_lookup, state);
        assert!(!runtime.status().runtime_update_ready);
    }
    assert_eq!(runtime.generation(), generation);
    runtime.next_runtime = Some(fixture(build));
    assert!(runtime.match_runtime(|_| false).is_none());
    runtime.compatible = runtime.match_runtime(|_| true);
    assert_eq!(runtime.status().compatibility, "compatible");
    assert!(runtime.status().runtime_update_ready);
    runtime.last_active = Some((build.into(), 1));
    assert!(!runtime.status().runtime_update_ready);
    fs::write(exe, b"MZ changed").unwrap();
    let updating = observe(&runtime.installation, "160.1.102.1");
    runtime.update_installation(updating).unwrap();
    runtime.set_runtime_lookup(&installed, "complete");
    assert_ne!(runtime.generation(), generation);
    let status = runtime.status();
    assert_eq!(status.compatibility, "updating");
    assert_eq!(status.runtime_lookup, "waiting");
    assert!(!status.runtime_update_ready);
    assert!(status.capabilities.is_empty());
    assert_eq!(
        runtime.check_capabilities(&[]),
        Err("native.unsupportedBuild".into())
    );
    runtime.update_installation(Installation::Missing).unwrap();
    assert_eq!(runtime.status().compatibility, "missing");
    assert_eq!(runtime.stop_and_restart(false, &|_| {}), Ok(()));
}

#[cfg(windows)]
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

    runtime.session = Some(launch::tests::session(child, &root.0.join("session-1-2")));
    fs::write(runtime.pending(), "session-1-2").unwrap();
    let consent = runtime.generation();
    assert_eq!(runtime.status().phase, "recovery");
    assert_ne!(runtime.generation(), consent);
    assert_eq!(
        runtime.stop_and_restart(false, &|_| {}),
        Err("native.recovery".into())
    );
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

#[cfg(windows)]
#[test]
#[ignore = "child process fixture only"]
fn controller_exit_fixture() {
    if std::env::var("BMS_TEST_CONTROLLER_EXIT").as_deref() == Ok("1") {
        std::process::exit(23);
    }
}
