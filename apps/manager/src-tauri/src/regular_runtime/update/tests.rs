use super::*;
use serde_json::{json, Value};

const BUILD: &str = "158.1.100.62";

fn release_json(tag: &str) -> Value {
    let assets = [MANIFEST, BINARIES[0], BINARIES[1], BINARIES[2]].map(|name| json!({
        "name": name,
        "state": "uploaded",
        "size": 12,
        "digest": format!("sha256:{}", "a".repeat(64)),
        "browser_download_url": format!("https://github.com/BraveModworks/brave-mod-shop/releases/download/{tag}/{name}"),
    }));
    json!({"tag_name": tag, "draft": false, "prerelease": true, "assets": assets})
}

fn parse(value: Value) -> Release {
    serde_json::from_value(value).unwrap()
}

#[test]
fn runtime_selection_matches_exact_build_and_largest_revision() {
    let releases = [
        parse(release_json("runtime-v1-brave-158.1.100.62-r10")),
        parse(release_json("runtime-v1-brave-158.1.100.63-r999")),
        parse(release_json("runtime-v1-brave-158.1.100.62-r2")),
        parse(release_json("runtime-v2-brave-158.1.100.62-r99")),
        parse(release_json("runtime-v1-brave-158.1.100.62-r099")),
        parse(release_json("v0.2.4-sdk-preview.1")),
    ];
    assert_eq!(release_for(BUILD, &releases).unwrap().unwrap().revision, 10);
    assert!(release_for("158.1.100.64", &releases).unwrap().is_none());
}

#[test]
fn draft_duplicate_too_large_or_untrusted_assets_never_form_a_candidate() {
    let tag = "runtime-v1-brave-158.1.100.62-r1";
    let mut draft = release_json(tag);
    draft["draft"] = json!(true);
    assert!(release_for(BUILD, &[parse(draft)]).unwrap().is_none());

    let mut duplicate = release_json(tag);
    let assets = duplicate["assets"].as_array_mut().unwrap();
    assets.push(assets[0].clone());
    assert!(release_for(BUILD, &[parse(duplicate)]).is_err());

    let mut oversized = release_json(tag);
    oversized["assets"][0]["size"] = json!(assets::MAX_MANIFEST + 1);
    assert!(release_for(BUILD, &[parse(oversized)]).is_err());

    let mut untrusted = release_json(tag);
    untrusted["assets"][1]["browser_download_url"] = json!("https://example.test/asset.exe");
    assert!(release_for(BUILD, &[parse(untrusted)]).is_err());
}

#[test]
fn cache_reuses_only_verified_bytes_and_refuses_rollback_or_same_version_replacement() {
    let directory = tempfile::tempdir().unwrap();
    let cache = cache::Cache::new(directory.path().join("app"), BUILD).unwrap();
    let tag = "runtime-v1-brave-158.1.100.62-r3";
    let mut metadata = release_json(tag);
    let bytes = b"MZ native fixture".to_vec();
    for asset in metadata["assets"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .skip(1)
    {
        asset["size"] = json!(bytes.len());
        asset["digest"] = json!(format!("sha256:{}", assets::sha256(&bytes)));
    }
    let candidate = release_for(BUILD, &[parse(metadata)]).unwrap().unwrap();
    let digest = assets::sha256(&bytes);
    let manifest = json!({
        "version": BUILD, "brave_sha256": digest, "chrome_sha256": digest,
        "controller_sha256": digest, "launcher_sha256": digest, "adapter_sha256": digest,
    });
    let manifest = serde_json::to_vec(&manifest).unwrap();
    let pins = assets::parse_pins(&manifest).unwrap();
    assert!(assets::Runtime::downloaded(
        pins.clone(),
        3,
        [bytes.clone(), b"MZ tampered".to_vec(), bytes.clone()]
    )
    .is_err());
    let runtime =
        assets::Runtime::downloaded(pins, 3, [bytes.clone(), bytes.clone(), bytes.clone()])
            .unwrap();
    assert!(cache.read_asset(BINARIES[0], &candidate.files[0]).is_none());
    cache.commit(&runtime, &candidate).unwrap();
    assert_eq!(
        cache.read_asset(BINARIES[0], &candidate.files[0]),
        Some(bytes)
    );
    assert!(cache.accept(2, &candidate.manifest.sha256).is_err());
    assert!(cache.accept(3, &"b".repeat(64)).is_err());
    assert!(cache.accept(3, &candidate.manifest.sha256).is_ok());
    assert!(cache.accept(4, &"b".repeat(64)).is_ok());
}
