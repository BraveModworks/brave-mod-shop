//! Reviewed listing data from the authenticated catalog profile.
mod listing;
mod updates;

pub use listing::{AuthorClaim, AuthorCompatibility, AuthorListing, AuthorRole, Category};
pub use updates::{CatalogUpdate, InstalledCatalogMod, UpdateFinding};

use crate::release_profile::Profile;
use crate::selection::{review::ReviewedProvenance, Selected};
use crate::{
    digest, refuse, selected_target, selection, strict_json, OfflineVerifier, Result, VerifyError,
};
use bms_manager::trust_cache::{CachedCatalog, TrustCacheSummary};
use jiff::Timestamp;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use tough::Repository;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub license: String,
    pub package_sha256: String,
    pub listing: AuthorListing,
    pub requested_capabilities: Vec<String>,
    pub review: TestCatalogReview,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCatalogReview {
    pub reviewed_publisher_id: u64,
    pub approved_capabilities: Vec<String>,
    pub compatibility: TestCompatibility,
    pub revoked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_evidence_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TestCompatibility {
    Unverified,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSnapshot {
    pub signature: CatalogSignature,
    pub revision: u64,
    pub index_sha256: String,
    pub last_synced_at: String,
    pub entries: Vec<CatalogEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CatalogSignature {
    AuthenticatedTestIndex,
    AuthenticatedReleaseIndex,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum CatalogStatus {
    Fresh,
    Stale { reason: String },
    Unavailable { reason: String },
}

/// Render string fields as literal text. The projection is display data.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineCatalogView {
    pub snapshot: Option<CatalogSnapshot>,
    pub status: CatalogStatus,
}

fn stable_sdk_version(value: &str) -> bool {
    let parts: Vec<_> = value.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            part.parse::<u64>()
                .is_ok_and(|number| number.to_string() == *part)
        })
}

fn manifest_display_fields(manifest: &Value) -> Result<(&str, &str, Vec<String>)> {
    const REQUIRED: [&str; 9] = [
        "schemaVersion",
        "id",
        "name",
        "version",
        "sdk",
        "entry",
        "capabilities",
        "slots",
        "license",
    ];
    let object = manifest
        .as_object()
        .ok_or_else(|| refuse("invalid reviewed manifest"))?;
    let with_settings = object.contains_key("settingsSchema");
    if object.len() != REQUIRED.len() + usize::from(with_settings)
        || !REQUIRED.iter().all(|field| object.contains_key(*field))
        || (with_settings && manifest["settingsSchema"] != "settings.schema.json")
    {
        return Err(refuse("unexpected reviewed manifest fields"));
    }
    let name = selection::string(manifest, "name")?;
    let license = selection::string(manifest, "license")?;
    let sdk = selection::string(manifest, "sdk")?;
    let sdk_valid = sdk.split_once(' ').is_some_and(|(lower, upper)| {
        lower.strip_prefix(">=").is_some_and(stable_sdk_version)
            && upper.strip_prefix('<').is_some_and(stable_sdk_version)
    });
    if !listing::text(name, 96, false)
        || name.trim() != name
        || license.is_empty()
        || license.len() > 64
        || !license
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".+-".contains(&byte))
        || sdk.len() > 85
        || !sdk_valid
    {
        return Err(refuse("invalid reviewed manifest metadata"));
    }
    let caps = serde_json::from_value(manifest["capabilities"].clone())
        .map_err(|_| refuse("invalid reviewed manifest capabilities"))?;
    Ok((name, license, caps))
}

pub(crate) struct ReviewedTarget {
    pub(crate) entry: CatalogEntry,
    pub(crate) selected: Selected,
    pub(crate) provenance: ReviewedProvenance,
}

fn entry(
    raw: Value,
    repo: Option<&Repository>,
    revoked: &[String],
    profile: Profile,
) -> Result<ReviewedTarget> {
    let parsed = selection::review::parse(raw, profile)?;
    let preview = parsed.preview;
    let (name, license, requested_capabilities) = manifest_display_fields(&preview.manifest)?;
    let name = name.to_owned();
    let license = license.to_owned();
    let listing = listing::parse(
        preview.listing.clone(),
        preview.files.clone(),
        preview.artifact.format == "BMSDEV02",
    )?;
    let selected = selection::Selected::from_preview(parsed.package_target, preview)?;
    let revoked = revoked.binary_search(&selected.sha256).is_ok();
    if let Some(repo) = repo.filter(|_| !revoked) {
        selected_target::check_publisher(repo, &selected)?;
    }
    Ok(ReviewedTarget {
        entry: CatalogEntry {
            id: selected.id.clone(),
            version: selected.version.clone(),
            package_sha256: selected.sha256.clone(),
            name,
            license,
            listing,
            requested_capabilities,
            review: TestCatalogReview {
                reviewed_publisher_id: parsed.provenance.publisher_id,
                approved_capabilities: parsed.approved_capabilities,
                compatibility: TestCompatibility::Unverified,
                revoked,
                review_evidence_sha256: parsed.review_evidence_sha256,
            },
        },
        selected,
        provenance: parsed.provenance,
    })
}

