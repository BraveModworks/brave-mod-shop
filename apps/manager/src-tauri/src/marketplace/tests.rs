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
