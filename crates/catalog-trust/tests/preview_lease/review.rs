use super::*;

fn review(
    rt: &tokio::runtime::Runtime,
    store: &mut OfflineInstallStore,
    revision: &Revision,
    id: &str,
) -> bms_catalog_trust::InstallReview {
    rt.block_on(store.review_install(
        revision.files(),
        revision.index_sha256.clone(),
        id.into(),
        revision.package_sha256.clone(),
    ))
    .unwrap()
}

#[test]
fn native_review_checks_exact_package_and_requires_consent() {
    let fixture = TestStore::new();
    let mut store = fixture.initialize();
    let rt = runtime();
    let first = fixture.rev(1);
    let id = fixture.id();
    let consent = review(&rt, &mut store, first, id);
    assert_eq!(consent.index_sha256(), first.index_sha256);
    assert_eq!(consent.package().id, id);
    assert_eq!(consent.package().version, "1.0.0");
    assert_eq!(consent.package().package_sha256, first.package_sha256);
    assert!(consent
        .package()
        .capabilities
        .contains(&"ui.tab-groups".into()));
    assert!(rt
        .block_on(store.install_reviewed(first.files(), consent, false))
        .is_err());
    assert_eq!(status(&store)["entries"], json!([]));

    let consent = review(&rt, &mut store, first, id);
    rt.block_on(store.install_reviewed(first.files(), consent, true))
        .unwrap();
    assert_eq!(status(&store)["entries"][0]["sha256"], first.package_sha256);
    assert!(store.review_removal(id, &"0".repeat(64)).is_err());
    let remove = store.review_removal(id, &first.package_sha256).unwrap();
    assert_eq!(remove.package().version, "1.0.0");
    assert!(remove
        .package()
        .capabilities
        .contains(&"ui.tab-groups".into()));
    assert!(store.remove_reviewed(remove, false).is_err());
    assert_eq!(status(&store)["entries"][0]["sha256"], first.package_sha256);
    let remove = store.review_removal(id, &first.package_sha256).unwrap();
    store.remove_reviewed(remove, true).unwrap();
    assert_eq!(status(&store)["entries"], json!([]));
}

#[test]
fn native_install_consent_rejects_stale_store_or_changed_catalog() {
    let fixture = TestStore::new();
    let mut store = fixture.initialize();
    let rt = runtime();
    let first = fixture.rev(1);
    let second = fixture.rev(2);
    let id = fixture.id();
    let consent = review(&rt, &mut store, first, id);
    rt.block_on(store.refresh_catalog(first.files())).unwrap();
    assert!(rt
        .block_on(store.install_reviewed(first.files(), consent, true))
        .is_err());
    let consent = review(&rt, &mut store, first, id);
    assert!(rt
        .block_on(store.install_reviewed(second.files(), consent, true))
        .is_err());
    assert_eq!(status(&store)["entries"], json!([]));
    let consent = review(&rt, &mut store, second, id);
    rt.block_on(store.install_reviewed(second.files(), consent, true))
        .unwrap();
    assert_eq!(
        status(&store)["entries"][0]["sha256"],
        second.package_sha256
    );
}

#[test]
fn native_consent_cannot_be_replayed_after_reopening_the_store() {
    let fixture = TestStore::new();
    let mut store = fixture.initialize();
    let rt = runtime();
    let first = fixture.rev(1);
    let id = fixture.id();
    let consent = review(&rt, &mut store, first, id);
    drop(store);
    let mut store = fixture.open();
    assert!(rt
        .block_on(store.install_reviewed(first.files(), consent, true))
        .is_err());
    assert_eq!(status(&store)["entries"], json!([]));
}

#[test]
fn native_review_revocations_are_sticky_and_removal_keeps_floor() {
    let fixture = TestStore::new();
    let mut store = fixture.initialize();
    let rt = runtime();
    let second = fixture.rev(2);
    let revoked = fixture.rev(3);
    let id = fixture.id();
    let consent = review(&rt, &mut store, second, id);
    rt.block_on(store.install_reviewed(second.files(), consent, true))
        .unwrap();
    let consent = review(&rt, &mut store, second, id);
    let removal = store.review_removal(id, &second.package_sha256).unwrap();
    assert!(rt
        .block_on(store.install_reviewed(revoked.files(), consent, true))
        .is_err());
    assert_eq!(status(&store)["entries"][0]["knownRevoked"], true);
    assert!(store.remove_reviewed(removal, true).is_err());
    let removal = store.review_removal(id, &second.package_sha256).unwrap();
    store.remove_reviewed(removal, true).unwrap();
    drop(store);

    let mut wrong_pin = fixture.pin();
    wrong_pin.push(b'\n');
    assert!(OfflineInstallStore::open(&fixture.path, wrong_pin).is_err());
    let mut store = fixture.open();
    for number in [4, 5] {
        let revision = fixture.rev(number);
        assert!(rt
            .block_on(store.review_install(
                revision.files(),
                revision.index_sha256.clone(),
                id.into(),
                revision.package_sha256.clone()
            ))
            .is_err());
    }
    assert_eq!(status(&store)["entries"], json!([]));
}
