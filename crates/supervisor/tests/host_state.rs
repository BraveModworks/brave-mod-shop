use bms_supervisor::{
    Fallback, HostStore, LaunchMode, Phase, RegistryError, StateError, SIGNING_DOMAIN,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;
use std::{fs, path::PathBuf};
use tempfile::TempDir;

const NOW: u64 = 1_800_000_000;

fn key(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}
fn public() -> [u8; 32] {
    key(29).public_key().as_ref().try_into().unwrap()
}
fn signed(sequence: u64, expires: u64) -> (Vec<u8>, Vec<u8>) {
    let payload = serde_json::to_vec(&json!({
        "schema_version": 1, "sequence": sequence,
        "issued_at_unix": NOW - 10, "expires_at_unix": expires,
        "adapters": [],
    }))
    .unwrap();
    let mut msg = SIGNING_DOMAIN.to_vec();
    msg.extend_from_slice(&payload);
    let signature = key(29).sign(&msg).as_ref().to_vec();
    (payload, signature)
}
fn fixture() -> (TempDir, PathBuf, HostStore) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("host");
    let store = HostStore::initialize_new(&path, public()).unwrap();
    (temp, path, store)
}

#[test]
fn new_state_can_reopen_but_not_reinitialize() {
    let (_temp, path, store) = fixture();
    assert_eq!(store.checkpoint().unwrap(), None);
    assert!(!store.recovery_latched());
    drop(store);
    let restored = HostStore::open_existing(&path, public()).unwrap();
    assert_eq!(restored.clock_floor().unwrap(), 0);
    drop(restored);
    assert!(HostStore::initialize_new(&path, public()).is_err());
}

#[test]
fn refuses_wrong_key_without_changing_snapshot() {
    let (_temp, path, store) = fixture();
    drop(store);
    let before = fs::read(path.join("state.json")).unwrap();
    assert!(matches!(
        HostStore::open_existing(&path, [4; 32]),
        Err(StateError::KeyMismatch)
    ));
    assert_eq!(fs::read(path.join("state.json")).unwrap(), before);
}

#[test]
fn rejects_second_writer_until_first_is_dropped() {
    let (_temp, path, store) = fixture();
    assert!(matches!(
        HostStore::open_existing(&path, public()),
        Err(StateError::Locked)
    ));
    drop(store);
    assert!(HostStore::open_existing(&path, public()).is_ok());
}

#[test]
fn refuses_missing_state_and_never_reprovisions_existing_directory() {
    let (_temp, path, store) = fixture();
    drop(store);
    fs::remove_file(path.join("state.json")).unwrap();
    assert!(HostStore::open_existing(&path, public()).is_err());
    assert!(HostStore::initialize_new(&path, public()).is_err());
    assert!(!path.join("state.json").exists());
}

#[test]
fn rejects_malformed_and_oversized_state() {
    let (_temp, path, store) = fixture();
    drop(store);
    for data in [b"{broken".to_vec(), vec![b' '; 4097]] {
        fs::write(path.join("state.json"), data).unwrap();
        assert!(matches!(
            HostStore::open_existing(&path, public()),
            Err(StateError::InvalidState)
        ));
    }
}

#[test]
fn persists_checkpoint_and_rejects_replayed_or_equivocating_registry_after_reopen() {
    let (_temp, path, mut store) = fixture();
    let (p, s) = signed(4, NOW + 100);
    let cp = store.accept_registry(&p, &s, NOW).unwrap().checkpoint();
    drop(store);
    let mut store = HostStore::open_existing(&path, public()).unwrap();
    assert_eq!(store.checkpoint().unwrap(), Some(cp));
    assert_eq!(
        store.accept_registry(&p, &s, NOW + 1).unwrap().checkpoint(),
        cp
    );
    let (p, s) = signed(3, NOW + 100);
    assert!(matches!(
        store.accept_registry(&p, &s, NOW + 1),
        Err(StateError::Registry(RegistryError::Rollback))
    ));
    let (p, s) = signed(4, NOW + 101);
    assert!(matches!(
        store.accept_registry(&p, &s, NOW + 1),
        Err(StateError::Registry(RegistryError::Equivocation))
    ));
    assert_eq!(store.checkpoint().unwrap(), Some(cp));
}

