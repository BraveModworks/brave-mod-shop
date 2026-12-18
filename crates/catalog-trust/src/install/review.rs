//! Native host confirmation data, derived from verified bytes and the locked store.
use super::{package_error, InstallRequest, OfflineInstallStore, RemoveRequest};
use crate::{manager_error, refuse, MarketplacePackages, Result};
use serde::Serialize;
use std::collections::BTreeMap;

/// Exact identity shown by the host. This describes a disabled test package,
/// not runtime permissions or a production signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageReview {
    pub id: String,
    pub version: String,
    pub package_sha256: String,
    pub capabilities: Vec<String>,
}

/// A review cannot be constructed from a catalog/display DTO or deserialized.
pub struct InstallReview {
    package: PackageReview,
    index_sha256: String,
    revisions: (u64, u64),
    scope: uuid::Uuid,
}

impl InstallReview {
    pub fn package(&self) -> &PackageReview {
        &self.package
    }

    pub fn index_sha256(&self) -> &str {
        &self.index_sha256
    }
}

/// Removal uses the current checked installed index, including revoked entries.
pub struct RemovalReview {
    package: PackageReview,
    revisions: (u64, u64),
    scope: uuid::Uuid,
}

impl RemovalReview {
    pub fn package(&self) -> &PackageReview {
        &self.package
    }

    pub fn package_store_revision(&self) -> u64 {
        self.revisions.1
    }
}

impl OfflineInstallStore {
    fn review_revisions(&self) -> Result<(u64, u64)> {
        self.check_packages()?;
        let trust = self.verifier.cache.summary().map_err(manager_error)?;
        Ok((trust.revision, self.packages.revision()))
    }

    /// Authenticate the exact current index and package bytes before the host
    /// displays the native confirmation. No package is installed by review.
    pub async fn review_install(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        index_sha256: String,
        id: String,
        package_sha256: String,
    ) -> Result<InstallReview> {
        self.review_install_with_source(files, index_sha256, id, package_sha256, None)
            .await
    }

    pub(crate) async fn review_marketplace_install(
        &mut self,
        index_sha256: String,
        id: String,
        package_sha256: String,
        marketplace: &MarketplacePackages,
    ) -> Result<InstallReview> {
        let files = marketplace.catalog_files(&self.verifier.pin).await?;
        self.review_install_with_source(files, index_sha256, id, package_sha256, Some(marketplace))
            .await
    }

    async fn review_install_with_source(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        index_sha256: String,
        id: String,
        package_sha256: String,
        marketplace: Option<&MarketplacePackages>,
    ) -> Result<InstallReview> {
        self.check_packages()?;
        let request = self.package_selection(index_sha256.clone(), id, package_sha256);
        let verified = self
            .verifier
            .verify_package(files, &request, true, marketplace)
            .await?;
        self.verifier.catalog_problem = None;
        let package = bms_sdk::verify_package(verified.bytes())
            .map_err(|_| refuse("SDK rejected verified package for review"))?;
        Ok(InstallReview {
            package: PackageReview {
                id: verified.id().to_owned(),
                version: verified.version().to_owned(),
                package_sha256: verified.sha256().to_owned(),
                capabilities: package.capabilities().to_vec(),
            },
            index_sha256,
            revisions: self.review_revisions()?,
            scope: self.review_scope,
        })
    }

    /// Consume the native review; verify newly read metadata and exact bytes
    /// again after consent. Trust and package index changes invalidate review.
    pub async fn install_reviewed(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        review: InstallReview,
        confirmed: bool,
    ) -> Result<()> {
        self.install_reviewed_with_source(files, review, confirmed, None)
            .await
    }

    pub(crate) async fn install_marketplace_reviewed(
        &mut self,
        review: InstallReview,
        confirmed: bool,
        marketplace: &MarketplacePackages,
    ) -> Result<()> {
        if !confirmed {
            return Err(refuse("missing native installation consent"));
        }
        let files = marketplace.catalog_files(&self.verifier.pin).await?;
        self.install_reviewed_with_source(files, review, confirmed, Some(marketplace))
            .await
    }

    async fn install_reviewed_with_source(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        review: InstallReview,
        confirmed: bool,
        marketplace: Option<&MarketplacePackages>,
    ) -> Result<()> {
        if !confirmed
            || review.scope != self.review_scope
            || self.review_revisions()? != review.revisions
        {
            return Err(refuse("missing or stale native installation consent"));
        }
        self.install_with_source(
            files,
            InstallRequest {
                index_sha256: review.index_sha256,
                id: review.package.id,
                package_sha256: review.package.package_sha256,
                confirmed: true,
            },
            marketplace,
        )
        .await
    }

    /// Review the exact currently indexed package, even when known revoked.
    pub fn review_removal(&self, id: &str, package_sha256: &str) -> Result<RemovalReview> {
        let revisions = self.review_revisions()?;
        let entry = self
            .packages
            .entries()
            .iter()
            .find(|entry| entry.id == id && entry.sha256 == package_sha256)
            .ok_or_else(|| refuse("stale exact removal selection"))?;
        let package = self.packages.inspect_preview(id).map_err(package_error)?;
        Ok(RemovalReview {
            package: PackageReview {
                id: entry.id.clone(),
                version: entry.version.clone(),
                package_sha256: entry.sha256.clone(),
                capabilities: package.capabilities().to_vec(),
            },
            revisions,
            scope: self.review_scope,
        })
    }

    /// Remove only the reviewed package from the same checked index. Floors
    /// and sticky revocations remain in the existing protected store.
    pub fn remove_reviewed(&mut self, review: RemovalReview, confirmed: bool) -> Result<()> {
        if !confirmed
            || review.scope != self.review_scope
            || self.review_revisions()? != review.revisions
        {
            return Err(refuse("missing or stale native removal consent"));
        }
        self.remove_exact(RemoveRequest {
            id: review.package.id,
            package_sha256: review.package.package_sha256,
            confirmed: true,
        })
    }
}
