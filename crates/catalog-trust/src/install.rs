//! Offline signed installation transaction. The package store is private
//! to this coordinator; no unsigned import or activation endpoint is exposed.
mod paths;
mod preview;
mod review;

#[cfg(all(windows, feature = "isolated-tab-preview"))]
pub use preview::RuntimeTabFixture;
pub use preview::{IsolatedPreviewLease, PreviewLeaseRequest};
pub use review::{InstallReview, PackageReview, RemovalReview};

use crate::release_profile::Profile;
use crate::{
    manager_error, refuse, CatalogUpdate, InstalledCatalogMod, InstalledFloor, MarketplacePackages,
    OfflineCatalogView, OfflineVerifier, PackageRequest, Result,
};
use bms_manager::{ManagerError, PreviewManager};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

fn package_error(_: ManagerError) -> crate::VerifyError {
    refuse("offline package store refused operation")
}

/// Exact user selection and explicit consent, supplied by a trusted test host.
/// The version floor is deliberately NOT accepted from the caller.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstallRequest {
    pub index_sha256: String,
    pub id: String,
    pub package_sha256: String,
    pub confirmed: bool,
}

/// Explicit removal consent for the exact installed package shown to the user.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveRequest {
    pub id: String,
    pub package_sha256: String,
    pub confirmed: bool,
}

/// Cached inventory, not proof that an entry is currently trusted or usable.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredTestPackage {
    id: String,
    version: String,
    sha256: String,
    bytes: u64,
    known_revoked: bool,
}

/// Every entry is disabled. Cached trust metadata never authorizes execution.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallStoreStatus {
    trust_cache_revision: u64,
    package_store_revision: u64,
    entries: Vec<StoredTestPackage>,
    activation_authorized: bool,
}

/// Holds the trust and package writer locks in a fixed order, for its entire
/// lifetime. No API returns mutable access to either backing store.
pub struct OfflineInstallStore {
    verifier: OfflineVerifier,
    packages: PreviewManager,
    review_scope: uuid::Uuid,
}

impl OfflineInstallStore {
    pub fn initialize(root: &Path, pin: Vec<u8>) -> Result<Self> {
        Self::initialize_profile(root, pin, Profile::Test)
    }

    pub(crate) fn initialize_profile(root: &Path, pin: Vec<u8>, profile: Profile) -> Result<Self> {
        profile.check_root(&pin)?;
        paths::prepare(root)?;
        let verifier =
            OfflineVerifier::initialize_profile(&root.join(paths::TRUST), pin.clone(), profile)?;
        let packages =
            PreviewManager::initialize(&root.join(paths::PACKAGES)).map_err(package_error)?;
        // A crash before this marker leaves an incomplete store, not a new
        // installation. Opening it must fail rather than discard any floors.
        paths::seal(root, &pin, profile)?;
        Ok(Self {
            verifier,
            packages,
            review_scope: uuid::Uuid::new_v4(),
        })
    }

    pub fn open(root: &Path, pin: Vec<u8>) -> Result<Self> {
        Self::open_profile(root, pin, Profile::Test)
    }

    pub(crate) fn open_profile(root: &Path, pin: Vec<u8>, profile: Profile) -> Result<Self> {
        Self::open_with(
            root,
            pin,
            profile,
            OfflineVerifier::open_profile,
            PreviewManager::open,
        )
    }

    /// Explicitly upgrade a schema-2 package index, preserving all installed
    /// floors and the trust cache. Every package remains disabled.
    pub fn migrate_legacy(root: &Path, pin: Vec<u8>) -> Result<Self> {
        Self::open_with(
            root,
            pin,
            Profile::Test,
            OfflineVerifier::open_profile,
            PreviewManager::migrate_legacy_with_history,
        )
    }

    /// Recover an interrupted trust refresh only when the pinned cache is
    /// unchanged. Opening still validates the separate package store.
    pub fn recover_unchanged(root: &Path, pin: Vec<u8>) -> Result<Self> {
        Self::recover_profile(root, pin, Profile::Test)
    }

    pub(crate) fn recover_profile(root: &Path, pin: Vec<u8>, profile: Profile) -> Result<Self> {
        Self::open_with(
            root,
            pin,
            profile,
            OfflineVerifier::recover_profile,
            PreviewManager::open,
        )
    }

    fn open_with(
        root: &Path,
        pin: Vec<u8>,
        profile: Profile,
        open_verifier: fn(&Path, Vec<u8>, Profile) -> Result<OfflineVerifier>,
        open_packages: fn(&Path) -> std::result::Result<PreviewManager, ManagerError>,
    ) -> Result<Self> {
        profile.check_root(&pin)?;
        paths::validate(root, &pin, profile)?;
        let verifier = open_verifier(&root.join(paths::TRUST), pin, profile)?;
        let packages = open_packages(&root.join(paths::PACKAGES)).map_err(package_error)?;
        Ok(Self {
            verifier,
            packages,
            review_scope: uuid::Uuid::new_v4(),
        })
    }

    fn check_packages(&self) -> Result<()> {
        if self.packages.safe_mode() {
            return Err(refuse(
                "offline installation store is faulted or in safe mode",
            ));
        }
        self.packages.verify_indexed_state().map_err(package_error)
    }

