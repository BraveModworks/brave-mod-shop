use bms_manager::{PreviewEntry, PreviewManager};
use bms_sdk::{pack_directory, SettingValue, STOCK_LAYOUT};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
    store: PathBuf,
    source: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "manager-test-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let source = root.join("source");
        let store = root.join("store");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&store).unwrap();
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/examples/compact-layout");
        for name in [
            "manifest.json",
            "layout.json",
            "settings.schema.json",
            "README.md",
        ] {
            fs::copy(example.join(name), source.join(name)).unwrap();
        }
        Self {
            root,
            store,
            source,
        }
    }

    fn bundle(&self, version: &str, id: &str, height: u16) -> Vec<u8> {
        let path = self.source.join("manifest.json");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        manifest["version"] = version.into();
        manifest["id"] = id.into();
        fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        fs::write(
            self.source.join("layout.json"),
            serde_json::to_vec(&serde_json::json!({"tabHeightPx": height, "tabGapPx": 2})).unwrap(),
        )
        .unwrap();
        pack_directory(&self.source).unwrap()
    }

    fn object(&self, entry: &PreviewEntry) -> PathBuf {
        self.store
            .join("objects")
            .join(format!("{}.bmsdev", entry.sha256))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Only the unique directory created exclusively by this test fixture.
        fs::remove_dir_all(&self.root).unwrap();
    }
}

const ID: &str = "org.example.compact-layout";

#[test]
fn explicit_preview_is_digest_scoped_and_never_activates_browser() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let bundle = f.bundle("0.1.0", ID, 32);
    let entry = manager.import_preview(&bundle).unwrap();
    assert_eq!(manager.entries(), std::slice::from_ref(&entry));
    assert_eq!(manager.preview_layout(), STOCK_LAYOUT);
    assert_eq!(manager.active_preview(), None);
    assert!(!manager.activation_authorized());
    assert!(manager.enable_preview(ID, "wrong").is_err());
    manager.enable_preview(ID, &entry.sha256).unwrap();
    assert_eq!(manager.active_preview(), Some(ID));
    assert_eq!(manager.preview_layout().tab_height_px, 32);
    assert!(!manager.activation_authorized());
    assert!(manager.enable_preview(ID, &entry.sha256).is_err());
    assert_eq!(
        manager.setting(ID, "gap").unwrap(),
        SettingValue::Integer(2)
    );
    manager
        .set_setting(ID, "gap", SettingValue::Integer(5))
        .unwrap();
    assert_eq!(
        manager.setting(ID, "gap").unwrap(),
        SettingValue::Integer(5)
    );
    assert!(manager
        .set_setting(ID, "gap", SettingValue::Integer(99))
        .is_err());
    assert!(manager
        .set_setting("org.example.other", "gap", SettingValue::Integer(1))
        .is_err());
    assert!(manager
        .set_setting(ID, "gap", SettingValue::Boolean(true))
        .is_err());
    manager.disable_preview();
    assert_eq!(manager.preview_layout(), STOCK_LAYOUT);
    assert!(manager.setting(ID, "gap").is_err());
}

#[test]
fn inspect_preview_revalidates_indexed_bytes_without_activating() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    let package = manager.inspect_preview(ID).unwrap();
    assert_eq!(package.name(), "Compact Layout");
    assert_eq!(package.settings().count(), 2);
    assert_eq!(manager.active_preview(), None);
    assert!(manager.inspect_preview("org.example.missing").is_err());
    fs::write(f.object(&entry), b"tampered").unwrap();
    assert!(manager.inspect_preview(ID).is_err());
}

#[test]
fn reopen_never_restores_preview_and_safe_mode_is_persistent() {
    let f = Fixture::new();
    let entry;
    {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        entry = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
        manager.enable_preview(ID, &entry.sha256).unwrap();
        manager
            .set_setting(ID, "gap", SettingValue::Integer(5))
            .unwrap();
    }
    {
        let mut manager = PreviewManager::open(&f.store).unwrap();
        assert_eq!(manager.preview_layout(), STOCK_LAYOUT);
        assert_eq!(manager.active_preview(), None);
        manager.enable_preview(ID, &entry.sha256).unwrap();
        assert_eq!(
            manager.setting(ID, "gap").unwrap(),
            SettingValue::Integer(2)
        );
        manager.set_safe_mode(true).unwrap();
        assert_eq!(manager.preview_layout(), STOCK_LAYOUT);
        assert!(manager.enable_preview(ID, &entry.sha256).is_err());
    }
    let mut manager = PreviewManager::open(&f.store).unwrap();
    assert!(manager.safe_mode());
    assert!(manager.enable_preview(ID, &entry.sha256).is_err());
    manager.set_safe_mode(false).unwrap();
    assert_eq!(manager.active_preview(), None);
    manager.enable_preview(ID, &entry.sha256).unwrap();
}

