//! Installation-critical review fields. Listing content is never rendered.
use super::{string, MAX_BUNDLE};
use crate::{digest, refuse, release_profile::Profile, valid_digest, Result};
use serde::Deserialize;
use serde_json::{json, Value};

const TAB_GROUP_CAPABILITIES: [&str; 3] = ["ui.layout.rows", "ui.layout.tabs", "ui.tab-groups"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    preview: Value,
    review: Review,
    package_target: String,
    verified_brave_builds: Vec<Value>,
    activation_authorized: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Preview {
    schema_version: u32,
    kind: String,
    pub(crate) manifest: Value,
    pub(crate) listing: Value,
    pub(crate) artifact: Artifact,
    pub(crate) files: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Artifact {
    name: String,
    pub(crate) format: String,
    pub(super) bytes: u64,
    pub(super) sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Review {
    schema_version: u32,
    kind: String,
    repository: String,
    repository_id: u64,
    publisher_id: u64,
    commit: String,
    release_id: u64,
    asset_id: u64,
    package_sha256: String,
    listing_sha256: String,
    preview_sha256: String,
    approved_capabilities: Vec<String>,
    license_reviewed: bool,
    source_reviewed: bool,
    decision: String,
    #[serde(default, deserialize_with = "present_digest")]
    review_evidence_sha256: Option<String>,
}

fn present_digest<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

fn canonical_digest(value: &Value) -> Result<String> {
    let mut value = value.clone();
    value.sort_all_objects();
    let bytes = serde_json::to_vec(&value).map_err(|_| refuse("invalid canonical review data"))?;
    Ok(digest(&bytes))
}

fn require_review(entry: &Entry, preview: &Preview, profile: Profile) -> Result<()> {
    let r = &entry.review;
    let safe_number = |n| (1..=9_007_199_254_740_991).contains(&n);
    let repository = string(&preview.listing, "repository")?;
    let package_id = string(&preview.manifest, "id")?;
    // The test profile retains its historical synthetic fixtures. A release
    // review must bind the package to the independently verified repository.
    if matches!(profile, Profile::Release) && !package_id.starts_with("github.repository.") {
        return Err(refuse(
            "release catalog requires GitHub repository identity",
        ));
    }
    let capabilities = preview.manifest["capabilities"]
        .as_array()
        .ok_or_else(|| refuse("invalid manifest capabilities"))?;
    let approved = r
        .approved_capabilities
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let mut manifest_caps = capabilities
        .iter()
        .map(|v| {
            v.as_str()
                .ok_or_else(|| refuse("invalid manifest capability"))
        })
        .collect::<Result<Vec<_>>>()?;
    manifest_caps.sort_unstable();
    if r.schema_version != 1
        || !match profile {
            Profile::Test => r.decision == "accept-test-only" && r.review_evidence_sha256.is_none(),
            Profile::Release => {
                r.decision == "accept-release"
                    && r.review_evidence_sha256.as_deref().is_some_and(|digest| {
                        valid_digest(digest) && !digest.bytes().all(|b| b == b'0')
                    })
            }
        }
        || !r.license_reviewed
        || !r.source_reviewed
        || r.repository != repository
        || !bms_sdk::github_repository::matches_repository_id(package_id, r.repository_id)
        || repository.is_empty()
        || repository.len() > 141
        || ![r.repository_id, r.publisher_id, r.release_id, r.asset_id]
            .into_iter()
            .all(safe_number)
        || r.commit.len() != 40
        || !r
            .commit
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || r.commit.bytes().all(|b| b == b'0')
        || r.package_sha256 != preview.artifact.sha256
        || r.listing_sha256 != canonical_digest(&preview.listing)?
        || r.preview_sha256 != canonical_digest(&entry.preview)?
        || approved != manifest_caps
    {
        return Err(refuse("selected entry review binding refused"));
    }
    Ok(())
}

fn require_format(preview: &Preview, review: &Review, profile: Profile) -> Result<()> {
    let m = &preview.manifest;
    let a = &preview.artifact;
    let (path, slot, review_kind, caps) = match a.format.as_str() {
        "BMSDEV01" => (
            "layout.json",
            "tab-strip",
            match profile {
                Profile::Test => "synthetic-catalog-review",
                Profile::Release => "release-catalog-review",
            },
            if m.get("settingsSchema").is_some() {
                vec!["settings.local", "ui.layout.tabs"]
            } else if review.approved_capabilities == TAB_GROUP_CAPABILITIES {
                TAB_GROUP_CAPABILITIES.to_vec()
            } else {
                vec!["ui.layout.tabs"]
            },
        ),
        "BMSDEV02" => (
            "file-chooser.json",
            "file-chooser",
            match profile {
                Profile::Test => "synthetic-host-chooser-review",
                Profile::Release => "release-host-chooser-review",
            },
            vec!["ui.file-chooser"],
        ),
        _ => return Err(refuse("unsupported selected catalog package format")),
    };
    if preview.schema_version != 1
        || preview.kind != "unsigned-developer-preview"
        || m["schemaVersion"] != 1
        || m["entry"] != json!({"kind":"declarative","path":path})
        || m["slots"] != json!([{"id":slot,"mode":"exclusive"}])
        || review.kind != review_kind
        || review
            .approved_capabilities
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            != caps
        || (a.format == "BMSDEV02" && m.get("settingsSchema").is_some())
        || !(60..=MAX_BUNDLE).contains(&a.bytes)
        || !valid_digest(&a.sha256)
        || a.name.len() > 120
        || !a.name.ends_with(".bmsdev")
        || !a
            .name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !a
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        || preview.files.is_empty()
        || preview.files.len() > 2
    {
        return Err(refuse("selected package kind or artifact refused"));
    }
    Ok(())
}

/// The immutable provider identities bound to a synthetic review record.
pub struct ReviewedProvenance {
    pub repository_id: u64,
    pub publisher_id: u64,
    pub commit: String,
    pub release_id: u64,
    pub asset_id: u64,
}

pub(crate) struct ReviewedEntry {
    pub(crate) package_target: String,
    pub(crate) preview: Preview,
    pub(crate) provenance: ReviewedProvenance,
    pub(crate) approved_capabilities: Vec<String>,
    pub(crate) review_evidence_sha256: Option<String>,
}

pub(crate) fn parse(raw: Value, profile: Profile) -> Result<ReviewedEntry> {
    let entry: Entry =
        serde_json::from_value(raw).map_err(|_| refuse("invalid selected catalog entry"))?;
    let preview: Preview = serde_json::from_value(entry.preview.clone())
        .map_err(|_| refuse("invalid selected catalog preview"))?;
    if entry.activation_authorized || !entry.verified_brave_builds.is_empty() {
        return Err(refuse("catalog must not authorize native activation"));
    }
    require_review(&entry, &preview, profile)?;
    require_format(&preview, &entry.review, profile)?;
    Ok(ReviewedEntry {
        package_target: entry.package_target,
        preview,
        provenance: ReviewedProvenance {
            repository_id: entry.review.repository_id,
            publisher_id: entry.review.publisher_id,
            commit: entry.review.commit,
            release_id: entry.review.release_id,
            asset_id: entry.review.asset_id,
        },
        approved_capabilities: entry.review.approved_capabilities,
        review_evidence_sha256: entry.review.review_evidence_sha256,
    })
}
