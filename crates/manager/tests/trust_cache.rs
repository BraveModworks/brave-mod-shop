use bms_manager::trust_cache::TrustCache;
use std::{
    fs,
    path::{Path, PathBuf},
};

const PIN: &[u8] = b"synthetic out-of-band root";
const OTHER_PIN: &[u8] = b"different synthetic root";
const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn fixture() -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(&root).unwrap();
    tempfile::Builder::new()
        .prefix("trust-cache-")
        .tempdir_in(root)
        .unwrap()
}

fn write_roles(dir: &Path, version: u64) {
    // Storage-only synthetic role envelopes, intentionally not real signatures.
    // Actual authentication belongs to the independent TUF verifier.
    for role in ["root", "timestamp", "snapshot", "targets"] {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "signed": {"_type": role, "version": version},
            "signatures": [{"keyid": "fixture", "sig": "not-a-signature"}]
        }))
        .unwrap();
        fs::write(dir.join(format!("{role}.json")), bytes).unwrap();
    }
    fs::write(
        dir.join("latest_known_time.json"),
        b"\"2026-11-26T00:00:00Z\"",
    )
    .unwrap();
}

fn committed(root: &Path) -> TrustCache {
    let mut cache = TrustCache::initialize(root, PIN).unwrap();
    let refresh = cache.begin_refresh().unwrap();
    write_roles(&refresh.metadata_dir(), 1);
    assert_eq!(refresh.commit(&[A.into()]).unwrap().revision, 2);
    cache
}

#[test]
fn explicit_initialization_and_successful_refresh_survive_reopen() {
    let root = fixture();
    let mut cache = TrustCache::initialize(root.path(), PIN).unwrap();
    assert_eq!(cache.summary().unwrap().revision, 1);
    let initial = cache.binding().unwrap();
    assert_eq!(initial.checkpoint_revision(), 1);
    assert_eq!(initial.cache_instance_id().len(), 64);
    assert!(TrustCache::open(root.path(), PIN).is_err());
    let refresh = cache.begin_refresh().unwrap();
    assert!(root.path().join("refresh.pending").is_file());
    let dir = refresh.metadata_dir();
    write_roles(&dir, 1);
    let summary = refresh.commit(&[B.into(), A.into(), A.into()]).unwrap();
    assert_eq!(summary.revision, 2);
    assert_eq!(summary.binding().checkpoint_revision(), 2);
    assert_eq!(
        summary.binding().cache_instance_id(),
        initial.cache_instance_id()
    );
    assert_eq!(summary.revoked_sha256, [A, B]);
    assert!(!root.path().join("refresh.pending").exists());
    drop(cache);
    assert!(TrustCache::open(root.path(), OTHER_PIN).is_err());
    let mut cache = TrustCache::open(root.path(), PIN).unwrap();
    assert_eq!(cache.summary().unwrap(), summary);
    assert_eq!(&cache.binding().unwrap(), summary.binding());
    let refresh = cache.begin_refresh().unwrap();
    write_roles(&refresh.metadata_dir(), 2);
    let next = refresh.commit(&[]).unwrap();
    assert_eq!(next.revision, 3);
    assert_eq!(next.binding().checkpoint_revision(), 3);
    assert_eq!(
        next.binding().cache_instance_id(),
        initial.cache_instance_id()
    );
    assert_eq!(next.revoked_sha256, [A, B]);
    drop(cache);
    assert_eq!(
        TrustCache::open(root.path(), PIN)
            .unwrap()
            .summary()
            .unwrap(),
        next
    );
}

#[test]
fn cache_identity_is_independent_and_checkpoint_bound() {
    let first = fixture();
    let second = fixture();
    let a = TrustCache::initialize(first.path(), PIN)
        .unwrap()
        .binding()
        .unwrap();
    let b = TrustCache::initialize(second.path(), PIN)
        .unwrap()
        .binding()
        .unwrap();
    assert_ne!(a.cache_instance_id(), b.cache_instance_id());
    // Both checkpoints are otherwise valid at revision 1 under the same pin.
    // Swapping just the checkpoint must not silently change the cache identity.
    fs::copy(
        second.path().join("checkpoint.json"),
        first.path().join("checkpoint.json"),
    )
    .unwrap();
    assert!(TrustCache::open(first.path(), PIN).is_err());
    assert!(TrustCache::initialize(first.path(), PIN).is_err());
    assert_eq!(
        fs::read(first.path().join("cache-instance")).unwrap(),
        a.cache_instance_id().as_bytes()
    );
}

