use super::*;
use serde_json::{json, Value};

const BUILD: &str = "158.1.100.62";

fn release_json(tag: &str) -> Value {
    let names: Vec<_> = [MANIFEST].into_iter().chain(BINARIES).collect();
    let assets: Vec<_> = names.into_iter().map(|name| json!({
        "name": name,
        "state": "uploaded",
        "size": 12,
        "digest": format!("sha256:{}", "a".repeat(64)),
        "browser_download_url": format!("https://github.com/BraveModworks/brave-mod-shop/releases/download/{tag}/{name}"),
    })).collect();
    json!({"tag_name": tag, "draft": false, "prerelease": true, "assets": assets})
}

fn tag(suffix: &str) -> String {
    format!("{RELEASE}{suffix}")
}

fn parse(value: Value) -> Release {
    serde_json::from_value(value).unwrap()
}

#[test]
fn runtime_selection_matches_exact_build_and_largest_revision() {
    let releases = [
        parse(release_json(&tag("158.1.100.62-r10"))),
        parse(release_json(&tag("158.1.100.63-r999"))),
        parse(release_json(&tag("158.1.100.62-r2"))),
        parse(release_json("runtime-v2-brave-158.1.100.62-r99")),
        parse(release_json(&tag("158.1.100.62-r099"))),
        parse(release_json("v0.2.4-sdk-preview.1")),
    ];
    assert_eq!(release_for(BUILD, &releases).unwrap().unwrap().revision, 10);
    assert!(release_for("158.1.100.64", &releases).unwrap().is_none());
}

#[test]
fn draft_duplicate_too_large_or_untrusted_assets_never_form_a_candidate() {
    let tag = &tag("158.1.100.62-r1");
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

#[cfg(windows)]
#[test]
fn cache_reuses_only_verified_bytes_and_refuses_rollback_or_same_version_replacement() {
    let directory = tempfile::tempdir().unwrap();
    let cache = cache::Cache::new(directory.path().join("app"), BUILD).unwrap();
    let tag = &tag("158.1.100.62-r3");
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
    let mut candidate = release_for(BUILD, &[parse(metadata)]).unwrap().unwrap();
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
        compatibility::Features::legacy(compatibility::Trust::Github),
        [bytes.clone(), b"MZ tampered".to_vec(), bytes.clone()].map(Cow::Owned),
    )
    .is_err());
    let runtime = assets::Runtime::downloaded(
        pins,
        3,
        compatibility::Features::legacy(compatibility::Trust::Github),
        [bytes.clone(), bytes.clone(), bytes.clone()].map(Cow::Owned),
    )
    .unwrap();
    assert!(cache.read_asset(BINARIES[0], &candidate.files[0]).is_none());
    cache.commit(&runtime, &candidate).unwrap();
    assert_eq!(
        cache.read_asset(BINARIES[0], &candidate.files[0]),
        Some(Cow::Owned(bytes.clone()))
    );
    let other_build = cache::Cache::new(directory.path().join("app"), "159.1.101.63").unwrap();
    assert_eq!(
        other_build.read_asset(BINARIES[0], &candidate.files[0]),
        Some(Cow::Owned(bytes.clone()))
    );
    let digest = assets::decode_digest(&candidate.files[0].sha256).unwrap();
    assert_eq!(other_build.delta_base(&digest), Some(Cow::Owned(bytes)));
    assert!(cache.accept(&candidate).is_ok());
    candidate.revision = 2;
    assert!(cache.accept(&candidate).is_err());
    candidate.revision = 3;
    candidate.manifest.sha256 = "b".repeat(64);
    assert!(cache.accept(&candidate).is_err());
    candidate.revision = 4;
    assert!(cache.accept(&candidate).is_ok());
}

#[test]
fn a_runtime_cached_before_the_v2_report_stays_usable_after_a_manager_update() {
    let directory = tempfile::tempdir().unwrap();
    let cache = cache::Cache::new(directory.path().join("app"), BUILD).unwrap();
    let tag = &tag("158.1.100.62-r2");
    let release = |names: &[&str]| {
        let mut release = release_json(tag);
        let assets = release["assets"].as_array_mut().unwrap();
        for name in names {
            let mut asset = assets[0].clone();
            asset["name"] = json!(name);
            asset["browser_download_url"] = json!(format!(
                "https://github.com/BraveModworks/brave-mod-shop/releases/download/{tag}/{name}"
            ));
            assets.push(asset);
        }
        release_for(BUILD, &[parse(release)]).unwrap().unwrap()
    };
    let old = release(&[compatibility::SIDECAR]);
    assert!(old.compatibility_v2.is_none());
    // What 0.3.0 wrote after it applied this runtime.
    std::fs::write(
        directory
            .path()
            .join("app/regular-runtime-cache")
            .join(BUILD)
            .join("verified.json"),
        serde_json::to_vec(&json!({
            "revision": 2,
            "sha256": old.manifest.sha256,
            "compatibility_sha256": old.compatibility.as_ref().unwrap().sha256,
        }))
        .unwrap(),
    )
    .unwrap();
    let new = release(&[compatibility::SIDECAR, compatibility::SIDECAR_V2]);
    assert!(new.compatibility_v2.is_some());
    assert!(cache.accept(&new).is_ok());
}

