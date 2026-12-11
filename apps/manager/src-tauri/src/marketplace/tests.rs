use super::*;
use serde_json::{json, Value};

fn fixture() -> Value {
    // Mirrors GET /v1/mods: backend statistics and extra fields do not
    // become installation or compatibility authority in the desktop IPC.
    json!({
        "id": "org.example.sample", "slug": "sample", "name": "Sample layout",
        "summary": "Sample summary", "description": "Tab layout fixture",
        "category": "layout", "tags": ["tabs"], "authors": [],
        "repository_url": "https://github.com/example/sample", "license": "MIT",
        "rating_count": 5, "average_rating": 4.0, "qualified_download_requests": 10,
        "updated_at": "2026-11-27T12:00:00Z", "publisherVerified": true,
        "signed_target": "untrusted", "native_activation_authorized": true
    })
}

fn listing(value: Value) -> Listing {
    serde_json::from_value(value).unwrap()
}

#[test]
fn projection_is_display_only_even_with_forged_trust_fields() {
    let page = project_page(0, vec![listing(fixture())]).unwrap();
    let wire = serde_json::to_value(page).unwrap();
    assert_eq!(wire["listings"][0]["name"], "Sample layout");
    assert_eq!(wire["nextOffset"], Value::Null);
    for field in [
        "publisherVerified",
        "signed_target",
        "native_activation_authorized",
        "qualified_download_requests",
        "average_rating",
    ] {
        assert!(wire["listings"][0].get(field).is_none());
    }
}

#[test]
fn empty_catalog_and_bounded_paging() {
    assert!(project_page(0, vec![]).unwrap().next_offset.is_none());
    let full_page = || {
        (0..PAGE_SIZE)
            .map(|n| {
                let mut value = fixture();
                value["id"] = json!(format!("sample-{n}"));
                listing(value)
            })
            .collect()
    };
    assert_eq!(
        project_page(0, full_page()).unwrap().next_offset,
        Some(PAGE_SIZE)
    );
    assert_eq!(
        project_page(MAX_OFFSET, full_page()).unwrap().next_offset,
        None
    );
    assert!(page_url(MAX_OFFSET + PAGE_SIZE).is_err());
    assert!(page_url(1).is_err());
    let url = page_url(20).unwrap();
    assert_eq!(url.host_str(), Some("bravemodworks.rrmtools.uk"));
    assert_eq!(url.query(), Some("sort=updated&limit=20&offset=20"));
}

#[test]
fn rejects_duplicates_and_untrusted_source_links() {
    assert!(project_page(0, vec![listing(fixture()), listing(fixture())]).is_err());
    for url in [
        "http://github.com/example/sample",
        "https://evil.invalid/example",
        "https://github.com@evil.invalid/repo",
        "https://user@github.com/a/b",
        "https://github.com/a/b?token=secret",
        "https://github.com/a/b#fragment",
    ] {
        let mut value = fixture();
        value["repository_url"] = json!(url);
        assert!(project_page(0, vec![listing(value)]).is_err(), "{url}");
    }
}

#[test]
fn refuses_bad_version_disabled_catalogue_and_oversize_payload() {
    for value in [
        json!({"api_version": 2, "catalogue": true}),
        json!({"api_version": 1, "catalogue": false}),
    ] {
        assert_eq!(
            check_features(serde_json::from_value(value).unwrap()),
            Err(MarketplaceError::Unsupported)
        );
    }
    let mut body = vec![0; MAX_JSON - 1];
    assert_eq!(
        append_bounded(&mut body, &[1, 2]),
        Err(MarketplaceError::InvalidResponse)
    );
    assert_eq!(body.len(), MAX_JSON - 1);
    append_bounded(&mut body, &[1]).unwrap();
}

#[test]
fn distribution_status_requires_both_flags_and_carries_no_authority() {
    for (downloads, registry, advertised) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
        (false, false, false),
    ] {
        let flags = json!({
            "api_version": 1, "catalogue": true, "downloads": downloads,
            "registry_publication": registry, "native_activation_authorized": true
        });
        let status = check_features(serde_json::from_value(flags).unwrap()).unwrap();
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            json!({"distributionAdvertised": advertised, "downloadsAdvertised": downloads})
        );
    }
}

