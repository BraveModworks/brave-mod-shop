use bms_broker::{
    Broker, Capability, ErrorCode, NativeObservation, NativeReconcileOutcome, NativeRowModel,
    NativeRowPlan, NativeRowTarget, NativeTargetError, WindowKey,
};
use bms_compatibility::{CodeView, ImageIdentity};
use bms_sdk::rows::{RowMember, RowModel, ACTIVE};
use bms_supervisor::{
    Coordinator, CoordinatorError, Fallback, HostStore, LaunchMode, Phase, PreviewInput,
    RegistryError, StateError, SIGNING_DOMAIN,
};
use ring::{
    digest,
    signature::{Ed25519KeyPair, KeyPair},
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

const NOW: u64 = 1_800_000_000;
const ADAPTER: &[u8] = b"synthetic non-executable adapter";

fn signing_key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[91; 32]).unwrap()
}
fn public() -> [u8; 32] {
    signing_key().public_key().as_ref().try_into().unwrap()
}
fn image() -> ImageIdentity {
    ImageIdentity {
        codeview: CodeView {
            machine: 0x8664,
            pdb: "chrome.dll.pdb".into(),
            guid: "AB".repeat(16),
            age: 1,
        },
        size: 42_000,
        sha256: "CD".repeat(32),
    }
}
fn input(image: &ImageIdentity) -> PreviewInput<'_> {
    PreviewInput {
        image,
        adapter_bytes: ADAPTER,
    }
}
fn signed(sequence: u64, include_adapter: bool) -> (Vec<u8>, Vec<u8>) {
    let image = image();
    let adapter_hash: String = digest::digest(&digest::SHA256, ADAPTER)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    let adapters = if include_adapter {
        json!([{
            "id":"test-adapter", "abi":1,
            "browser": {"machine":image.codeview.machine,"pdb":image.codeview.pdb,
                "guid":image.codeview.guid,"age":image.codeview.age,
                "size":image.size,"sha256":image.sha256},
            "adapter_size":ADAPTER.len(), "adapter_sha256":adapter_hash
        }])
    } else {
        json!([])
    };
    let p = serde_json::to_vec(&json!({
        "schema_version":1, "sequence":sequence,
        "issued_at_unix":NOW-10,"expires_at_unix":NOW+100,"adapters":adapters
    }))
    .unwrap();
    let mut m = SIGNING_DOMAIN.to_vec();
    m.extend_from_slice(&p);
    let s = signing_key().sign(&m).as_ref().to_vec();
    (p, s)
}
fn fixture() -> (TempDir, PathBuf, Coordinator) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("host");
    let store = HostStore::initialize_new(&path, public()).unwrap();
    (temp, path, Coordinator::restore(store).unwrap())
}
fn reopen(path: &Path) -> Coordinator {
    Coordinator::restore(HostStore::open_existing(path, public()).unwrap()).unwrap()
}
fn accept(c: &mut Coordinator, sequence: u64, adapter: bool) {
    let (p, s) = signed(sequence, adapter);
    c.accept_registry(&p, &s, NOW).unwrap();
}
fn start(c: &mut Coordinator) {
    accept(c, 1, true);
    assert_eq!(
        c.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW)
            .unwrap(),
        Phase::Prepared
    );
    assert!(!c.recovery_latched());
    assert_eq!(
        c.begin_simulated_start(input(&image()), NOW).unwrap(),
        Phase::Starting
    );
    assert!(c.recovery_latched());
    assert_eq!(c.confirm_simulated_start(NOW).unwrap(), Phase::Running);
}

#[test]
fn normal_stop_clears_durable_latch_only_after_acknowledgment() {
    let (_temp, path, mut c) = fixture();
    start(&mut c);
    assert!(c.acknowledge_simulated_recovery().is_err());
    assert_eq!(
        c.request_stop().unwrap(),
        Phase::StopRequired(Fallback::UserStop)
    );
    assert!(c.recovery_latched());
    assert_eq!(c.confirm_simulated_stop().unwrap(), Phase::Idle);
    assert!(!c.recovery_latched());
    drop(c);
    assert_eq!(reopen(&path).phase(), Phase::Idle);
}

#[test]
fn runtime_fault_keeps_recovery_latched_until_explicit_acknowledgment() {
    let (_temp, path, mut c) = fixture();
    start(&mut c);
    assert_eq!(
        c.runtime_fault().unwrap(),
        Phase::StopRequired(Fallback::RuntimeFault)
    );
    assert!(c.acknowledge_simulated_recovery().is_err());
    assert_eq!(c.confirm_simulated_stop().unwrap(), Phase::RecoveryRequired);
    drop(c);
    let mut c = reopen(&path);
    assert!(c.recovery_latched());
    accept(&mut c, 2, true);
    assert_eq!(
        c.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW)
            .unwrap(),
        Phase::StockOnly(Fallback::SafeMode)
    );
    assert_eq!(
        c.prepare(LaunchMode::Stock, None, 0).unwrap(),
        Phase::StockOnly(Fallback::StockRequested)
    );
    assert!(c.recovery_latched());
    c.acknowledge_simulated_recovery().unwrap();
    drop(c);
    assert_eq!(reopen(&path).phase(), Phase::Idle);
}