#[test]
fn upgrades_are_atomic_and_version_replacement_is_refused() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let old_bytes = f.bundle("0.1.0", ID, 32);
    let old = manager.import_preview(&old_bytes).unwrap();
    let rev = manager.revision();
    assert_eq!(manager.import_preview(&old_bytes).unwrap(), old);
    assert_eq!(manager.revision(), rev);
    assert!(manager.import_preview(&f.bundle("0.1.0", ID, 33)).is_err());
    manager.enable_preview(ID, &old.sha256).unwrap();
    let new = manager.import_preview(&f.bundle("0.2.0", ID, 34)).unwrap();
    assert_eq!(manager.revision(), rev + 1);
    assert_eq!(manager.preview_layout(), STOCK_LAYOUT);
    assert_eq!(manager.entries(), std::slice::from_ref(&new));
    assert_eq!(fs::read(f.object(&old)).unwrap(), old_bytes);
    assert!(manager.import_preview(&old_bytes).is_err());
    assert!(manager.enable_preview(ID, &old.sha256).is_err());
    manager.enable_preview(ID, &new.sha256).unwrap();
    assert_eq!(manager.preview_layout().tab_height_px, 34);
    manager.remove_preview(ID).unwrap();
    assert_eq!(manager.active_preview(), None);
    assert!(manager.entries().is_empty());
    assert!(f.object(&old).is_file() && f.object(&new).is_file());
    drop(manager);
    assert!(PreviewManager::open(&f.store).unwrap().entries().is_empty());
}

#[test]
fn version_floor_survives_removal_reopen_and_blob_cleanup() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let old = f.bundle("0.1.0", ID, 32);
    manager.import_preview(&old).unwrap();
    let current = f.bundle("0.2.0", ID, 34);
    let newest = manager.import_preview(&current).unwrap();
    manager.remove_preview(ID).unwrap();
    assert_eq!(manager.preview_floor(ID), Some(&newest));
    let plan = manager.plan_cleanup().unwrap();
    assert_eq!(plan.objects().len(), 2);
    let report = manager.cleanup(&plan).unwrap();
    assert!(report.complete);
    assert_eq!(report.removed_objects, 2);
    assert_eq!(report.removed_bytes, plan.candidate_bytes());
    assert!(!f.object(&newest).exists());
    drop(manager);

    let mut manager = PreviewManager::open(&f.store).unwrap();
    assert!(manager.entries().is_empty());
    assert_eq!(manager.preview_floor(ID), Some(&newest));
    let revision = manager.revision();
    assert!(manager.import_preview(&old).is_err());
    assert!(manager.import_preview(&f.bundle("0.2.0", ID, 35)).is_err());
    assert_eq!(manager.revision(), revision);
    assert_eq!(manager.import_preview(&current).unwrap(), newest);
    assert!(f.object(&newest).is_file());
    assert_eq!(manager.active_preview(), None);
    let newer = manager.import_preview(&f.bundle("0.3.0", ID, 36)).unwrap();
    assert_eq!(manager.preview_floor(ID), Some(&newer));
    assert!(!manager.activation_authorized());
}

#[test]
fn cleanup_preserves_indexed_objects_pending_files_and_external_hardlinks() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let old = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    let current = manager.import_preview(&f.bundle("0.2.0", ID, 34)).unwrap();
    let other = manager
        .import_preview(&f.bundle("0.1.0", "org.example.other", 36))
        .unwrap();
    let pending = f.store.join("objects").join(".pending-123-456");
    let snapshot = f.store.join(".pending-123-457");
    fs::write(&pending, b"interrupted object").unwrap();
    fs::write(&snapshot, b"interrupted snapshot").unwrap();
    let external = f.root.join("external-copy");
    fs::hard_link(f.object(&old), &external).unwrap();
    let original = fs::read(&external).unwrap();
    let plan = manager.plan_cleanup().unwrap();
    assert_eq!(plan.objects(), std::slice::from_ref(&old));
    assert_eq!(plan.retained_pending_files(), 1);
    assert_eq!(plan.candidate_bytes(), old.size);
    manager.enable_preview(ID, &current.sha256).unwrap();
    assert!(manager.cleanup(&plan).is_err());
    assert!(f.object(&old).exists());
    manager.disable_preview();
    let revision = manager.revision();
    let report = manager.cleanup(&plan).unwrap();
    assert!(report.complete);
    assert_eq!(report.removed_objects, 1);
    assert_eq!(report.removed_bytes, old.size);
    assert_eq!(manager.revision(), revision);
    assert!(!f.object(&old).exists());
    assert!(f.object(&current).is_file() && f.object(&other).is_file());
    assert_eq!(fs::read(&external).unwrap(), original);
    assert_eq!(fs::read(pending).unwrap(), b"interrupted object");
    assert_eq!(fs::read(snapshot).unwrap(), b"interrupted snapshot");
    assert!(manager.cleanup(&plan).is_err());
    let empty = manager.plan_cleanup().unwrap();
    assert!(empty.objects().is_empty());
    assert!(manager.cleanup(&empty).unwrap().complete);
    drop(manager);
    assert_eq!(PreviewManager::open(&f.store).unwrap().entries().len(), 2);
}

#[test]
fn cleanup_refuses_stale_plans_and_unknown_or_tampered_objects() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let old = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    let current = manager.import_preview(&f.bundle("0.2.0", ID, 34)).unwrap();
    let stale = manager.plan_cleanup().unwrap();
    manager.set_safe_mode(true).unwrap();
    assert!(manager.cleanup(&stale).is_err());
    assert!(f.object(&old).exists());
    let plan = manager.plan_cleanup().unwrap();
    let unknown = f.store.join("objects").join("unknown.txt");
    fs::write(&unknown, b"not owned by cleanup").unwrap();
    assert!(manager.plan_cleanup().is_err());
    assert!(manager.cleanup(&plan).is_err());
    assert!(f.object(&old).exists());
    assert_eq!(fs::read(&unknown).unwrap(), b"not owned by cleanup");
    fs::remove_file(unknown).unwrap();
    // A different valid SDK bundle under a known object's name is not eligible.
    fs::write(f.object(&old), f.bundle("0.1.0", ID, 33)).unwrap();
    assert!(manager.cleanup(&plan).is_err());
    assert!(f.object(&old).exists());
    assert!(f.object(&current).exists());
}