pub(super) fn parse_index(
    bytes: &[u8],
    repo: Option<&Repository>,
    revoked: &[String],
    profile: Profile,
) -> Result<(u64, Vec<CatalogEntry>)> {
    let (revision, entries) = reviewed_targets(bytes, repo, revoked, profile)?;
    Ok((
        revision,
        entries.into_iter().map(|target| target.entry).collect(),
    ))
}

pub(super) fn reviewed_targets(
    bytes: &[u8],
    repo: Option<&Repository>,
    revoked: &[String],
    profile: Profile,
) -> Result<(u64, Vec<ReviewedTarget>)> {
    let mut raw = strict_json::decode(bytes)?;
    raw.sort_all_objects();
    let canonical = serde_json::to_vec(&raw).map_err(|_| refuse("cannot encode reviewed index"))?;
    if canonical != bytes {
        return Err(refuse("reviewed index must use canonical JSON"));
    }
    if !raw.as_object().is_some_and(|object| object.len() == 4)
        || raw["schemaVersion"] != 1
        || raw["kind"] != profile.index_kind()
    {
        return Err(refuse("unsupported reviewed index envelope"));
    }
    let revision = raw["revision"]
        .as_u64()
        .filter(|revision| (1..=9_007_199_254_740_991).contains(revision))
        .ok_or_else(|| refuse("invalid reviewed index revision"))?;
    let entries = raw["entries"]
        .as_array_mut()
        .filter(|entries| entries.len() <= 128)
        .ok_or_else(|| refuse("invalid reviewed index entries"))?;
    let mut projected: Vec<ReviewedTarget> = Vec::with_capacity(entries.len());
    for raw in std::mem::take(entries) {
        let item = entry(raw, repo, revoked, profile)?;
        if projected
            .last()
            .is_some_and(|prior| prior.entry.id >= item.entry.id)
        {
            return Err(refuse(
                "reviewed index identities must be unique and sorted",
            ));
        }
        projected.push(item);
    }
    Ok((revision, projected))
}

fn project_cached(
    record: &CachedCatalog,
    summary: &TrustCacheSummary,
    profile: Profile,
) -> Result<CatalogSnapshot> {
    let bytes = record.index().as_bytes();
    let (revision, entries) = parse_index(bytes, None, &summary.revoked_sha256, profile)?;
    Ok(CatalogSnapshot {
        signature: match profile {
            Profile::Test => CatalogSignature::AuthenticatedTestIndex,
            Profile::Release => CatalogSignature::AuthenticatedReleaseIndex,
        },
        revision,
        index_sha256: digest(bytes),
        last_synced_at: record.verified_at().to_owned(),
        entries,
    })
}

pub(crate) fn freshness(record: &CachedCatalog, revision: u64, now: Timestamp) -> Result<()> {
    let signed_at = record
        .verified_at()
        .parse::<Timestamp>()
        .map_err(|_| refuse("invalid catalog cache clock"))?;
    let expires_at = record
        .expires_at()
        .parse::<Timestamp>()
        .map_err(|_| refuse("invalid catalog cache expiry"))?;
    if now < signed_at {
        return Err(refuse("catalog cache clock moved backward"));
    }
    if now >= expires_at {
        return Err(refuse("signed catalog metadata expired"));
    }
    if revision != record.cache_revision() {
        return Err(refuse("current checkpoint has no reviewed index"));
    }
    Ok(())
}

impl OfflineVerifier {
    /// Sync a bounded offline mirror. Display and package binding validation must
    /// succeed for the entire catalog before any new snapshot becomes visible.
    pub async fn refresh_catalog(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<OfflineCatalogView> {
        if self.last_catalog.is_none() {
            self.catalog_view();
        }
        self.catalog_problem = self
            .refresh_inner(files, crate::PackageCheck::None, true, None)
            .await
            .and_then(|refresh| refresh.data)
            .err();
        let view = self.catalog_view();
        match &self.catalog_problem {
            Some(error) if view.snapshot.is_none() => Err(error.clone()),
            _ => Ok(view),
        }
    }

    /// Read cached data after restart, expiry or a refused sync. Only a
    /// checkpoint validated in this process can serve display during a fault.
    pub fn catalog_view(&mut self) -> OfflineCatalogView {
        let stale = |reason: VerifyError, snapshot: Option<CatalogSnapshot>| {
            let reason = reason.to_string();
            let status = if snapshot.is_some() {
                CatalogStatus::Stale { reason }
            } else {
                CatalogStatus::Unavailable { reason }
            };
            OfflineCatalogView { snapshot, status }
        };
        let result =
            self.cache
                .catalog()
                .map_err(crate::manager_error)
                .and_then(|(summary, record)| {
                    let record =
                        record.ok_or_else(|| refuse("no reviewed index has been cached"))?;
                    let snapshot = project_cached(record, &summary, self.profile)?;
                    let status = freshness(record, summary.revision, Timestamp::now());
                    Ok((snapshot, status))
                });
        match result {
            Ok((snapshot, status)) => {
                self.last_catalog = Some(snapshot.clone());
                match self.catalog_problem.clone().map_or(status, Err) {
                    Ok(()) => OfflineCatalogView {
                        snapshot: Some(snapshot),
                        status: CatalogStatus::Fresh,
                    },
                    Err(reason) => stale(reason, Some(snapshot)),
                }
            }
            Err(error) => stale(
                self.catalog_problem.clone().unwrap_or(error),
                self.last_catalog.clone(),
            ),
        }
    }
}