#[test]
fn clock_floor_survives_restart() {
    let (_temp, path, mut store) = fixture();
    let (p, s) = signed(1, NOW + 100);
    store.accept_registry(&p, &s, NOW + 5).unwrap();
    drop(store);
    let mut store = HostStore::open_existing(&path, public()).unwrap();
    assert_eq!(store.clock_floor().unwrap(), NOW + 5);
    assert!(matches!(
        store.accept_registry(&p, &s, NOW + 4),
        Err(StateError::ClockRollback)
    ));
}

#[test]
fn invalid_signature_never_advances_persisted_floor() {
    let (_temp, path, mut store) = fixture();
    let (p, mut s) = signed(1, NOW + 100);
    s[0] ^= 1;
    assert!(matches!(
        store.accept_registry(&p, &s, NOW),
        Err(StateError::Registry(RegistryError::InvalidSignature))
    ));
    drop(store);
    let store = HostStore::open_existing(&path, public()).unwrap();
    assert_eq!(store.checkpoint().unwrap(), None);
    assert_eq!(store.clock_floor().unwrap(), 0);
}

#[test]
fn recovery_latch_survives_restart_and_registry_update() {
    let (_temp, path, mut store) = fixture();
    store.arm_recovery().unwrap();
    drop(store);
    let mut store = HostStore::open_existing(&path, public()).unwrap();
    let (p, s) = signed(1, NOW + 100);
    store.accept_registry(&p, &s, NOW).unwrap();
    assert!(store.recovery_latched());
    let mut supervisor = store.restore_supervisor().unwrap();
    assert_eq!(supervisor.phase(), Phase::RecoveryRequired);
    assert_eq!(
        supervisor.prepare(LaunchMode::IsolatedPreview, None, NOW),
        Ok(Phase::StockOnly(Fallback::SafeMode))
    );
    assert_eq!(
        supervisor.prepare(LaunchMode::Stock, None, NOW),
        Ok(Phase::StockOnly(Fallback::StockRequested))
    );
    assert!(store.recovery_latched());
    store.acknowledge_stopped_recovery().unwrap();
    drop(store);
    assert!(!HostStore::open_existing(&path, public())
        .unwrap()
        .recovery_latched());
}

#[test]
fn failed_persistence_poisoned_store_cannot_report_clean_state() {
    let (_temp, path, mut store) = fixture();
    fs::remove_file(path.join("state.json")).unwrap();
    assert!(store.arm_recovery().is_err());
    assert!(store.recovery_latched());
    assert!(matches!(store.checkpoint(), Err(StateError::Poisoned)));
    assert!(matches!(
        store.restore_supervisor(),
        Err(StateError::Poisoned)
    ));
    assert!(matches!(
        store.acknowledge_stopped_recovery(),
        Err(StateError::Poisoned)
    ));
}

#[test]
fn rejects_parent_traversal_before_creation() {
    let (temp, _path, _store) = fixture();
    let invalid = temp.path().join("host").join("..").join("escaped");
    assert!(matches!(
        HostStore::initialize_new(&invalid, public()),
        Err(StateError::UnsafePath)
    ));
    assert!(!temp.path().join("escaped").exists());
}

#[test]
fn missing_lock_is_not_silently_recreated() {
    let (_temp, path, store) = fixture();
    drop(store);
    fs::remove_file(path.join("state.lock")).unwrap();
    assert!(HostStore::open_existing(&path, public()).is_err());
    assert!(!path.join("state.lock").exists());
}

#[cfg(windows)]
#[test]
fn accepts_canonical_verbatim_disk_paths_and_retries_transient_locks() {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt, thread, time::Duration};

    let (temp, path, store) = fixture();
    drop(store);
    let canonical = fs::canonicalize(&path).unwrap();
    let mut store = HostStore::open_existing(&canonical, public()).unwrap();

    // Hold a read handle without FILE_SHARE_DELETE briefly, modeling Windows Defender.
    const FILE_SHARE_READ_WRITE: u32 = 1 | 2;
    let state_path = path.join("state.json");
    let reader = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ_WRITE)
        .open(&state_path)
        .unwrap();
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        drop(reader);
    });
    store.arm_recovery().unwrap();
    release.join().unwrap();
    assert!(store.recovery_latched());
    drop(store);
    drop(temp);
}
