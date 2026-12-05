//! First-party release repository admission. The pinned root must come from a
//! trusted, independently provisioned application configuration. These types
//! never expose the test-only lease API or grant native browser permissions.
use crate::{
    digest, refuse, release_profile::Profile, AuthenticatedRevocations, CatalogUpdate,
    InstallReview, InstallStoreStatus, MarketplacePackages, OfflineCatalogView,
    OfflineInstallStore, OfflineVerifier, RemovalReview, Result, VerifiedCatalogEntry,
    VerifiedTestCatalog,
};
use jiff::Timestamp;
use std::{collections::BTreeMap, path::Path};

/// A checked release root and its independently provided expected hash.
/// The caller is responsible for authenticating the pin out of band.
pub struct ReleaseRoot(Vec<u8>);

impl ReleaseRoot {
    pub fn from_independent_pin(bytes: Vec<u8>, expected_sha256: &str) -> Result<Self> {
        if digest(&bytes) != expected_sha256 {
            return Err(refuse("independent release root digest mismatch"));
        }
        Profile::Release.check_root(&bytes)?;
        Ok(Self(bytes))
    }
}

/// Disabled installed releases, in a purpose-bound store distinct from test
/// packages. Confirmation is bound to the exact reviewed selection and store.
pub struct ReleaseInstallStore(OfflineInstallStore);

impl ReleaseInstallStore {
    pub fn initialize(directory: &Path, root: ReleaseRoot) -> Result<Self> {
        OfflineInstallStore::initialize_profile(directory, root.0, Profile::Release).map(Self)
    }

    pub fn open(directory: &Path, root: ReleaseRoot) -> Result<Self> {
        OfflineInstallStore::open_profile(directory, root.0, Profile::Release).map(Self)
    }

    pub fn recover_unchanged(directory: &Path, root: ReleaseRoot) -> Result<Self> {
        OfflineInstallStore::recover_profile(directory, root.0, Profile::Release).map(Self)
    }

    pub async fn refresh_catalog(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<OfflineCatalogView> {
        self.0.refresh_catalog(files).await
    }

    pub async fn refresh_marketplace_catalog(
        &mut self,
        marketplace: &MarketplacePackages,
    ) -> Result<OfflineCatalogView> {
        self.0.refresh_marketplace_catalog(marketplace).await
    }

    pub fn catalog_view(&mut self) -> OfflineCatalogView {
        self.0.catalog_view()
    }

    pub async fn review_install(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        index: String,
        id: String,
        package: String,
    ) -> Result<InstallReview> {
        self.0.review_install(files, index, id, package).await
    }

    pub async fn review_marketplace_install(
        &mut self,
        marketplace: &MarketplacePackages,
        index: String,
        id: String,
        package: String,
    ) -> Result<InstallReview> {
        self.0
            .review_marketplace_install(index, id, package, marketplace)
            .await
    }

    pub async fn install_reviewed(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        review: InstallReview,
        confirmed: bool,
    ) -> Result<()> {
        self.0.install_reviewed(files, review, confirmed).await
    }

    pub async fn install_marketplace_reviewed(
        &mut self,
        marketplace: &MarketplacePackages,
        review: InstallReview,
        confirmed: bool,
    ) -> Result<()> {
        self.0
            .install_marketplace_reviewed(review, confirmed, marketplace)
            .await
    }

    pub fn review_removal(&self, id: &str, digest: &str) -> Result<RemovalReview> {
        self.0.review_removal(id, digest)
    }

    pub fn remove_reviewed(&mut self, review: RemovalReview, confirmed: bool) -> Result<()> {
        self.0.remove_reviewed(review, confirmed)
    }

    pub fn status(&self) -> Result<InstallStoreStatus> {
        self.0.status()
    }

    pub fn catalog_updates(&mut self, detected_brave: Option<&str>) -> Result<Vec<CatalogUpdate>> {
        self.0.catalog_updates(detected_brave)
    }
}

/// Complete release verification for a trusted publisher/importer, using its
/// own pinned-root cache. The test-catalogue type cannot be converted into
/// a verified release catalogue.
pub struct ReleaseVerifier(OfflineVerifier);

impl ReleaseVerifier {
    pub fn initialize(directory: &Path, root: ReleaseRoot) -> Result<Self> {
        OfflineVerifier::initialize_profile(directory, root.0, Profile::Release).map(Self)
    }

    pub fn open(directory: &Path, root: ReleaseRoot) -> Result<Self> {
        OfflineVerifier::open_profile(directory, root.0, Profile::Release).map(Self)
    }

    pub fn recover_unchanged(directory: &Path, root: ReleaseRoot) -> Result<Self> {
        OfflineVerifier::recover_profile(directory, root.0, Profile::Release).map(Self)
    }

    pub fn cache_binding(&self) -> Result<crate::CacheBinding> {
        self.0.cache_binding()
    }

    pub async fn verify_complete_release_catalog(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<ReleaseCatalogRefresh> {
        let (revocations, verified) = self
            .0
            .verify_complete_profile_catalog(files)
            .await?
            .into_parts();
        Ok(ReleaseCatalogRefresh {
            revocations,
            catalog: verified.map(VerifiedReleaseCatalog),
        })
    }
}

pub struct ReleaseCatalogRefresh {
    revocations: AuthenticatedRevocations,
    catalog: Result<VerifiedReleaseCatalog>,
}

impl ReleaseCatalogRefresh {
    pub fn into_parts(self) -> (AuthenticatedRevocations, Result<VerifiedReleaseCatalog>) {
        (self.revocations, self.catalog)
    }
}

pub struct VerifiedReleaseCatalog(VerifiedTestCatalog);

impl VerifiedReleaseCatalog {
    pub fn revision(&self) -> u64 {
        self.0.revision()
    }
    pub fn root_version(&self) -> u64 {
        self.0.root_version()
    }
    pub fn index_sha256(&self) -> &str {
        self.0.index_sha256()
    }
    pub fn verified_at(&self) -> Timestamp {
        self.0.verified_at()
    }
    pub fn expires_at(&self) -> Timestamp {
        self.0.expires_at()
    }
    pub fn entries(&self) -> &[VerifiedCatalogEntry] {
        self.0.entries()
    }
    pub fn cache_instance_id(&self) -> &str {
        self.0.cache_instance_id()
    }
    pub fn checkpoint_revision(&self) -> u64 {
        self.0.checkpoint_revision()
    }
}