    fn package_selection(
        &self,
        index_sha256: String,
        id: String,
        package_sha256: String,
    ) -> PackageRequest {
        let installed_floor = self
            .packages
            .preview_floor(&id)
            .map(|entry| InstalledFloor {
                id: entry.id.clone(),
                version: entry.version.clone(),
                sha256: entry.sha256.clone(),
            });
        PackageRequest {
            index_sha256,
            id,
            package_sha256,
            installed_floor,
        }
    }

    /// Refresh current signed metadata and package bytes while retaining both
    /// exclusive writers. Trust commits first, then the immutable object and
    /// package index. Interruption between commits cannot authorize anything;
    /// a retry always refreshes trust and uses the persisted package floor.
    pub async fn install(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        request: InstallRequest,
    ) -> Result<()> {
        self.install_with_source(files, request, None).await
    }

    /// Fetch package bytes from the marketplace after authenticating the
    /// catalog selection against the pinned test root. This stores a disabled
    /// package and grants no browser permissions or activation authority.
    pub async fn install_from_marketplace(
        &mut self,
        metadata: BTreeMap<String, Vec<u8>>,
        request: InstallRequest,
        marketplace: &MarketplacePackages,
    ) -> Result<()> {
        self.install_with_source(metadata, request, Some(marketplace))
            .await
    }

    /// Fetch current metadata and install the exact confirmed marketplace
    /// selection in the disabled test store. The protected root stays local.
    pub async fn install_marketplace_selection(
        &mut self,
        request: InstallRequest,
        marketplace: &MarketplacePackages,
    ) -> Result<()> {
        if !request.confirmed {
            return Err(refuse("explicit offline installation consent required"));
        }
        let metadata = marketplace.catalog_files(&self.verifier.pin).await?;
        self.install_from_marketplace(metadata, request, marketplace)
            .await
    }

    async fn install_with_source(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        request: InstallRequest,
        marketplace: Option<&MarketplacePackages>,
    ) -> Result<()> {
        if !request.confirmed {
            return Err(refuse("explicit offline installation consent required"));
        }
        self.check_packages()?;
        let selection =
            self.package_selection(request.index_sha256, request.id, request.package_sha256);
        let verified = self
            .verifier
            .verify_package(files, &selection, true, marketplace)
            .await?;
        self.verifier.catalog_problem = None;
        self.check_packages()?;
        self.packages
            .import_preview(verified.bytes())
            .map_err(package_error)?;
        Ok(())
    }

    /// Refresh the reviewed listing in the same protected trust cache used for installs.
    pub async fn refresh_catalog(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<OfflineCatalogView> {
        self.verifier.refresh_catalog(files).await
    }

    /// Refresh the reviewed test catalog using the fixed marketplace origin.
    pub async fn refresh_marketplace_catalog(
        &mut self,
        marketplace: &MarketplacePackages,
    ) -> Result<OfflineCatalogView> {
        match marketplace.catalog_files(&self.verifier.pin).await {
            Ok(files) => self.refresh_catalog(files).await,
            Err(error) => {
                self.verifier.catalog_problem = Some(error.clone());
                let view = self.catalog_view();
                if view.snapshot.is_some() {
                    Ok(view)
                } else {
                    Err(error)
                }
            }
        }
    }

    pub fn catalog_view(&mut self) -> OfflineCatalogView {
        self.verifier.catalog_view()
    }

    /// Derive installed versions and digests from the checked native store.
    pub fn catalog_updates(&mut self, detected_brave: Option<&str>) -> Result<Vec<CatalogUpdate>> {
        self.check_packages()?;
        let installed = self
            .packages
            .entries()
            .iter()
            .map(|entry| InstalledCatalogMod {
                id: entry.id.clone(),
                version: entry.version.clone(),
                sha256: entry.sha256.clone(),
                // Offline test installs are disabled and have no runtime grants.
                granted_capabilities: Vec::new(),
            })
            .collect::<Vec<_>>();
        self.verifier.catalog_updates(&installed, detected_brave)
    }

    /// Explicit removal changes the package index only. The version/digest
    /// floor and learned revocations survive. Immutable bytes are retained.
    pub fn remove(&mut self, id: &str) -> Result<()> {
        self.check_packages()?;
        self.packages.remove_preview(id).map_err(package_error)
    }

    /// Use for user-confirmed removal so an update after confirmation cannot
    /// cause a different package to be removed. Revoked packages can be removed.
    pub fn remove_exact(&mut self, request: RemoveRequest) -> Result<()> {
        if !request.confirmed {
            return Err(refuse("explicit offline removal consent required"));
        }
        self.check_packages()?;
        self.packages
            .remove_exact_preview(&request.id, &request.package_sha256)
            .map_err(package_error)
    }

    /// Read cached inventory and known sticky revocations. A faulted trust
    /// checkpoint refuses status, and no cached entry authorizes activation.
    pub fn status(&self) -> Result<InstallStoreStatus> {
        self.check_packages()?;
        let trust = self.verifier.cache.summary().map_err(manager_error)?;
        Ok(InstallStoreStatus {
            trust_cache_revision: trust.revision,
            package_store_revision: self.packages.revision(),
            entries: self
                .packages
                .entries()
                .iter()
                .map(|entry| StoredTestPackage {
                    id: entry.id.clone(),
                    version: entry.version.clone(),
                    sha256: entry.sha256.clone(),
                    bytes: entry.size,
                    known_revoked: trust.revoked_sha256.contains(&entry.sha256),
                })
                .collect(),
            activation_authorized: false,
        })
    }
}