struct RowTarget {
    restore_error: bool,
    observations: usize,
}

impl NativeRowTarget for RowTarget {
    fn observe(&mut self, window: WindowKey) -> Result<NativeObservation, NativeTargetError> {
        self.observations += 1;
        Ok(NativeObservation {
            generation: 1,
            model: NativeRowModel {
                window,
                model: RowModel {
                    width_px: 640,
                    height_px: 32,
                    gap_px: 2,
                    row_gap_px: 4,
                    items: vec![RowMember(140, 64, ACTIVE, 0)],
                },
                item_keys: vec![7],
            },
        })
    }

    fn commit_rows(
        &mut self,
        _: &NativeObservation,
        _: &NativeRowPlan,
    ) -> Result<(), NativeTargetError> {
        panic!("no claim authorizes a commit");
    }

    fn restore_stock(&mut self, _: WindowKey) -> Result<(), NativeTargetError> {
        if self.restore_error {
            Err(NativeTargetError::Fault)
        } else {
            Ok(())
        }
    }
}

#[test]
fn unverified_row_restoration_revokes_preview_and_latches_stock_fallback() {
    let (_temp, path, mut c) = fixture();
    let mut broker = Broker::new(0);
    let window = broker.add_window(false).unwrap();
    let other_window = broker.add_window(false).unwrap();
    let package = bms_sdk::validate(
        br#"{"schemaVersion":1,"id":"org.example.rows","name":"Rows","version":"0.1.0","sdk":">=0.1.0 <0.2.0","entry":{"kind":"declarative","path":"layout.json"},"capabilities":["ui.layout.tabs"],"slots":[{"id":"tab-strip","mode":"exclusive"}],"license":"MIT"}"#,
        br#"{"tabHeightPx":32,"tabGapPx":2}"#,
        None,
    )
    .unwrap();
    let (session, handle) = broker
        .open_session(package, other_window, &[Capability::LayoutTabs], 0)
        .unwrap();
    let mut target = RowTarget {
        restore_error: false,
        observations: 0,
    };

    assert!(matches!(
        c.reconcile_simulated_native_rows(&mut broker, window, &mut target),
        Err(CoordinatorError::Transition(_))
    ));
    assert_eq!(target.observations, 0);
    start(&mut c);
    assert_eq!(
        c.reconcile_simulated_native_rows(&mut broker, window, &mut target)
            .unwrap(),
        NativeReconcileOutcome::ModelRefreshed
    );
    assert_eq!(
        c.reconcile_simulated_native_rows(&mut broker, window, &mut target)
            .unwrap(),
        NativeReconcileOutcome::Stock
    );
    assert_eq!(c.phase(), Phase::Running);

    target.restore_error = true;
    assert_eq!(
        c.reconcile_simulated_native_rows(&mut broker, window, &mut target)
            .unwrap(),
        NativeReconcileOutcome::RecoveryRequired
    );
    assert_eq!(c.phase(), Phase::StopRequired(Fallback::RuntimeFault));
    assert!(c.recovery_latched());
    for key in [window, other_window] {
        assert_eq!(broker.snapshot(key), Err(ErrorCode::InvalidHandle));
    }
    let request = json!({
        "version": 1,
        "requestId": 1,
        "action": {"op": "readLayout", "handle": handle.wire()}
    });
    assert_eq!(
        broker.dispatch(session, request.to_string().as_bytes(), 0),
        Err(ErrorCode::ModDisabled)
    );
    assert!(c
        .reconcile_simulated_native_rows(&mut broker, window, &mut target)
        .is_err());
    assert_eq!(target.observations, 3);
    assert!(c.prepare(LaunchMode::Stock, None, 0).is_err());
    assert!(c.acknowledge_simulated_recovery().is_err());
    assert_eq!(c.confirm_simulated_stop().unwrap(), Phase::RecoveryRequired);

    drop(c);
    let mut c = reopen(&path);
    assert_eq!(c.phase(), Phase::RecoveryRequired);
    accept(&mut c, 2, true);
    assert_eq!(
        c.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW)
            .unwrap(),
        Phase::StockOnly(Fallback::SafeMode)
    );
    assert_eq!(
        c.prepare(LaunchMode::Stock, None, 0).unwrap(),
        Phase::StockOnly(Fallback::StockRequested)
    );
    assert!(c.recovery_latched());
}

#[test]
fn revocation_is_persisted_and_invalidates_active_plan() {
    let (_temp, path, mut c) = fixture();
    start(&mut c);
    accept(&mut c, 2, false);
    assert_eq!(c.phase(), Phase::StopRequired(Fallback::RegistryChanged));
    assert_eq!(c.planned_adapter(), None);
    assert_eq!(c.confirm_simulated_stop().unwrap(), Phase::RecoveryRequired);
    drop(c);
    let mut c = reopen(&path);
    let (p, s) = signed(1, true);
    assert!(matches!(
        c.accept_registry(&p, &s, NOW),
        Err(CoordinatorError::State(StateError::Registry(
            RegistryError::Rollback
        )))
    ));
    assert!(c.recovery_latched());
}

