//! Exact installed test-package selection for a trusted isolated host.
//! Neither a lease nor its bytes grant native browser permissions.
use super::{package_error, OfflineInstallStore};
use crate::{
    catalog, digest, manager_error, refuse, MarketplacePackages, PackageRequest, Result,
    VerifiedTestPackage,
};
use jiff::Timestamp;
use serde::Deserialize;
use std::collections::BTreeMap;

#[cfg(all(windows, feature = "isolated-tab-preview"))]
mod qualification;
#[cfg(all(windows, feature = "isolated-tab-preview"))]
pub use qualification::RuntimeTabFixture;

/// Separate, exact selection consent for an isolated development preview.
/// Installation confirmation cannot be reused as a preview request.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewLeaseRequest {
    pub index_sha256: String,
    pub id: String,
    pub package_sha256: String,
    pub activation_confirmed: bool,
}

/// Borrows the disabled test store exclusively until the controller releases
/// the lease. Stop the isolated preview before dropping the lease, and before
/// its deadline. This is a package handoff, not a native grant, slot reservation,
/// process attestation or continuous online revocation check.
#[must_use]
pub struct IsolatedPreviewLease<'a> {
    store: &'a mut OfflineInstallStore,
    package: VerifiedTestPackage,
    index_sha256: String,
    expires_at: Timestamp,
}

impl IsolatedPreviewLease<'_> {
    /// Earliest expiry of the authenticated repository metadata. The host
    /// must stop and obtain a fresh lease before this deadline.
    pub fn expires_at(&self) -> Timestamp {
        self.expires_at
    }

    /// Recheck the protected checkpoint, clock and exact installed bytes.
    /// No network request is performed; the host must retire on any refusal.
    pub fn verified_package(&self) -> Result<&VerifiedTestPackage> {
        let expiry = self
            .store
            .check_lease_checkpoint(&self.index_sha256, self.package.sha256())?;
        if expiry != self.expires_at {
            return Err(refuse("isolated preview lease checkpoint changed"));
        }
        self.store.check_local_package(&self.package)?;
        Ok(&self.package)
    }
}

impl OfflineInstallStore {
    /// Refresh the authenticated test catalog and lease an already installed,
    /// explicitly selected package. The package index is never changed.
    ///
    /// The borrow prevents a concurrent mutation of this store:
    /// ```compile_fail
    /// # use bms_catalog_trust::{OfflineInstallStore, PreviewLeaseRequest};
    /// # use std::collections::BTreeMap;
    /// # async fn example(store: &mut OfflineInstallStore, files: BTreeMap<String, Vec<u8>>, request: PreviewLeaseRequest) {
    /// let lease = store.lease_isolated_preview(files, request).await.unwrap();
    /// let _ = store.catalog_view();
    /// let _ = lease.verified_package();
    /// # }
    /// ```
    pub async fn lease_isolated_preview(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        request: PreviewLeaseRequest,
    ) -> Result<IsolatedPreviewLease<'_>> {
        let selection = self.preview_selection(request)?;
        self.lease_with_source(files, selection, None).await
    }

    /// Same disabled test-store handoff using the fixed marketplace origin.
    pub async fn lease_marketplace_preview(
        &mut self,
        request: PreviewLeaseRequest,
        marketplace: &MarketplacePackages,
    ) -> Result<IsolatedPreviewLease<'_>> {
        let selection = self.preview_selection(request)?;
        let files = marketplace.catalog_files(&self.verifier.pin).await?;
        self.lease_with_source(files, selection, Some(marketplace))
            .await
    }

    fn preview_selection(&self, request: PreviewLeaseRequest) -> Result<PackageRequest> {
        if !request.activation_confirmed {
            return Err(refuse("explicit isolated preview consent required"));
        }
        self.check_packages()?;
        let selection =
            self.package_selection(request.index_sha256, request.id, request.package_sha256);
        selection.validate()?;
        // A retained floor or orphan object is not an installed package.
        self.packages
            .read_exact_disabled_preview(&selection.id, &selection.package_sha256)
            .map_err(package_error)?;
        Ok(selection)
    }

    async fn lease_with_source(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        selection: PackageRequest,
        marketplace: Option<&MarketplacePackages>,
    ) -> Result<IsolatedPreviewLease<'_>> {
        // The verifier commits newly authenticated revocations even when the
        // requested package is refused. No cached view substitutes for this.
        let package = self
            .verifier
            .verify_package(files, &selection, true, marketplace)
            .await?;
        self.verifier.catalog_problem = None;
        self.check_packages()?;
        self.check_local_package(&package)?;
        let expires_at = self.check_lease_checkpoint(&selection.index_sha256, package.sha256())?;
        Ok(IsolatedPreviewLease {
            store: self,
            package,
            index_sha256: selection.index_sha256,
            expires_at,
        })
    }

    fn check_local_package(&self, package: &VerifiedTestPackage) -> Result<()> {
        let local = self
            .packages
            .read_exact_disabled_preview(package.id(), package.sha256())
            .map_err(package_error)?;
        if local.as_slice() != package.bytes() {
            return Err(refuse("verified package differs from installed bytes"));
        }
        Ok(())
    }

    fn check_lease_checkpoint(
        &self,
        index_sha256: &str,
        package_sha256: &str,
    ) -> Result<Timestamp> {
        let (summary, record) = self.verifier.cache.catalog().map_err(manager_error)?;
        let record = record.ok_or_else(|| refuse("missing current reviewed catalog"))?;
        catalog::freshness(record, summary.revision, Timestamp::now())?;
        if digest(record.index().as_bytes()) != index_sha256
            || summary
                .revoked_sha256
                .iter()
                .any(|hash| hash == package_sha256)
        {
            return Err(refuse("stale or revoked isolated preview selection"));
        }
        record
            .expires_at()
            .parse::<Timestamp>()
            .map_err(|_| refuse("invalid catalog cache expiry"))
    }
}
