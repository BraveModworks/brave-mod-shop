//! Verify every package in an authenticated, purpose-bound catalogue.
use crate::release_profile::Profile;
use crate::{
    catalog::ReviewedTarget, metadata::check_repository, mirror::Mirror, refuse, selected_target,
    targets::Index, CacheBinding, CatalogEntry, OfflineVerifier, PackageCheck, Result,
    ReviewedProvenance, VerifiedContents,
};
use jiff::Timestamp;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use tough::Repository;

/// Authenticated cumulative denials from a committed offline trust refresh.
/// The policy can be retained even if the resulting catalogue was refused.
pub struct AuthenticatedRevocations {
    pub(super) revision: u64,
    pub(super) root_version: u64,
    pub(super) root_sha256: String,
    pub(super) sha256: Vec<String>,
    pub(super) binding: CacheBinding,
}

impl AuthenticatedRevocations {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn root_version(&self) -> u64 {
        self.root_version
    }

    pub fn root_sha256(&self) -> &str {
        &self.root_sha256
    }

    pub fn sha256(&self) -> &[String] {
        &self.sha256
    }

    pub fn cache_instance_id(&self) -> &str {
        self.binding.cache_instance_id()
    }

    pub fn checkpoint_revision(&self) -> u64 {
        self.binding.checkpoint_revision()
    }
}

/// A complete offline test refresh gives consumers the policy separately so
/// newly authenticated revocations can take effect even if catalogue data fails.
pub struct CompleteCatalogRefresh {
    revocations: AuthenticatedRevocations,
    catalog: Result<VerifiedTestCatalog>,
}

impl CompleteCatalogRefresh {
    pub fn into_parts(self) -> (AuthenticatedRevocations, Result<VerifiedTestCatalog>) {
        (self.revocations, self.catalog)
    }
}

/// One authenticated index and every unrevoked reviewed package it names.
pub struct VerifiedTestCatalog {
    data: CatalogData,
    binding: CacheBinding,
}

// Internal, pre-commit verification data cannot escape as a verified catalog.
pub(super) struct CatalogData {
    revision: u64,
    root_version: u64,
    index_sha256: String,
    verified_at: Timestamp,
    expires_at: Timestamp,
    entries: Vec<VerifiedCatalogEntry>,
}

impl VerifiedTestCatalog {
    pub fn revision(&self) -> u64 {
        self.data.revision
    }

    pub fn root_version(&self) -> u64 {
        self.data.root_version
    }

    pub fn index_sha256(&self) -> &str {
        &self.data.index_sha256
    }

    pub fn verified_at(&self) -> Timestamp {
        self.data.verified_at
    }

    pub fn expires_at(&self) -> Timestamp {
        self.data.expires_at
    }

    pub fn entries(&self) -> &[VerifiedCatalogEntry] {
        &self.data.entries
    }

    pub fn cache_instance_id(&self) -> &str {
        self.binding.cache_instance_id()
    }

    pub fn checkpoint_revision(&self) -> u64 {
        self.binding.checkpoint_revision()
    }
}

/// Exact manifest, reviewed listing and provenance and their authenticated bytes.
pub struct VerifiedCatalogEntry {
    target: ReviewedTarget,
    bytes: Vec<u8>,
}

impl VerifiedCatalogEntry {
    pub fn listing(&self) -> &CatalogEntry {
        &self.target.entry
    }

    pub fn provenance(&self) -> &ReviewedProvenance {
        &self.target.provenance
    }

    pub fn manifest(&self) -> &Value {
        &self.target.selected.manifest
    }

    pub fn target_path(&self) -> &str {
        &self.target.selected.target
    }

    pub fn target_length(&self) -> u64 {
        self.target.selected.length
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl OfflineVerifier {
    /// Check the entire offline test catalogue in a single pinned-root refresh.
    /// Each included artifact must pass the same exact publisher and SDK checks
    /// as an explicitly selected package. The returned data grants no production
    /// publication, installation, or browser activation authority.
    pub async fn verify_complete_test_catalog(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<CompleteCatalogRefresh> {
        if self.profile != Profile::Test {
            return Err(refuse("test catalog verifier requires test trust"));
        }
        self.verify_complete_profile_catalog(files).await
    }

    pub(crate) async fn verify_complete_profile_catalog(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<CompleteCatalogRefresh> {
        let refresh = self
            .refresh_inner(files, PackageCheck::Complete, false, None)
            .await?;
        let catalog = refresh.data.and_then(|data| match data.contents {
            VerifiedContents::Complete(data) => Ok(VerifiedTestCatalog {
                data,
                binding: refresh.revocations.binding.clone(),
            }),
            _ => Err(refuse("complete catalog not verified")),
        });
        Ok(CompleteCatalogRefresh {
            revocations: refresh.revocations,
            catalog,
        })
    }
}

/// A signed delegated download cannot be omitted from the complete review
/// unless its digest is already in the authenticated cumulative denylist.
fn check_inventory(
    repo: &Repository,
    reviewed: &[ReviewedTarget],
    revoked: &[String],
) -> Result<()> {
    let top = &repo.targets().signed;
    if top
        .targets
        .keys()
        .any(|name| !matches!(name.raw(), crate::targets::POLICY | crate::targets::INDEX))
    {
        return Err(refuse("unexpected top-level catalog target"));
    }
    let approved: BTreeSet<_> = reviewed
        .iter()
        .map(|target| target.selected.target.as_str())
        .collect();
    if let Some(roles) = &top.delegations {
        for role in &roles.roles {
            let loaded = role
                .targets
                .as_ref()
                .ok_or_else(|| refuse("missing authenticated publisher role"))?;
            for (name, target) in &loaded.signed.targets {
                if !approved.contains(name.raw()) {
                    let hash = serde_json::to_value(&target.hashes.sha256)
                        .map_err(|_| refuse("invalid delegated digest"))?;
                    let hash = hash
                        .as_str()
                        .ok_or_else(|| refuse("invalid delegated digest"))?;
                    if revoked
                        .binary_search_by(|value| value.as_str().cmp(hash))
                        .is_err()
                    {
                        return Err(refuse("delegated target missing from reviewed catalog"));
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) async fn verify(
    repo: &Repository,
    mirror: &Mirror,
    index: &Index,
    revoked: &[String],
    profile: Profile,
) -> Result<CatalogData> {
    let (_, mut reviewed) =
        crate::catalog::reviewed_targets(&index.bytes, Some(repo), revoked, profile)?;
    reviewed.retain(|target| !target.entry.review.revoked);
    check_inventory(repo, &reviewed, revoked)?;
    mirror.permit_packages(reviewed.iter().map(|target| &target.selected))?;
    let mut entries = Vec::with_capacity(reviewed.len());
    for target in reviewed {
        let bytes = selected_target::read_mirror(repo, mirror, &target.selected).await?;
        target.selected.verify_bytes(&bytes)?;
        entries.push(VerifiedCatalogEntry { target, bytes });
    }
    let expires_at = check_repository(repo)?;
    let verified_at = Timestamp::now();
    if verified_at >= expires_at {
        return Err(refuse("signed catalog metadata expired"));
    }
    Ok(CatalogData {
        revision: index.revision,
        root_version: repo.root().signed.version.get(),
        index_sha256: index.sha256.clone(),
        verified_at,
        expires_at,
        entries,
    })
}