#[test]
fn bad_signature_invalidates_prepared_and_active_sessions() {
    let (_temp, _path, mut c) = fixture();
    accept(&mut c, 1, true);
    c.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW)
        .unwrap();
    let (p, mut s) = signed(2, true);
    s[0] ^= 1;
    assert!(c.accept_registry(&p, &s, NOW).is_err());
    assert_eq!(
        c.phase(),
        Phase::StockOnly(Fallback::RegistryRejected(RegistryError::InvalidSignature))
    );
    start(&mut c);
    assert!(c.accept_registry(&p, &s, NOW).is_err());
    assert_eq!(
        c.phase(),
        Phase::StopRequired(Fallback::RegistryRejected(RegistryError::InvalidSignature))
    );
    assert!(c.recovery_latched());
}

#[test]
fn failed_registry_commit_cannot_install_registry() {
    let (_temp, path, mut c) = fixture();
    fs::remove_file(path.join("state.json")).unwrap();
    let (p, s) = signed(1, true);
    assert!(c.accept_registry(&p, &s, NOW).is_err());
    assert!(c
        .prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW)
        .is_err());
    assert_eq!(c.planned_adapter(), None);
    assert_eq!(
        c.prepare(LaunchMode::Stock, None, 0).unwrap(),
        Phase::StockOnly(Fallback::StockRequested)
    );
}

#[test]
fn failed_latch_write_never_returns_starting() {
    let (_temp, path, mut c) = fixture();
    accept(&mut c, 1, true);
    c.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW)
        .unwrap();
    fs::remove_file(path.join("state.json")).unwrap();
    assert!(c.begin_simulated_start(input(&image()), NOW).is_err());
    assert_eq!(c.phase(), Phase::StopRequired(Fallback::HostStateRejected));
    assert!(c.recovery_latched());
    assert!(c.confirm_simulated_start(NOW).is_err());
}

#[test]
fn failed_clear_never_reports_idle_or_allows_retry() {
    let (_temp, path, mut c) = fixture();
    start(&mut c);
    c.request_stop().unwrap();
    fs::remove_file(path.join("state.json")).unwrap();
    assert!(c.confirm_simulated_stop().is_err());
    assert_eq!(c.phase(), Phase::RecoveryRequired);
    assert!(c.recovery_latched());
    assert!(c.acknowledge_simulated_recovery().is_err());
}

#[test]
fn clock_observations_persist_and_rollback_forces_active_stop() {
    let (_temp, path, mut c) = fixture();
    start(&mut c);
    assert_eq!(c.check_deadline(NOW + 5).unwrap(), Phase::Running);
    assert!(matches!(
        c.check_deadline(NOW + 4),
        Err(CoordinatorError::State(StateError::ClockRollback))
    ));
    assert_eq!(c.phase(), Phase::StopRequired(Fallback::HostStateRejected));
    drop(c);
    let mut c = reopen(&path);
    assert!(c.recovery_latched());
    assert!(matches!(
        c.check_deadline(NOW + 4),
        Err(CoordinatorError::State(StateError::ClockRollback))
    ));
}

#[test]
fn expiry_and_changed_bytes_cannot_start() {
    let (_temp, _path, mut c) = fixture();
    accept(&mut c, 1, true);
    c.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW)
        .unwrap();
    let mut changed = image();
    changed.sha256 = "AA".repeat(32);
    assert_eq!(
        c.begin_simulated_start(input(&changed), NOW).unwrap(),
        Phase::StockOnly(Fallback::RegistryRejected(RegistryError::UnsupportedBuild))
    );
    assert!(!c.recovery_latched());
    c.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW)
        .unwrap();
    assert_eq!(
        c.begin_simulated_start(input(&image()), NOW + 100).unwrap(),
        Phase::StockOnly(Fallback::RegistryRejected(RegistryError::Expired))
    );
    assert!(!c.recovery_latched());
}

#[test]
#[ignore = "invoked only by the abrupt-host-exit regression"]
fn abrupt_exit_fixture() {
    let path = PathBuf::from(std::env::var_os("BMS_TEST_HOST_DIR").expect("fixture path"));
    let store = HostStore::initialize_new(&path, public()).unwrap();
    let mut c = Coordinator::restore(store).unwrap();
    start(&mut c);
    // Deliberately skip Rust destructors, as in abnormal host termination.
    std::process::exit(73);
}

#[test]
fn abrupt_host_exit_retains_latch_and_checkpoint() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("host");
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "abrupt_exit_fixture"])
        .env("BMS_TEST_HOST_DIR", &path)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    let mut c = reopen(&path);
    assert_eq!(c.phase(), Phase::RecoveryRequired);
    assert!(c.recovery_latched());
    let (p, s) = signed(1, true);
    c.accept_registry(&p, &s, NOW).unwrap();
    assert_eq!(
        c.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW)
            .unwrap(),
        Phase::StockOnly(Fallback::SafeMode)
    );
}
