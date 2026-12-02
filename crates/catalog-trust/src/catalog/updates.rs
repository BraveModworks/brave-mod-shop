//! Read-only update findings for the offline test catalog.
use super::{listing, CatalogEntry, CatalogStatus};
use crate::{refuse, selection, valid_digest, OfflineVerifier, Result};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::BTreeSet};

/// Supply identity and grants from the trusted manager store.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstalledCatalogMod {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub granted_capabilities: Vec<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum UpdateFinding {
    NeedsDecision {
        #[serde(rename = "detectedBraveBuild")]
        detected_brave_build: Option<String>,
        #[serde(rename = "newCapabilities")]
        new_capabilities: Vec<String>,
    },
    DowngradeRefused,
    SameVersionReplacementRefused,
    CandidateRevoked,
    InstalledPackageRevoked,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogUpdate {
    pub id: String,
    pub installed_version: String,
    pub catalog_version: Option<String>,
    pub finding: UpdateFinding,
}

fn compare(
    installed: &InstalledCatalogMod,
    entry: &CatalogEntry,
    detected_brave: Option<&str>,
) -> Result<Option<UpdateFinding>> {
    let candidate = selection::version(&entry.version)?;
    let current = selection::version(&installed.version)?;
    let finding = match candidate.cmp(&current) {
        _ if entry.review.revoked => UpdateFinding::CandidateRevoked,
        Ordering::Less => UpdateFinding::DowngradeRefused,
        Ordering::Equal if entry.package_sha256 != installed.sha256 => {
            UpdateFinding::SameVersionReplacementRefused
        }
        Ordering::Equal => return Ok(None),
        Ordering::Greater => UpdateFinding::NeedsDecision {
            detected_brave_build: detected_brave.map(str::to_owned),
            new_capabilities: entry
                .review
                .approved_capabilities
                .iter()
                .filter(|capability| !installed.granted_capabilities.contains(capability))
                .cloned()
                .collect(),
        },
    };
    Ok(Some(finding))
}

impl OfflineVerifier {
    /// Compare available releases within the current reviewed test catalog.
    /// Test catalogs cannot attest supported or minimum Brave builds. Author
    /// claims therefore never qualify an update as ready or safe to automate.
    pub fn catalog_updates(
        &mut self,
        installed: &[InstalledCatalogMod],
        detected_brave: Option<&str>,
    ) -> Result<Vec<CatalogUpdate>> {
        let view = self.catalog_view();
        if !matches!(view.status, CatalogStatus::Fresh) {
            return Err(refuse("update discovery requires a current reviewed index"));
        }
        if detected_brave.is_some_and(|build| !listing::brave_build(build)) {
            return Err(refuse("invalid detected Brave build"));
        }
        let snapshot = view
            .snapshot
            .ok_or_else(|| refuse("missing reviewed index"))?;
        let summary = self.cache.summary().map_err(crate::manager_error)?;
        let mut ids = BTreeSet::new();
        let mut updates = Vec::new();
        for package in installed {
            if !selection::id_valid(&package.id)
                || !valid_digest(&package.sha256)
                || !ids.insert(&package.id)
            {
                return Err(refuse("invalid installed catalog identity"));
            }
            selection::version(&package.version)?;
            let entry = snapshot
                .entries
                .binary_search_by(|entry| entry.id.cmp(&package.id))
                .ok()
                .map(|index| &snapshot.entries[index]);
            let finding = if summary
                .revoked_sha256
                .binary_search(&package.sha256)
                .is_ok()
            {
                Some(UpdateFinding::InstalledPackageRevoked)
            } else if let Some(entry) = entry {
                compare(package, entry, detected_brave)?
            } else {
                None
            };
            if let Some(finding) = finding {
                updates.push(CatalogUpdate {
                    id: package.id.clone(),
                    installed_version: package.version.clone(),
                    catalog_version: entry.map(|entry| entry.version.clone()),
                    finding,
                });
            }
        }
        Ok(updates)
    }
}
