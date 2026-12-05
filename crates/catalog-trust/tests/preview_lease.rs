use bms_catalog_trust::{InstallRequest, OfflineInstallStore, PreviewLeaseRequest, RemoveRequest};
use bms_manager::PreviewManager;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::PathBuf};
use uuid::Uuid;

#[path = "preview_lease/review.rs"]
mod review;

#[derive(Deserialize)]
struct SignedFixture {
    root: String,
    id: String,
    revisions: Vec<Revision>,
}

#[derive(Deserialize)]
struct Revision {
    index_sha256: String,
    package_sha256: String,
    files: BTreeMap<String, String>,
}

impl Revision {
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        self.files
            .iter()
            .map(|(name, data)| (name.clone(), hex::decode(data).unwrap()))
            .collect()
    }

    fn install(&self, id: &str) -> InstallRequest {
        InstallRequest {
            index_sha256: self.index_sha256.clone(),
            id: id.into(),
            package_sha256: self.package_sha256.clone(),
            confirmed: true,
        }
    }

    fn lease(&self, id: &str, confirmed: bool) -> PreviewLeaseRequest {
        PreviewLeaseRequest {
            index_sha256: self.index_sha256.clone(),
            id: id.into(),
            package_sha256: self.package_sha256.clone(),
            activation_confirmed: confirmed,
        }
    }
}

struct TestStore {
    path: PathBuf,
    fixture: SignedFixture,
}

impl TestStore {
    fn new() -> Self {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("preview-lease-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        let fixture = serde_json::from_str(include_str!("fixtures/preview_lease.json")).unwrap();
        Self { path, fixture }
    }

    fn pin(&self) -> Vec<u8> {
        hex::decode(&self.fixture.root).unwrap()
    }

    fn initialize(&self) -> OfflineInstallStore {
        OfflineInstallStore::initialize(&self.path, self.pin()).unwrap()
    }

    fn open(&self) -> OfflineInstallStore {
        OfflineInstallStore::open(&self.path, self.pin()).unwrap()
    }

    fn object(&self, revision: &Revision) -> PathBuf {
        self.path
            .join("packages")
            .join("objects")
            .join(format!("{}.bmsdev", revision.package_sha256))
    }

    fn id(&self) -> &str {
        &self.fixture.id
    }

    fn rev(&self, number: usize) -> &Revision {
        &self.fixture.revisions[number - 1]
    }
}

impl Drop for TestStore {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.path).unwrap();
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

fn status(store: &OfflineInstallStore) -> Value {
    let value = serde_json::to_value(store.status().unwrap()).unwrap();
    assert_eq!(value["activationAuthorized"], false);
    value
}

#[test]
fn installed_package_needs_separate_consent_and_fresh_verified_target() {
    let fixture = TestStore::new();
    let mut store = fixture.initialize();
    let id = fixture.id();
    let first = fixture.rev(1);
    let rt = runtime();

    // Installation confirmation is a different request schema.
    assert!(serde_json::from_value::<PreviewLeaseRequest>(json!({
        "indexSha256": first.index_sha256, "id": id,
        "packageSha256": first.package_sha256, "confirmed": true,
    }))
    .is_err());
    assert!(rt
        .block_on(store.lease_isolated_preview(first.files(), first.lease(id, true)))
        .is_err());
    rt.block_on(store.install(first.files(), first.install(id)))
        .unwrap();
    let before = status(&store);
    assert!(rt
        .block_on(store.lease_isolated_preview(first.files(), first.lease(id, false)))
        .is_err());
    assert_eq!(status(&store), before);
    let lease = rt
        .block_on(store.lease_isolated_preview(first.files(), first.lease(id, true)))
        .unwrap();
    let package = lease.verified_package().unwrap();
    assert_eq!(package.id(), id);
    assert_eq!(package.version(), "1.0.0");
    assert_eq!(package.sha256(), first.package_sha256);
    assert_eq!(package.bytes(), fs::read(fixture.object(first)).unwrap());
    assert!(bms_sdk::verify_package(package.bytes())
        .unwrap()
        .tab_group_policy()
        .is_some());
    assert!(lease.expires_at() > jiff::Timestamp::now());
    assert!(OfflineInstallStore::open(&fixture.path, fixture.pin()).is_err());
    drop(lease);
    let after = status(&store);
    assert_eq!(
        after["packageStoreRevision"],
        before["packageStoreRevision"]
    );
    assert!(after["trustCacheRevision"].as_u64() > before["trustCacheRevision"].as_u64());
}

#[test]
fn stale_replaced_removed_and_revoked_selections_preserve_installed_floor() {
    let fixture = TestStore::new();
    let mut store = fixture.initialize();
    let id = fixture.id();
    let first = fixture.rev(1);
    let second = fixture.rev(2);
    let rt = runtime();
    rt.block_on(store.install(first.files(), first.install(id)))
        .unwrap();
    assert!(rt
        .block_on(store.lease_isolated_preview(second.files(), first.lease(id, true)))
        .is_err());
    assert!(rt
        .block_on(store.lease_isolated_preview(second.files(), second.lease(id, true)))
        .is_err());
    rt.block_on(store.install(second.files(), second.install(id)))
        .unwrap();
    assert!(rt
        .block_on(store.lease_isolated_preview(second.files(), first.lease(id, true)))
        .is_err());
    drop(
        rt.block_on(store.lease_isolated_preview(second.files(), second.lease(id, true)))
            .unwrap(),
    );
    for number in [3, 4] {
        let revision = fixture.rev(number);
        assert!(rt
            .block_on(store.lease_isolated_preview(revision.files(), revision.lease(id, true)))
            .is_err());
        assert_eq!(status(&store)["entries"][0]["knownRevoked"], true);
    }
    store
        .remove_exact(RemoveRequest {
            id: id.into(),
            package_sha256: second.package_sha256.clone(),
            confirmed: true,
        })
        .unwrap();
    assert!(rt
        .block_on(store.lease_isolated_preview(second.files(), second.lease(id, true)))
        .is_err());
    drop(store);
    let mut store = fixture.open();
    let rollback = fixture.rev(5);
    assert!(rt
        .block_on(store.install(rollback.files(), rollback.install(id)))
        .is_err());
    assert_eq!(status(&store)["entries"], json!([]));
}

#[test]
fn local_tamper_after_admission_refuses_package_handoff() {
    let fixture = TestStore::new();
    let mut store = fixture.initialize();
    let id = fixture.id();
    let first = fixture.rev(1);
    let rt = runtime();
    rt.block_on(store.install(first.files(), first.install(id)))
        .unwrap();
    let lease = rt
        .block_on(store.lease_isolated_preview(first.files(), first.lease(id, true)))
        .unwrap();
    assert!(lease.verified_package().is_ok());
    fs::write(fixture.object(first), b"corrupt").unwrap();
    assert!(lease.verified_package().is_err());
    drop(lease);
    assert!(store.status().is_err());
}

#[cfg(all(windows, feature = "isolated-tab-preview"))]
#[test]
fn selected_signed_fixture_reaches_real_supervisor_and_tamper_blocks_handoff() {
    use bms_catalog_trust::RuntimeTabFixture;
    use std::time::Duration;

    let fixture = TestStore::new();
    let mut store = fixture.initialize();
    let first = fixture.rev(1);
    let rt = runtime();
    rt.block_on(store.install(first.files(), first.install(fixture.id())))
        .unwrap();
    let lease = rt
        .block_on(store.lease_isolated_preview(first.files(), first.lease(fixture.id(), true)))
        .unwrap();

    let root = fixture.path.join("disposable-fixture");
    let profile = root.join("brave-stack-tabs-lab");
    fs::create_dir_all(&profile).unwrap();
    fs::write(profile.join(".brave-stack-tabs-lab"), b"fixture").unwrap();
    for page in ["Alpha.html", "Beta.html", "Gamma.html"] {
        fs::write(root.join(page), b"<html></html>").unwrap();
    }
    let state = fixture.path.join("never-created");
    let host = || RuntimeTabFixture {
        fixture_root: &root,
        brave_version: "1.2.3.4",
        brave_sha256: [0; 32],
        launcher_sha256: [0; 32],
        registry_payload: b"{}",
        registry_signature: &[0; 64],
        trusted_registry_key: [0; 32],
        state_directory: &state,
    };
    // The genuine selected package passes fixture and package-offer checks;
    // the real supervisor then independently rejects the unsigned registry.
    let error = lease
        .verify_runtime_tab_preview(host(), Duration::from_secs(30))
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("signed preview registry rejected"));
    assert!(!state.exists());
    assert!(OfflineInstallStore::open(&fixture.path, fixture.pin()).is_err());

