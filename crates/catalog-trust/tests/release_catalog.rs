use bms_catalog_trust::{
    CatalogSignature, OfflineInstallStore, OfflineVerifier, ReleaseInstallStore, ReleaseRoot,
    ReleaseVerifier,
};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::PathBuf};
use uuid::Uuid;

#[derive(Deserialize)]
struct Fixture {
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
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("release-catalog-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/release_catalog.json")).unwrap()
}

fn pin(fixture: &Fixture) -> Vec<u8> {
    hex::decode(&fixture.root).unwrap()
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn root(fixture: &Fixture) -> ReleaseRoot {
    let bytes = pin(fixture);
    ReleaseRoot::from_independent_pin(bytes.clone(), &sha(&bytes)).unwrap()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

#[test]
fn release_root_requires_independent_pin_and_separate_threshold_keys() {
    let fixture = fixture();
    let bytes = pin(&fixture);
    assert!(ReleaseRoot::from_independent_pin(bytes.clone(), &"0".repeat(64)).is_err());
    let mut parsed: Value = serde_json::from_slice(&bytes).unwrap();
    parsed["signed"]["roles"]["targets"]["threshold"] = 1.into();
    let weak = serde_json::to_vec(&parsed).unwrap();
    assert!(ReleaseRoot::from_independent_pin(weak.clone(), &sha(&weak)).is_err());
    let mut parsed: Value = serde_json::from_slice(&bytes).unwrap();
    let root_id = parsed["signed"]["roles"]["root"]["keyids"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let timestamp_id = parsed["signed"]["roles"]["timestamp"]["keyids"][0]
        .as_str()
        .unwrap()
        .to_owned();
    parsed["signed"]["keys"][&timestamp_id] = parsed["signed"]["keys"][&root_id].clone();
    let shared = serde_json::to_vec(&parsed).unwrap();
    assert!(ReleaseRoot::from_independent_pin(shared.clone(), &sha(&shared)).is_err());
    let test: Value = serde_json::from_str(include_str!("fixtures/preview_lease.json")).unwrap();
    let test_root = hex::decode(test["root"].as_str().unwrap()).unwrap();
    assert!(ReleaseRoot::from_independent_pin(test_root.clone(), &sha(&test_root)).is_err());
}

#[test]
fn release_catalog_is_typed_and_test_envelopes_cannot_cross_profiles() {
    let f = fixture();
    let dir = Scratch::new();
    let mut verifier = ReleaseVerifier::initialize(&dir.0, root(&f)).unwrap();
    let rt = runtime();
    let (policy, release) = rt
        .block_on(verifier.verify_complete_release_catalog(f.revisions[0].files()))
        .unwrap()
        .into_parts();
    let release = release.unwrap();
    assert_eq!(release.revision(), 1);
    assert_eq!(release.index_sha256(), f.revisions[0].index_sha256);
    assert_eq!(release.cache_instance_id(), policy.cache_instance_id());
    let entry = &release.entries()[0];
    assert_eq!(entry.listing().id, f.id);
    assert_eq!(
        entry.listing().review.review_evidence_sha256.as_deref(),
        Some(sha(b"Synthetic release review fixture").as_str())
    );
    assert_eq!(sha(entry.bytes()), f.revisions[0].package_sha256);
    let (_, test) = rt
        .block_on(verifier.verify_complete_release_catalog(f.revisions[4].files()))
        .unwrap()
        .into_parts();
    assert!(test.is_err());

    let dir = Scratch::new();
    let mut test = OfflineVerifier::initialize(&dir.0, pin(&f)).unwrap();
    let (_, result) = rt
        .block_on(test.verify_complete_test_catalog(f.revisions[0].files()))
        .unwrap()
        .into_parts();
    assert!(result.is_err());
}

#[test]
fn signed_release_rejects_legacy_and_mismatched_repository_ids() {
    let f = fixture();
    let rt = runtime();
    for index in [7, 8] {
        let dir = Scratch::new();
        let mut verifier = ReleaseVerifier::initialize(&dir.0, root(&f)).unwrap();
        let (_, catalog) = rt
            .block_on(verifier.verify_complete_release_catalog(f.revisions[index].files()))
            .unwrap()
            .into_parts();
        assert!(catalog.is_err());
    }
}

#[test]
fn weak_rotations_and_reused_publisher_keys_are_refused() {
    let f = fixture();
    let rt = runtime();
    for index in [5, 6] {
        let dir = Scratch::new();
        let mut verifier = ReleaseVerifier::initialize(&dir.0, root(&f)).unwrap();
        assert!(rt
            .block_on(verifier.verify_complete_release_catalog(f.revisions[index].files()))
            .is_err());
    }
}

#[test]
fn release_install_requires_exact_consent_and_preserves_revocation_floor() {
    let f = fixture();
    let dir = Scratch::new();
    let rt = runtime();
    let mut store = ReleaseInstallStore::initialize(&dir.0, root(&f)).unwrap();
    let first = &f.revisions[0];
    let second = &f.revisions[1];
    let review = |store: &mut ReleaseInstallStore, revision: &Revision| {
        rt.block_on(store.review_install(
            revision.files(),
            revision.index_sha256.clone(),
            f.id.clone(),
            revision.package_sha256.clone(),
        ))
        .unwrap()
    };
    let view = rt.block_on(store.refresh_catalog(first.files())).unwrap();
    assert!(matches!(
        view.snapshot.unwrap().signature,
        CatalogSignature::AuthenticatedReleaseIndex
    ));
    let consent = review(&mut store, first);
    assert!(rt
        .block_on(store.install_reviewed(first.files(), consent, false))
        .is_err());
    let consent = review(&mut store, first);
    assert!(rt
        .block_on(store.install_reviewed(second.files(), consent, true))
        .is_err());
    let consent = review(&mut store, second);
    rt.block_on(store.install_reviewed(second.files(), consent, true))
        .unwrap();
    let status = serde_json::to_value(store.status().unwrap()).unwrap();
    assert_eq!(status["entries"][0]["sha256"], second.package_sha256);
    assert_eq!(status["activationAuthorized"], false);
    let _ = rt
        .block_on(store.refresh_catalog(f.revisions[2].files()))
        .unwrap();
    let status = serde_json::to_value(store.status().unwrap()).unwrap();
    assert_eq!(status["entries"][0]["knownRevoked"], true);
    drop(store);
    assert!(OfflineInstallStore::open(&dir.0, pin(&f)).is_err());
    let mut store = ReleaseInstallStore::open(&dir.0, root(&f)).unwrap();
    let removal = store.review_removal(&f.id, &second.package_sha256).unwrap();
    store.remove_reviewed(removal, true).unwrap();
    for number in [0, 3] {
        let rev = &f.revisions[number];
        assert!(rt
            .block_on(store.review_install(
                rev.files(),
                rev.index_sha256.clone(),
                f.id.clone(),
                rev.package_sha256.clone()
            ))
            .is_err());
    }
}

#[test]
fn release_store_cannot_open_an_existing_test_store_with_the_same_root() {
    let f = fixture();
    let dir = Scratch::new();
    drop(OfflineInstallStore::initialize(&dir.0, pin(&f)).unwrap());
    assert!(ReleaseInstallStore::open(&dir.0, root(&f)).is_err());
}

#[test]
fn raw_verifier_caches_are_also_purpose_bound() {
    let f = fixture();
    let test_dir = Scratch::new();
    drop(OfflineVerifier::initialize(&test_dir.0, pin(&f)).unwrap());
    assert!(ReleaseVerifier::open(&test_dir.0, root(&f)).is_err());

    let release_dir = Scratch::new();
    drop(ReleaseVerifier::initialize(&release_dir.0, root(&f)).unwrap());
    assert!(OfflineVerifier::open(&release_dir.0, pin(&f)).is_err());
    assert!(ReleaseVerifier::open(&release_dir.0, root(&f)).is_ok());
}