#[test]
fn details_require_a_canonical_id_and_the_matching_response() {
    for id in ["", "..", "a/b", "a?b", "a%b", "a#b", "A"] {
        assert_eq!(listing_url(id), Err(MarketplaceError::InvalidListing));
    }
    let id = "org.example.sample";
    let url = listing_url(id).unwrap();
    assert_eq!(
        url.as_str(),
        "https://bravemodworks.rrmtools.uk/v1/mods/org.example.sample"
    );
    assert!(project_listing(id, listing(fixture())).is_ok());
    assert_eq!(
        project_listing("wrong.id", listing(fixture())).unwrap_err(),
        MarketplaceError::InvalidResponse
    );
}

#[test]
fn release_history_projects_only_version_and_plain_text() {
    let release = json!({
        "version": "1.0.0", "changelog": "First release",
        "verified_builds": ["1.0.0"], "signed_target": "example", "media": ["/media/test.webp"]
    });
    let notes = project_releases(serde_json::from_value(json!([release])).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(notes).unwrap(),
        json!([{"version": "1.0.0", "changelog": "First release"}])
    );
    let invalid = ReleaseNote {
        id: None,
        version: "1.0.0".into(),
        channel: None,
        changelog: Some("bad\0text".into()),
        sha256: None,
        byte_length: None,
        capabilities: Vec::new(),
        verified_builds: Vec::new(),
    };
    assert_eq!(
        project_releases(vec![invalid]).unwrap_err(),
        MarketplaceError::InvalidResponse
    );
}

#[test]
fn release_metadata_icon_paths_and_install_prompt_validate() {
    let sha = "a".repeat(64);
    assert_eq!(
        parse_icon_path(&format!("/media/{sha}.png")),
        Some((sha.as_str(), "png"))
    );
    for bad in [
        "/media/../escape.png",
        "/media/short.png",
        "/media/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.svg",
    ] {
        assert!(parse_icon_path(bad).is_none(), "{bad}");
    }
    assert!(valid_image_magic(b"\x89PNG\r\n\x1a\n...", "png"));
    assert!(!valid_image_magic(b"not png", "png"));
    assert_eq!(encode_base64(b"Man"), "TWFu");
    assert_eq!(encode_base64(b"Ma"), "TWE=");
    assert!(valid_uuid(&random_uuid_v4()));

    let release = json!({
        "id": "a5c6d4e0-7c4d-4f63-9c9a-31b5e9c01201",
        "version": "0.2.0",
        "channel": "beta",
        "changelog": "Beta 1",
        "sha256": sha,
        "byte_length": 4679,
        "capabilities": ["ui.layout.tabs", "ui.layout.rows"],
        "verified_builds": [{"brave": "159.1.101.63", "platform": "windows-x64"}]
    });
    let parsed = project_releases(serde_json::from_value(json!([release])).unwrap()).unwrap();
    assert_eq!(parsed[0].byte_length, Some(4679));
    assert_eq!(parsed[0].verified_builds.len(), 1);

    for updating in [false, true] {
        let prompt = install_prompt(
            "Stack Tabs",
            "github.repository.r1477317975",
            "0.2.0",
            &sha,
            &["ui.layout.tabs".into()],
            updating,
        );
        crate::prompt::assert_keys_in_catalogs(&prompt);
    }
}

#[test]
fn rejects_control_characters_oversized_fields_and_malformed_json() {
    for (key, value) in [
        ("name", json!("bad\u{0000}name")),
        ("summary", json!("x".repeat(501))),
        ("description", json!("x".repeat(16_001))),
        ("tags", json!(vec!["tag"; 33])),
        ("authors", json!([{"name": ""}])),
        ("id", json!("../../unsafe")),
    ] {
        let mut item = fixture();
        item[key] = value;
        assert!(project_page(0, vec![listing(item)]).is_err(), "{key}");
    }
    assert!(serde_json::from_str::<Vec<Listing>>("<html>not API data</html>").is_err());
    assert!(serde_json::from_value::<Listing>(json!({"id": "sample"})).is_err());
}