    fs::write(fixture.object(first), b"corrupt").unwrap();
    let error = lease
        .verify_runtime_tab_preview(host(), Duration::from_secs(30))
        .unwrap_err();
    assert!(error.to_string().contains("offline package store refused"));
    assert!(!state.exists());
}

#[test]
fn safe_mode_expired_metadata_and_tampered_target_refuse_lease() {
    let fixture = TestStore::new();
    let mut store = fixture.initialize();
    let id = fixture.id();
    let first = fixture.rev(1);
    let rt = runtime();
    rt.block_on(store.install(first.files(), first.install(id)))
        .unwrap();
    drop(store);
    let mut packages = PreviewManager::open(&fixture.path.join("packages")).unwrap();
    packages.set_safe_mode(true).unwrap();
    drop(packages);
    let mut store = fixture.open();
    assert!(rt
        .block_on(store.lease_isolated_preview(first.files(), first.lease(id, true)))
        .is_err());
    drop(store);
    let mut packages = PreviewManager::open(&fixture.path.join("packages")).unwrap();
    packages.set_safe_mode(false).unwrap();
    drop(packages);
    let mut store = fixture.open();
    let mut files = first.files();
    let (_, package) = files
        .iter_mut()
        .find(|(name, _)| name.starts_with("targets/mods/"))
        .unwrap();
    package[0] ^= 1;
    assert!(rt
        .block_on(store.lease_isolated_preview(files, first.lease(id, true)))
        .is_err());
    let expired = fixture.rev(6);
    assert!(rt
        .block_on(store.lease_isolated_preview(expired.files(), expired.lease(id, true)))
        .is_err());
}