#[test]
fn cleanup_plan_is_bound_to_the_store_and_current_inventory() {
    let f = Fixture::new();
    let g = Fixture::new();
    let mut a = PreviewManager::initialize(&f.store).unwrap();
    let mut b = PreviewManager::initialize(&g.store).unwrap();
    let bytes = f.bundle("0.1.0", ID, 32);
    let old = a.import_preview(&bytes).unwrap();
    b.import_preview(&bytes).unwrap();
    a.remove_preview(ID).unwrap();
    b.remove_preview(ID).unwrap();
    let plan = a.plan_cleanup().unwrap();
    assert!(b.cleanup(&plan).is_err());
    assert!(g.object(&old).exists());
    let orphan = f.bundle("0.2.0", ID, 34);
    let hash = format!("{:x}", Sha256::digest(&orphan));
    let extra = f.store.join("objects").join(format!("{hash}.bmsdev"));
    fs::write(&extra, &orphan).unwrap();
    assert!(a.cleanup(&plan).is_err());
    assert!(f.object(&old).exists() && extra.exists());
    assert_eq!(a.plan_cleanup().unwrap().objects().len(), 2);
    // Orphan discovery does not promote uncommitted versions into floors.
    assert_eq!(a.preview_floor(ID), Some(&old));
}

fn write_legacy_snapshot(
    f: &Fixture,
    revision: u64,
    safe_mode: bool,
    entries: &[PreviewEntry],
) -> Vec<u8> {
    // Match the previous schema's canonical field order exactly.
    let payload = format!(
        r#"{{"schema_version":1,"revision":{revision},"safe_mode":{safe_mode},"entries":{}}}"#,
        serde_json::to_string(entries).unwrap()
    );
    let hash = format!("{:x}", Sha256::digest(payload.as_bytes()));
    let bytes = format!(r#"{{"state":{payload},"sha256":"{hash}"}}"#).into_bytes();
    fs::write(f.store.join("state.json"), &bytes).unwrap();
    bytes
}

#[test]
fn legacy_migration_is_explicit_atomic_and_preserves_safe_mode() {
    let f = Fixture::new();
    let entry = {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        manager.import_preview(&f.bundle("0.2.0", ID, 34)).unwrap()
    };
    let legacy = write_legacy_snapshot(&f, 5, true, std::slice::from_ref(&entry));
    let path = f.store.join("state.json");
    let error = PreviewManager::open(&f.store).err().unwrap();
    assert_eq!(
        error.to_string(),
        "legacy preview store requires explicit migration"
    );
    assert_eq!(fs::read(&path).unwrap(), legacy);
    let mut manager = PreviewManager::migrate_legacy(&f.store).unwrap();
    assert_eq!(manager.revision(), 6);
    assert_eq!(manager.entries(), std::slice::from_ref(&entry));
    assert_eq!(manager.preview_floor(ID), Some(&entry));
    assert!(manager.safe_mode());
    assert_eq!(manager.active_preview(), None);
    assert!(manager.enable_preview(ID, &entry.sha256).is_err());
    assert!(manager.import_preview(&f.bundle("0.1.0", ID, 32)).is_err());
    drop(manager);
    let migrated = fs::read(&path).unwrap();
    assert_ne!(migrated, legacy);
    assert!(PreviewManager::migrate_legacy(&f.store).is_err());
    assert_eq!(fs::read(path).unwrap(), migrated);
    assert_eq!(
        PreviewManager::open(&f.store).unwrap().preview_floor(ID),
        Some(&entry)
    );
}

#[test]
fn legacy_migration_refuses_corruption_without_rewriting_snapshot() {
    let f = Fixture::new();
    let entry = {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap()
    };
    let legacy = write_legacy_snapshot(&f, 2, false, std::slice::from_ref(&entry));
    fs::write(f.object(&entry), b"corrupt legacy bundle").unwrap();
    assert!(PreviewManager::migrate_legacy(&f.store).is_err());
    assert_eq!(fs::read(f.store.join("state.json")).unwrap(), legacy);
}

fn write_snapshot_payload(f: &Fixture, payload: &str) -> Vec<u8> {
    let sha = format!("{:x}", Sha256::digest(payload.as_bytes()));
    let bytes = format!(r#"{{"state":{payload},"sha256":"{sha}"}}"#).into_bytes();
    fs::write(f.store.join("state.json"), &bytes).unwrap();
    bytes
}

#[test]
fn durable_settings_survive_reopen_without_resuming_preview() {
    let f = Fixture::new();
    let bytes = f.bundle("0.1.0", ID, 32);
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&bytes).unwrap();
    let rev = manager.revision();
    assert_eq!(
        manager
            .configured_setting(ID, &entry.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(2)
    );
    manager
        .configure_setting(ID, &entry.sha256, rev, "gap", SettingValue::Integer(5))
        .unwrap();
    assert_eq!(manager.revision(), rev + 1);
    assert!(manager
        .configure_setting(ID, &entry.sha256, rev, "gap", SettingValue::Integer(6))
        .is_err());
    manager
        .configure_setting(
            ID,
            &entry.sha256,
            manager.revision(),
            "compact",
            SettingValue::Boolean(false),
        )
        .unwrap();
    assert_eq!(manager.active_preview(), None);
    let rev = manager.revision();
    manager
        .configure_setting(ID, &entry.sha256, rev, "gap", SettingValue::Integer(5))
        .unwrap();
    assert_eq!(manager.revision(), rev);
    assert_eq!(manager.import_preview(&bytes).unwrap(), entry);
    assert_eq!(manager.revision(), rev);
    manager.enable_preview(ID, &entry.sha256).unwrap();
    assert_eq!(
        manager.setting(ID, "gap").unwrap(),
        SettingValue::Integer(5)
    );
    assert_eq!(
        manager.setting(ID, "compact").unwrap(),
        SettingValue::Boolean(false)
    );
    // Active mock edits remain ephemeral; only explicit configuration persists.
    manager
        .set_setting(ID, "gap", SettingValue::Integer(7))
        .unwrap();
    assert_eq!(
        manager
            .configured_setting(ID, &entry.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(5)
    );
    manager
        .configure_setting(ID, &entry.sha256, rev, "gap", SettingValue::Integer(4))
        .unwrap();
    assert_eq!(manager.active_preview(), None);
    assert_eq!(manager.preview_layout(), STOCK_LAYOUT);
    manager.set_safe_mode(true).unwrap();
    drop(manager);

    let mut manager = PreviewManager::open(&f.store).unwrap();
    assert!(manager.safe_mode());
    assert_eq!(manager.active_preview(), None);
    assert_eq!(
        manager
            .configured_setting(ID, &entry.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(4)
    );
    assert!(manager.enable_preview(ID, &entry.sha256).is_err());
    manager.set_safe_mode(false).unwrap();
    assert_eq!(manager.active_preview(), None);
    manager.enable_preview(ID, &entry.sha256).unwrap();
    assert_eq!(
        manager.setting(ID, "gap").unwrap(),
        SettingValue::Integer(4)
    );
    assert_eq!(
        manager.setting(ID, "compact").unwrap(),
        SettingValue::Boolean(false)
    );
    assert!(!manager.activation_authorized());
    manager
        .configure_setting(
            ID,
            &entry.sha256,
            manager.revision(),
            "gap",
            SettingValue::Integer(2),
        )
        .unwrap();
    let rev = manager.revision();
    manager
        .configure_setting(ID, &entry.sha256, rev, "gap", SettingValue::Integer(2))
        .unwrap();
    assert_eq!(manager.revision(), rev);
    manager
        .reset_configured_settings(ID, &entry.sha256, rev)
        .unwrap();
    assert_eq!(manager.revision(), rev + 1);
    assert_eq!(
        manager
            .configured_setting(ID, &entry.sha256, "compact")
            .unwrap(),
        SettingValue::Boolean(true)
    );
    let state = fs::read_to_string(f.store.join("state.json")).unwrap();
    assert!(state.contains(r#""overrides":[]"#));
    assert_eq!(manager.active_preview(), None);
}

#[test]
fn saved_configuration_is_digest_scoped_and_never_transferred() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let old = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    let other = manager
        .import_preview(&f.bundle("0.1.0", "org.example.other", 34))
        .unwrap();
    let rev = manager.revision();
    for (id, sha, key, value) in [
        (ID, "bad-digest", "gap", SettingValue::Integer(5)),
        (
            &other.id,
            old.sha256.as_str(),
            "gap",
            SettingValue::Integer(5),
        ),
        (
            ID,
            old.sha256.as_str(),
            "missing",
            SettingValue::Boolean(false),
        ),
        (ID, old.sha256.as_str(), "gap", SettingValue::Boolean(true)),
        (ID, old.sha256.as_str(), "gap", SettingValue::Integer(9)),
        (
            ID,
            old.sha256.as_str(),
            "../outside",
            SettingValue::Integer(3),
        ),
    ] {
        assert!(manager.configure_setting(id, sha, rev, key, value).is_err());
    }
    assert_eq!(manager.revision(), rev);
    manager
        .configure_setting(ID, &old.sha256, rev, "gap", SettingValue::Integer(7))
        .unwrap();
    manager
        .configure_setting(
            &other.id,
            &other.sha256,
            manager.revision(),
            "gap",
            SettingValue::Integer(6),
        )
        .unwrap();
    let new_bytes = f.bundle("0.2.0", ID, 35);
    let new = manager.import_preview(&new_bytes).unwrap();
    assert!(manager.configured_setting(ID, &old.sha256, "gap").is_err());
    assert!(manager
        .configure_setting(
            ID,
            &old.sha256,
            manager.revision(),
            "gap",
            SettingValue::Integer(5)
        )
        .is_err());
    assert_eq!(
        manager.configured_setting(ID, &new.sha256, "gap").unwrap(),
        SettingValue::Integer(2)
    );
    assert_eq!(
        manager
            .configured_setting(&other.id, &other.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(6)
    );
    manager
        .configure_setting(
            ID,
            &new.sha256,
            manager.revision(),
            "gap",
            SettingValue::Integer(4),
        )
        .unwrap();
    manager.remove_preview(ID).unwrap();
    assert!(manager
        .reset_configured_settings(ID, &new.sha256, manager.revision())
        .is_err());
    manager.import_preview(&new_bytes).unwrap();
    assert_eq!(
        manager.configured_setting(ID, &new.sha256, "gap").unwrap(),
        SettingValue::Integer(2)
    );
    assert_eq!(
        manager
            .configured_setting(&other.id, &other.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(6)
    );
    let state = fs::read_to_string(f.store.join("state.json")).unwrap();
    assert!(!state.contains(&format!(r#""id":"{ID}","sha256""#)));
}

#[test]
fn schema_two_migration_preserves_removed_id_floors_and_safe_mode() {
    let f = Fixture::new();
    let (removed, indexed) = {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        let removed = manager.import_preview(&f.bundle("0.2.0", ID, 32)).unwrap();
        manager.remove_preview(ID).unwrap();
        let indexed = manager
            .import_preview(&f.bundle("0.1.0", "org.example.other", 34))
            .unwrap();
        (removed, indexed)
    };
    let entries = serde_json::to_string(std::slice::from_ref(&indexed)).unwrap();
    let floors = serde_json::to_string(&[removed.clone(), indexed.clone()]).unwrap();
    let legacy = write_snapshot_payload(
        &f,
        &format!(
            r#"{{"schema_version":2,"revision":7,"safe_mode":true,"entries":{entries},"floors":{floors}}}"#
        ),
    );
    assert!(PreviewManager::open(&f.store).is_err());
    assert_eq!(fs::read(f.store.join("state.json")).unwrap(), legacy);
    let mut manager = PreviewManager::migrate_legacy(&f.store).unwrap();
    assert_eq!(manager.revision(), 8);
    assert!(manager.safe_mode());
    assert_eq!(manager.preview_floor(ID), Some(&removed));
    assert_eq!(manager.entries(), std::slice::from_ref(&indexed));
    assert!(manager.import_preview(&f.bundle("0.1.0", ID, 32)).is_err());
    assert_eq!(
        manager
            .configured_setting(&indexed.id, &indexed.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(2)
    );
    drop(manager);
    let manager = PreviewManager::open(&f.store).unwrap();
    assert_eq!(manager.preview_floor(ID), Some(&removed));
    assert_eq!(manager.active_preview(), None);
}

#[test]
fn checksum_valid_invalid_saved_settings_fail_closed() {
    let f = Fixture::new();
    let entry = {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap()
    };
    let entries = serde_json::to_string(std::slice::from_ref(&entry)).unwrap();
    let setting = |key: &str, value: &str, digest: &str| {
        format!(r#"{{"id":"{ID}","sha256":"{digest}","key":"{key}","value":{value}}}"#)
    };
    let good = setting("gap", "5", &entry.sha256);
    for overrides in [
        setting("gap", "99", &entry.sha256),
        setting("gap", "true", &entry.sha256),
        setting("unknown", "false", &entry.sha256),
        setting("gap", "5", &"0".repeat(64)),
        setting("../outside", "5", &entry.sha256),
        setting("gap", r#""private-data""#, &entry.sha256),
        format!("{good},{good}"),
        format!("{good},{}", setting("compact", "false", &entry.sha256)),
        (0..257)
            .map(|n| setting(&format!("field-{n:03}"), "false", &entry.sha256))
            .collect::<Vec<_>>()
            .join(","),
    ] {
        let bytes = write_snapshot_payload(
            &f,
            &format!(
                r#"{{"schema_version":3,"revision":2,"safe_mode":false,"entries":{entries},"floors":{entries},"overrides":[{overrides}]}}"#
            ),
        );
        assert!(PreviewManager::open(&f.store).is_err());
        assert!(PreviewManager::migrate_legacy(&f.store).is_err());
        assert_eq!(fs::read(f.store.join("state.json")).unwrap(), bytes);
    }
    // Establish that the exact canonical checksum fixture is actually valid.
    write_snapshot_payload(
        &f,
        &format!(
            r#"{{"schema_version":3,"revision":2,"safe_mode":false,"entries":{entries},"floors":{entries},"overrides":[{good}]}}"#
        ),
    );
    let manager = PreviewManager::open(&f.store).unwrap();
    assert_eq!(
        manager
            .configured_setting(ID, &entry.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(5)
    );
}

#[test]
fn corrupted_snapshot_blocks_even_idempotent_configuration_and_disables_preview() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    manager.enable_preview(ID, &entry.sha256).unwrap();
    let path = f.store.join("state.json");
    fs::write(&path, b"damaged config snapshot").unwrap();
    assert!(manager
        .configure_setting(
            ID,
            &entry.sha256,
            manager.revision(),
            "gap",
            SettingValue::Integer(2)
        )
        .is_err());
    assert!(manager.safe_mode());
    assert_eq!(manager.active_preview(), None);
    assert_eq!(fs::read(path).unwrap(), b"damaged config snapshot");
}

#[test]
fn full_configuration_capacity_refuses_new_overrides_without_evicting() {
    let f = Fixture::new();
    let fields: Vec<_> = (0..32)
        .map(
            |n| serde_json::json!({"type":"boolean", "id":format!("field-{n:02}"), "default":true}),
        )
        .collect();
    fs::write(
        f.source.join("settings.schema.json"),
        serde_json::to_vec(&serde_json::json!({"schemaVersion":1,"fields":fields})).unwrap(),
    )
    .unwrap();
    let entries = {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        (0..9)
            .map(|n| {
                manager
                    .import_preview(&f.bundle("0.1.0", &format!("org.example.capacity-{n}"), 32))
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    // Construct a real, checksum-valid full snapshot using nine SDK-verified
    // bundles. Avoid hundreds of redundant durable writes in this boundary test.
    let mut values = Vec::new();
    for entry in &entries[..8] {
        for n in 0..32 {
            values.push(format!(
                r#"{{"id":"{}","sha256":"{}","key":"field-{n:02}","value":false}}"#,
                entry.id, entry.sha256
            ));
        }
    }
    let catalog = serde_json::to_string(&entries).unwrap();
    write_snapshot_payload(
        &f,
        &format!(
            r#"{{"schema_version":3,"revision":10,"safe_mode":false,"entries":{catalog},"floors":{catalog},"overrides":[{}]}}"#,
            values.join(",")
        ),
    );
    let mut manager = PreviewManager::open(&f.store).unwrap();
    let extra = &entries[8];
    let rev = manager.revision();
    assert!(manager
        .configure_setting(
            &extra.id,
            &extra.sha256,
            rev,
            "field-00",
            SettingValue::Boolean(false)
        )
        .is_err());
    assert_eq!(manager.revision(), rev);
    for entry in &entries[..8] {
        assert_eq!(
            manager
                .configured_setting(&entry.id, &entry.sha256, "field-00")
                .unwrap(),
            SettingValue::Boolean(false)
        );
    }
    let first = &entries[0];
    manager
        .configure_setting(
            &first.id,
            &first.sha256,
            rev,
            "field-00",
            SettingValue::Boolean(true),
        )
        .unwrap();
    manager
        .configure_setting(
            &extra.id,
            &extra.sha256,
            manager.revision(),
            "field-00",
            SettingValue::Boolean(false),
        )
        .unwrap();
    assert_eq!(
        manager
            .configured_setting(&extra.id, &extra.sha256, "field-00")
            .unwrap(),
        SettingValue::Boolean(false)
    );
    assert_eq!(
        manager
            .configured_setting(&first.id, &first.sha256, "field-01")
            .unwrap(),
        SettingValue::Boolean(false)
    );
    assert_eq!(manager.active_preview(), None);
}

#[test]
fn snapshot_mutation_refuses_to_overwrite_corruption() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    manager.enable_preview(ID, &entry.sha256).unwrap();
    let path = f.store.join("state.json");
    fs::write(&path, b"corrupt state after open").unwrap();
    assert!(manager.remove_preview(ID).is_err());
    assert!(manager.safe_mode());
    assert_eq!(manager.active_preview(), None);
    assert_eq!(manager.preview_floor(ID), Some(&entry));
    assert_eq!(fs::read(path).unwrap(), b"corrupt state after open");
    assert!(f.object(&entry).exists());
}

#[test]
fn inconsistent_or_oversized_floor_history_is_refused() {
    let f = Fixture::new();
    let entry = {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap()
    };
    let entries = serde_json::to_string(std::slice::from_ref(&entry)).unwrap();
    let mut history = Vec::new();
    for index in 0..257 {
        let mut floor = entry.clone();
        floor.id = format!("org.example.floor-{index:03}");
        history.push(floor);
    }
    let oversized = serde_json::to_string(&history).unwrap();
    let duplicated = serde_json::to_string(&[entry.clone(), entry.clone()]).unwrap();
    let mut different = entry.clone();
    different.version = "0.2.0".to_owned();
    let mismatch = serde_json::to_string(&[different]).unwrap();
    for floors in ["[]".to_owned(), oversized, duplicated, mismatch] {
        let payload = format!(
            r#"{{"schema_version":2,"revision":2,"safe_mode":false,"entries":{entries},"floors":{floors}}}"#
        );
        let hash = format!("{:x}", Sha256::digest(payload.as_bytes()));
        fs::write(
            f.store.join("state.json"),
            format!(r#"{{"state":{payload},"sha256":"{hash}"}}"#),
        )
        .unwrap();
        assert!(PreviewManager::open(&f.store).is_err());
        assert!(PreviewManager::migrate_legacy(&f.store).is_err());
    }
}

#[test]
fn uncommitted_blobs_and_staged_snapshots_are_not_discoverable() {
    let f = Fixture::new();
    let old;
    {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        old = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    }
    let orphan = f.bundle("0.2.0", ID, 34);
    let hash = format!("{:x}", Sha256::digest(&orphan));
    fs::write(
        f.store.join("objects").join(format!("{hash}.bmsdev")),
        &orphan,
    )
    .unwrap();
    fs::write(f.store.join(".pending-interrupted"), b"incomplete snapshot").unwrap();
    let mut manager = PreviewManager::open(&f.store).unwrap();
    assert_eq!(manager.entries(), std::slice::from_ref(&old));
    assert!(manager.enable_preview(ID, &hash).is_err());
    let new = manager.import_preview(&orphan).unwrap();
    assert_eq!(new.sha256, hash);
    assert_eq!(manager.entries(), &[new]);
}

#[test]
fn failed_snapshot_commit_disables_preview_and_requires_reopen() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let old = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    manager.enable_preview(ID, &old.sha256).unwrap();
    // Synthetic filesystem failure immediately before the state replacement.
    let state_path = f.store.join("state.json");
    let saved_state = f.root.join("saved-state.json");
    fs::rename(&state_path, &saved_state).unwrap();
    assert!(manager.import_preview(&f.bundle("0.2.0", ID, 34)).is_err());
    assert!(manager.safe_mode());
    assert_eq!(manager.active_preview(), None);
    assert_eq!(manager.preview_layout(), STOCK_LAYOUT);
    assert!(manager.set_safe_mode(false).is_err());
    assert!(manager.enable_preview(ID, &old.sha256).is_err());
    drop(manager);
    assert!(PreviewManager::open(&f.store).is_err());
    // Restore the exact pre-fault fixture snapshot, not a production recovery API.
    fs::rename(saved_state, state_path).unwrap();
    let manager = PreviewManager::open(&f.store).unwrap();
    assert_eq!(manager.entries(), &[old]);
    assert_eq!(manager.active_preview(), None);
}

#[test]
fn invalid_or_corrupt_packages_are_refused() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    assert!(manager.import_preview(b"malformed bundle").is_err());
    assert!(manager.import_preview(&vec![0; 512 * 1024 + 1]).is_err());
    assert!(manager.entries().is_empty());
    let entry = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    fs::write(f.object(&entry), b"corrupt cached object").unwrap();
    assert!(manager.enable_preview(ID, &entry.sha256).is_err());
    assert_eq!(manager.preview_layout(), STOCK_LAYOUT);
    drop(manager);
    assert!(PreviewManager::open(&f.store).is_err());
    assert!(PreviewManager::initialize(&f.store).is_err());
}

#[test]
fn corrupted_state_is_never_reinitialized() {
    let f = Fixture::new();
    drop(PreviewManager::initialize(&f.store).unwrap());
    let path = f.store.join("state.json");
    fs::write(&path, b"{\"schema\":1}").unwrap();
    assert!(PreviewManager::open(&f.store).is_err());
    assert!(PreviewManager::initialize(&f.store).is_err());
    assert_eq!(fs::read(path).unwrap(), b"{\"schema\":1}");
}

#[test]
fn exclusive_writer_and_absolute_paths() {
    let f = Fixture::new();
    assert!(PreviewManager::initialize(Path::new("relative-store")).is_err());
    let manager = PreviewManager::initialize(&f.store).unwrap();
    assert!(PreviewManager::open(&f.store).is_err());
    assert!(PreviewManager::initialize(&f.store).is_err());
    drop(manager);
    assert!(PreviewManager::open(&f.store).is_ok());
}

#[test]
fn exclusive_preview_slot_and_sorted_local_catalog() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let z = manager
        .import_preview(&f.bundle("0.1.0", "org.example.zulu", 34))
        .unwrap();
    let a = manager
        .import_preview(&f.bundle("0.1.0", "org.example.alpha", 32))
        .unwrap();
    assert_eq!(manager.entries(), &[a.clone(), z.clone()]);
    manager.enable_preview(&a.id, &a.sha256).unwrap();
    assert!(manager.enable_preview(&z.id, &z.sha256).is_err());
    manager.disable_preview();
    manager.enable_preview(&z.id, &z.sha256).unwrap();
    assert_eq!(manager.preview_layout().tab_height_px, 34);
}

#[test]
fn correctly_checksummed_state_cannot_inject_object_paths() {
    let f = Fixture::new();
    let entry = {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap()
    };
    // Use the actual canonical struct field order and a valid corruption
    // checksum so the path guard, not merely the checksum, is exercised.
    let payload = format!(
        r#"{{"schema_version":1,"revision":2,"safe_mode":false,"entries":[{{"id":"{}","version":"{}","sha256":"../outside","size":{}}}]}}"#,
        entry.id, entry.version, entry.size
    );
    let sha = format!("{:x}", Sha256::digest(payload.as_bytes()));
    fs::write(
        f.store.join("state.json"),
        format!(r#"{{"state":{payload},"sha256":"{sha}"}}"#),
    )
    .unwrap();
    let error = PreviewManager::open(&f.store)
        .err()
        .expect("path injection must be refused");
    assert_eq!(error.to_string(), "invalid object digest");
}

#[test]
#[ignore = "invoked only by the parent crash-recovery test"]
fn child_holds_preview_lock() {
    use std::{env, thread, time::Duration};
    let store = PathBuf::from(env::var_os("BMS_MANAGER_TEST_STORE").expect("fixture only"));
    let ready = PathBuf::from(env::var_os("BMS_MANAGER_TEST_READY").expect("fixture only"));
    let mut manager = PreviewManager::open(&store).unwrap();
    let entry = manager.entries()[0].clone();
    manager.enable_preview(&entry.id, &entry.sha256).unwrap();
    assert_eq!(
        manager.setting(&entry.id, "gap").unwrap(),
        SettingValue::Integer(5)
    );
    manager
        .set_setting(&entry.id, "gap", SettingValue::Integer(7))
        .unwrap();
    fs::write(ready, b"ready").unwrap();
    // Bound the lifetime even if the parent itself is terminated.
    thread::sleep(Duration::from_secs(30));
    panic!("parent did not terminate fixture in time");
}

#[test]
fn abrupt_process_exit_releases_lock_and_never_resumes_preview() {
    use std::{
        process::{Child, Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let f = Fixture::new();
    let entry = {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        let entry = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
        manager
            .configure_setting(
                ID,
                &entry.sha256,
                manager.revision(),
                "gap",
                SettingValue::Integer(5),
            )
            .unwrap();
        entry
    };
    let ready = f.root.join("child-ready");
    let mut child = ChildGuard(
        Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "child_holds_preview_lock"])
            .env("BMS_MANAGER_TEST_STORE", &f.store)
            .env("BMS_MANAGER_TEST_READY", &ready)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready.is_file() {
        assert!(
            Instant::now() < deadline,
            "child did not acquire preview lock"
        );
        assert!(child.0.try_wait().unwrap().is_none(), "child exited early");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(PreviewManager::open(&f.store).is_err());
    child.0.kill().unwrap();
    assert!(!child.0.wait().unwrap().success());
    let manager = PreviewManager::open(&f.store).unwrap();
    assert_eq!(
        manager
            .configured_setting(ID, &entry.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(5)
    );
    assert_eq!(manager.entries(), &[entry]);
    assert_eq!(manager.active_preview(), None);
    assert_eq!(manager.preview_layout(), STOCK_LAYOUT);
    assert!(!manager.activation_authorized());
}

#[cfg(unix)]
#[test]
fn symbolic_store_and_object_paths_are_refused() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let alias = f.root.join("alias");
    symlink(&f.store, &alias).unwrap();
    assert!(PreviewManager::initialize(&alias).is_err());
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    let object = f.object(&entry);
    let elsewhere = f.root.join("elsewhere");
    fs::rename(&object, &elsewhere).unwrap();
    symlink(&elsewhere, &object).unwrap();
    assert!(manager.enable_preview(ID, &entry.sha256).is_err());
    drop(manager);
    assert!(PreviewManager::open(&f.store).is_err());
}

#[cfg(unix)]
#[test]
fn orphan_symlink_cannot_be_cleaned_or_followed() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    manager.remove_preview(ID).unwrap();
    let plan = manager.plan_cleanup().unwrap();
    let outside = f.root.join("outside");
    fs::rename(f.object(&entry), &outside).unwrap();
    symlink(&outside, f.object(&entry)).unwrap();
    assert!(manager.cleanup(&plan).is_err());
    assert!(outside.is_file());
    assert!(f.object(&entry).is_symlink());
}

fn write_grouped_schema(f: &Fixture) {
    let mut schema: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../sdk/docs/mod-settings/examples/quiet-new-tab.settings.schema.json"
    ))
    .unwrap();
    schema["schemaVersion"] = serde_json::json!(2);
    fs::write(
        f.source.join("settings.schema.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();
}

#[test]
fn grouped_preview_edits_are_normalized_restartable_and_exact_bundle_scoped() {
    use serde_json::json;
    let f = Fixture::new();
    write_grouped_schema(&f);
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap();
    let sha = &entry.sha256;
    let initial_revision = manager.revision();
    manager.enable_preview(ID, sha).unwrap();
    manager
        .configure_form_setting(ID, sha, initial_revision, "clockSize", &json!(88))
        .unwrap();
    assert_eq!(manager.active_preview(), None);
    assert!(manager
        .configure_form_setting(ID, sha, initial_revision, "showClock", &json!(false))
        .is_err());
    manager
        .configure_form_setting(ID, sha, manager.revision(), "showClock", &json!(false))
        .unwrap();
    manager
        .configure_form_setting(ID, sha, manager.revision(), "accent", &json!("#a1b2c3"))
        .unwrap();
    let revision = manager.revision();
    for (key, value) in [
        ("clockSize", json!(96)),
        ("font", json!("Unknown Font")),
        ("wallpaper", json!("external.png")),
        ("css", json!("p { color: red; }")),
    ] {
        assert!(manager
            .configure_form_setting(ID, sha, revision, key, &value)
            .is_err());
    }
    assert_eq!(manager.revision(), revision);
    drop(manager);

    let mut manager = PreviewManager::open(&f.store).unwrap();
    let saved = manager.configured_form_settings(ID, sha).unwrap().unwrap();
    assert_eq!(saved.revision, revision);
    assert_eq!(saved.schema["schemaVersion"], 2);
    assert_eq!(saved.overrides["showClock"], json!(false));
    assert_eq!(saved.overrides["clockSize"], json!(88.0));
    assert_eq!(saved.overrides["accent"], json!("#A1B2C3"));
    assert_eq!(manager.active_preview(), None);
    manager
        .reset_configured_form_setting(ID, sha, revision, "clockSize")
        .unwrap();
    assert!(!manager
        .configured_form_settings(ID, sha)
        .unwrap()
        .unwrap()
        .overrides
        .contains_key("clockSize"));

    let next = manager.import_preview(&f.bundle("0.2.0", ID, 33)).unwrap();
    assert!(manager.configured_form_settings(ID, sha).is_err());
    assert!(manager
        .configured_form_settings(ID, &next.sha256)
        .unwrap()
        .unwrap()
        .overrides
        .is_empty());
}

#[test]
fn checksum_valid_grouped_value_outside_bundle_schema_blocks_reopen() {
    let f = Fixture::new();
    write_grouped_schema(&f);
    let entry = {
        let mut manager = PreviewManager::initialize(&f.store).unwrap();
        manager.import_preview(&f.bundle("0.1.0", ID, 32)).unwrap()
    };
    let entries = serde_json::to_string(std::slice::from_ref(&entry)).unwrap();
    let sha = entry.sha256;
    let payload = |value: &str| {
        format!(
            r#"{{"schema_version":3,"revision":2,"safe_mode":false,"entries":{entries},"floors":{entries},"overrides":[],"grouped_overrides":[{{"id":"{ID}","sha256":"{sha}","key":"showClock","value":{value}}}]}}"#
        )
    };
    write_snapshot_payload(&f, &payload("false"));
    let manager = PreviewManager::open(&f.store).unwrap();
    assert!(manager.verify_indexed_state().is_ok());
    drop(manager);

    let tampered = write_snapshot_payload(&f, &payload("7"));
    assert!(PreviewManager::open(&f.store).is_err());
    assert_eq!(fs::read(f.store.join("state.json")).unwrap(), tampered);
}