#[test]
fn missing_changed_or_legacy_identity_fails_closed() {
    for failure in ["missing", "changed", "legacy"] {
        let root = fixture();
        let cache = committed(root.path());
        let marker = root.path().join("cache-instance");
        let checkpoint = root.path().join("checkpoint.json");
        match failure {
            "missing" => fs::remove_file(&marker).unwrap(),
            "changed" => fs::write(&marker, B).unwrap(),
            "legacy" => {
                let mut snapshot: serde_json::Value =
                    serde_json::from_slice(&fs::read(&checkpoint).unwrap()).unwrap();
                snapshot["state"]["schema_version"] = serde_json::json!(1);
                snapshot["state"]
                    .as_object_mut()
                    .unwrap()
                    .remove("cache_instance_id");
                fs::write(&checkpoint, serde_json::to_vec(&snapshot).unwrap()).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(cache.binding().is_err(), "{failure}");
        assert!(cache.summary().is_err(), "{failure}");
        drop(cache);
        assert!(TrustCache::open(root.path(), PIN).is_err(), "{failure}");
        assert!(
            TrustCache::recover_unchanged(root.path(), PIN).is_err(),
            "{failure}"
        );
        assert!(
            TrustCache::initialize(root.path(), PIN).is_err(),
            "{failure}"
        );
        if failure == "missing" {
            assert!(!marker.exists());
        }
    }
}

#[test]
fn identity_change_during_refresh_keeps_recovery_blocked() {
    let root = fixture();
    let mut cache = committed(root.path());
    let refresh = cache.begin_refresh().unwrap();
    fs::write(root.path().join("cache-instance"), B).unwrap();
    assert!(refresh.abort_unchanged().is_err());
    assert!(cache.binding().is_err());
    drop(cache);
    assert!(TrustCache::recover_unchanged(root.path(), PIN).is_err());
    assert!(root.path().join("refresh.pending").is_file());
}

#[test]
fn unchanged_abort_is_the_only_noncommitting_retry() {
    let root = fixture();
    let mut cache = committed(root.path());
    let before = cache.summary().unwrap();
    cache.begin_refresh().unwrap().abort_unchanged().unwrap();
    assert_eq!(cache.summary().unwrap(), before);
    let refresh = cache.begin_refresh().unwrap();
    write_roles(&refresh.metadata_dir(), 2);
    assert!(refresh.abort_unchanged().is_err());
    assert!(cache.summary().is_err());
    assert!(cache.begin_refresh().is_err());
    drop(cache);
    assert!(root.path().join("refresh.pending").exists());
    assert!(TrustCache::open(root.path(), PIN).is_err());
    assert!(TrustCache::recover_unchanged(root.path(), PIN).is_err());
    assert!(root.path().join("refresh.pending").exists());
    assert!(TrustCache::initialize(root.path(), PIN).is_err());
}

#[test]
fn interrupted_unchanged_refresh_requires_explicit_recovery() {
    let root = fixture();
    let mut cache = committed(root.path());
    let before = cache.summary().unwrap();
    {
        let _interrupted = cache.begin_refresh().unwrap();
    }
    assert!(cache.summary().is_err());
    assert!(TrustCache::recover_unchanged(root.path(), PIN).is_err());
    drop(cache);
    assert!(TrustCache::open(root.path(), PIN).is_err());
    assert!(TrustCache::recover_unchanged(root.path(), OTHER_PIN).is_err());
    assert!(root.path().join("refresh.pending").is_file());
    let recovered = TrustCache::recover_unchanged(root.path(), PIN).unwrap();
    assert_eq!(recovered.summary().unwrap(), before);
    assert!(!root.path().join("refresh.pending").exists());
    drop(recovered);
    assert!(TrustCache::recover_unchanged(root.path(), PIN).is_err());
    assert_eq!(
        TrustCache::open(root.path(), PIN)
            .unwrap()
            .summary()
            .unwrap(),
        before
    );
}

#[test]
fn missing_changed_or_unexpected_cached_files_fail_closed() {
    for failure in ["missing", "changed", "unexpected", "clock", "oversized"] {
        let root = fixture();
        drop(committed(root.path()));
        let dir = root.path().join("metadata");
        match failure {
            "missing" => fs::remove_file(dir.join("timestamp.json")).unwrap(),
            "changed" => write_roles(&dir, 2),
            "unexpected" => fs::write(dir.join("unrecognized.json"), b"{}").unwrap(),
            "clock" => fs::write(dir.join("latest_known_time.json"), b"not-json").unwrap(),
            "oversized" => {
                fs::write(dir.join("targets.json"), vec![b'x'; 1024 * 1024 + 1]).unwrap()
            }
            _ => unreachable!(),
        }
        assert!(TrustCache::open(root.path(), PIN).is_err(), "{failure}");
        assert!(TrustCache::initialize(root.path(), PIN).is_err());
    }
}

#[test]
fn missing_or_corrupt_checkpoint_never_rebootstraps() {
    let root = fixture();
    drop(committed(root.path()));
    let path = root.path().join("checkpoint.json");
    let mut snapshot: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    snapshot["state"]["revoked_sha256"] = serde_json::json!([]);
    fs::write(&path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
    assert!(TrustCache::open(root.path(), PIN).is_err());
    fs::remove_file(path).unwrap();
    assert!(TrustCache::open(root.path(), PIN).is_err());
    assert!(TrustCache::initialize(root.path(), PIN).is_err());
}

#[test]
fn invalid_commit_leaves_the_recovery_marker() {
    for failure in [
        "missing-role",
        "invalid-role",
        "unexpected-role",
        "wrong-version",
        "bad-digest",
        "marker",
    ] {
        let root = fixture();
        let mut cache = TrustCache::initialize(root.path(), PIN).unwrap();
        let refresh = cache.begin_refresh().unwrap();
        let dir = refresh.metadata_dir();
        write_roles(&dir, 1);
        let mut revocations = vec![A.to_owned()];
        match failure {
            "missing-role" => fs::remove_file(dir.join("root.json")).unwrap(),
            "invalid-role" => fs::write(dir.join("targets.json"), b"{}").unwrap(),
            "unexpected-role" => fs::write(dir.join("01.publisher.json"), b"{}").unwrap(),
            "wrong-version" => {
                fs::copy(dir.join("targets.json"), dir.join("2.publisher.json")).unwrap();
            }
            "bad-digest" => revocations.push("not-a-digest".into()),
            "marker" => fs::write(root.path().join("refresh.pending"), b"tampered").unwrap(),
            _ => unreachable!(),
        }
        assert!(refresh.commit(&revocations).is_err(), "{failure}");
        drop(cache);
        assert!(root.path().join("refresh.pending").exists());
        assert!(TrustCache::open(root.path(), PIN).is_err());
    }
}

#[test]
fn versioned_delegated_roles_are_inventory_bound() {
    let root = fixture();
    let mut cache = TrustCache::initialize(root.path(), PIN).unwrap();
    let refresh = cache.begin_refresh().unwrap();
    let dir = refresh.metadata_dir();
    write_roles(&dir, 1);
    fs::copy(
        dir.join("targets.json"),
        dir.join("1.publisher.example.json"),
    )
    .unwrap();
    refresh.commit(&[]).unwrap();
    drop(cache);
    assert!(TrustCache::open(root.path(), PIN).is_ok());
    fs::remove_file(dir.join("1.publisher.example.json")).unwrap();
    assert!(TrustCache::open(root.path(), PIN).is_err());
}

#[test]
fn refresh_marker_survives_process_exit_without_destructors() {
    const CHILD_ROOT: &str = "BMS_TEST_ABANDONED_REFRESH_DIR";
    if let Some(path) = std::env::var_os(CHILD_ROOT) {
        let mut cache = TrustCache::open(Path::new(&path), PIN).unwrap();
        let refresh = cache.begin_refresh().unwrap();
        write_roles(&refresh.metadata_dir(), 2);
        // Exit only the test subprocess without unwinding the refresh guard.
        std::process::exit(0);
    }
    let root = fixture();
    drop(committed(root.path()));
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "refresh_marker_survives_process_exit_without_destructors",
        ])
        .env(CHILD_ROOT, root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    assert!(root.path().join("refresh.pending").is_file());
    assert!(TrustCache::open(root.path(), PIN).is_err());
}

#[cfg(unix)]
#[test]
fn links_and_dangling_markers_fail_closed() {
    use std::os::unix::fs::symlink;

    let root = fixture();
    let mut cache = committed(root.path());
    let summary = cache.summary().unwrap();
    drop(cache);
    let path = root.path().join("metadata/targets.json");
    let outside = root.path().join("outside.json");
    fs::rename(&path, &outside).unwrap();
    symlink(&outside, &path).unwrap();
    assert!(TrustCache::open(root.path(), PIN).is_err());
    assert!(outside.is_file());
    fs::remove_file(&path).unwrap();
    fs::rename(outside, path).unwrap();
    cache = TrustCache::open(root.path(), PIN).unwrap();
    assert_eq!(cache.summary().unwrap(), summary);
    drop(cache);
    symlink(
        root.path().join("missing"),
        root.path().join("refresh.pending"),
    )
    .unwrap();
    assert!(TrustCache::open(root.path(), PIN).is_err());
}