#[cfg(windows)]
#[test]
fn the_network_check_reacts_to_transitions_but_throttles_and_retries() {
    use super::super::install::{observe_in, Installation};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    std::fs::create_dir(dir.join(BUILD)).unwrap();
    std::fs::write(dir.join("brave.exe"), b"MZ test").unwrap();
    let image = dir.join(BUILD).join("chrome.dll");
    let observe = || {
        let Installation::Present(build) =
            observe_in(dir, &Installation::Checking, |_| Some(BUILD.into()))
        else {
            panic!("expected installed fixture");
        };
        Some(build)
    };
    let now = Instant::now();
    let mut schedule = Schedule::default();
    assert!(!schedule.due(None, now));
    std::fs::write(&image, b"MZ image").unwrap();
    assert!(!schedule.due(observe(), now));
    assert!(schedule.due(observe(), now + LOCAL_INTERVAL));
    let now = now + LOCAL_INTERVAL;
    schedule.started(now);
    schedule.finished(Ok(()));
    assert!(!schedule.due(observe(), now + MIN_NETWORK_INTERVAL));
    assert!(schedule.due(observe(), now + INTERVAL));
    let now = now + INTERVAL;
    schedule.started(now);
    std::fs::write(&image, b"MZ replacement").unwrap();
    assert!(!schedule.due(observe(), now + LOCAL_INTERVAL));
    schedule.finished(Ok(()));
    assert!(!schedule.due(observe(), now + LOCAL_INTERVAL * 2));
    assert!(schedule.due(observe(), now + MIN_NETWORK_INTERVAL));
    let now = now + MIN_NETWORK_INTERVAL;
    schedule.started(now);
    schedule.finished(Err("offline".into()));
    assert!(!schedule.due(observe(), now + MIN_NETWORK_INTERVAL));
    assert!(schedule.due(observe(), now + RETRY_INTERVAL));
}

#[cfg(windows)]
#[test]
fn broken_delta_falls_back_to_missing_full_assets_only() {
    let root = tempfile::tempdir().unwrap();
    let cache = cache::Cache::new(root.path().join("app"), BUILD).unwrap();
    let mut candidate = release_for(BUILD, &[parse(release_json(&tag("158.1.100.62-r4")))])
        .unwrap()
        .unwrap();
    let targets = [
        b"MZ host".to_vec(),
        b"MZ launcher".to_vec(),
        b"MZ adapter".to_vec(),
    ];
    for (asset, file) in candidate.files.iter_mut().zip(&targets) {
        asset.sha256 = assets::sha256(file);
        asset.size = file.len();
    }
    candidate.delta = Some(VerifiedAsset {
        url: delta::NAME.into(),
        size: 2,
        sha256: assets::sha256(b"xx"),
    });
    let objects = root.path().join("app/regular-runtime-cache/objects");
    std::fs::write(objects.join(&candidate.files[0].sha256), &targets[0]).unwrap();
    std::fs::write(objects.join(&candidate.files[1].sha256), b"corrupt").unwrap();
    for unavailable in [false, true] {
        let calls = std::cell::RefCell::new(Vec::new());
        let fetch = async |asset: &VerifiedAsset| {
            calls.borrow_mut().push(asset.url.clone());
            if asset.url == delta::NAME {
                return if unavailable {
                    Err("offline".into())
                } else {
                    Ok(b"xx".to_vec())
                };
            }
            let index = candidate
                .files
                .iter()
                .position(|file| file.url == asset.url)
                .unwrap();
            Ok(targets[index].clone())
        };
        let files =
            tauri::async_runtime::block_on(download_files(&cache, &candidate, fetch)).unwrap();
        assert_eq!(files.map(Cow::into_owned), targets);
        assert_eq!(
            calls.into_inner(),
            [
                delta::NAME,
                &candidate.files[1].url,
                &candidate.files[2].url
            ]
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_linux_runtime_is_cached_verified_and_never_mixed_with_a_windows_one() {
    let directory = tempfile::tempdir().unwrap();
    let cache = cache::Cache::new(directory.path().join("app"), BUILD).unwrap();
    let windows = release_json("runtime-v1-brave-158.1.100.62-r9");
    let mut metadata = release_json(&tag("158.1.100.62-r3"));
    let bytes = b"\x7fELF adapter".to_vec();
    let digest = assets::sha256(&bytes);
    metadata["assets"][1]["size"] = json!(bytes.len());
    metadata["assets"][1]["digest"] = json!(format!("sha256:{digest}"));
    let mut candidate = release_for(BUILD, &[parse(windows), parse(metadata)])
        .unwrap()
        .unwrap();
    assert_eq!(candidate.revision, 3);
    let manifest = |build_id: &str| {
        let value = json!({"version": BUILD, "build_id": build_id, "adapter_sha256": digest});
        assets::parse_pins(&serde_json::to_vec(&value).unwrap())
    };
    for invalid in ["", "47518E174E71FB41D63DF8013DBE192EE96E93B7", "47518e17"] {
        assert!(manifest(invalid).is_err());
    }
    let pins = manifest("47518e174e71fb41d63df8013dbe192ee96e93b7").unwrap();
    let features = compatibility::Features::embedded;
    let runtime = |bytes: &[u8]| {
        assets::Runtime::downloaded(pins.clone(), 3, features(), [Cow::Owned(bytes.to_vec())])
    };
    assert!(runtime(b"\x7fELF tampered").is_err());
    cache.commit(&runtime(&bytes).unwrap(), &candidate).unwrap();
    assert_eq!(
        cache.read_asset(BINARIES[0], &candidate.files[0]),
        Some(Cow::Owned(bytes))
    );
    assert!(cache.accept(&candidate).is_ok());
    candidate.revision = 2;
    assert!(cache.accept(&candidate).is_err());
}
