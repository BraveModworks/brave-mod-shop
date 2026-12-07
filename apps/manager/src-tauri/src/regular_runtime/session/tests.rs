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
