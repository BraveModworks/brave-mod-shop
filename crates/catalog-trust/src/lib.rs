//! Verify pinned test and release catalogs and install exact packages in a disabled state.
//! Catalog metadata comes from an offline fixture or the fixed marketplace origin.
#![forbid(unsafe_code)]

mod cache;
mod catalog;
mod complete_catalog;
mod install;
mod marketplace;
mod metadata;
mod mirror;
mod release;
mod release_profile;
mod selected_target;
mod selection;
mod strict_json;
mod targets;

pub use catalog::{
    AuthorClaim, AuthorCompatibility, AuthorListing, AuthorRole, CatalogEntry, CatalogSignature,
    CatalogSnapshot, CatalogStatus, CatalogUpdate, Category, InstalledCatalogMod,
    OfflineCatalogView, TestCatalogReview, TestCompatibility, UpdateFinding,
};
pub use complete_catalog::{
    AuthenticatedRevocations, CompleteCatalogRefresh, VerifiedCatalogEntry, VerifiedTestCatalog,
};
#[cfg(all(windows, feature = "isolated-tab-preview"))]
pub use install::RuntimeTabFixture;
pub use install::{
    InstallRequest, InstallReview, InstallStoreStatus, IsolatedPreviewLease, OfflineInstallStore,
    PackageReview, PreviewLeaseRequest, RemovalReview, RemoveRequest, StoredTestPackage,
};
pub use marketplace::MarketplacePackages;
pub use release::{
    ReleaseCatalogRefresh, ReleaseInstallStore, ReleaseRoot, ReleaseVerifier,
    VerifiedReleaseCatalog,
};
pub use selected_target::VerifiedTestPackage;
pub use selection::{review::ReviewedProvenance, InstalledFloor, PackageRequest};

pub use bms_manager::trust_cache::CacheBinding;
use bms_manager::trust_cache::TrustCache;
use jiff::Timestamp;
use release_profile::Profile;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt, path::Path};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError(&'static str);

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for VerifyError {}

type Result<T> = std::result::Result<T, VerifyError>;

fn refuse(message: &'static str) -> VerifyError {
    VerifyError(message)
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn valid_digest(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn manager_error(_: bms_manager::ManagerError) -> VerifyError {
    refuse("protected trust cache refused the operation")
}

/// Authenticated test-index bytes. No entry validation, permission grant or
/// cached authorization is implied. Do not render or install from this type.
pub struct AuthenticatedIndex {
    index: targets::Index,
    cache_revision: u64,
    revocations: AuthenticatedRevocations,
}

impl AuthenticatedIndex {
    pub fn bytes(&self) -> &[u8] {
        &self.index.bytes
    }
    pub fn sha256(&self) -> &str {
        &self.index.sha256
    }
    pub fn revision(&self) -> u64 {
        self.index.revision
    }
    pub fn root_version(&self) -> u64 {
        self.revocations.root_version()
    }
    pub fn cache_revision(&self) -> u64 {
        self.cache_revision
    }
    pub fn revoked_sha256(&self) -> &[String] {
        self.revocations.sha256()
    }
}

enum PackageCheck<'a> {
    None,
    Selected(&'a PackageRequest),
    Complete,
}

enum VerifiedContents {
    IndexOnly,
    Selected(VerifiedTestPackage),
    Complete(complete_catalog::CatalogData),
}

struct RefreshData {
    index: targets::Index,
    contents: VerifiedContents,
}

struct Refresh {
    revocations: AuthenticatedRevocations,
    cache_revision: u64,
    data: Result<RefreshData>,
}

/// Exclusive offline verifier bound to a trusted out-of-band root and a
/// dedicated protected cache. No network transport or arbitrary target path.
pub struct OfflineVerifier {
    cache: TrustCache,
    pin: Vec<u8>,
    profile: Profile,
    last_catalog: Option<CatalogSnapshot>,
    catalog_problem: Option<VerifyError>,
}

impl OfflineVerifier {
    pub fn initialize(directory: &Path, pin: Vec<u8>) -> Result<Self> {
        Self::initialize_profile(directory, pin, Profile::Test)
    }

    fn initialize_profile(directory: &Path, pin: Vec<u8>, profile: Profile) -> Result<Self> {
        profile.check_root(&pin)?;
        let cache =
            TrustCache::initialize(directory, &profile.cache_pin(&pin)).map_err(manager_error)?;
        Ok(Self::from_cache(cache, pin, profile))
    }

    pub fn open(directory: &Path, pin: Vec<u8>) -> Result<Self> {
        Self::open_profile(directory, pin, Profile::Test)
    }

    fn open_profile(directory: &Path, pin: Vec<u8>, profile: Profile) -> Result<Self> {
        profile.check_root(&pin)?;
        let cache = TrustCache::open(directory, &profile.cache_pin(&pin)).map_err(manager_error)?;
        Ok(Self::from_cache(cache, pin, profile))
    }

    fn recover_profile(directory: &Path, pin: Vec<u8>, profile: Profile) -> Result<Self> {
        profile.check_root(&pin)?;
        let cache = TrustCache::recover_unchanged(directory, &profile.cache_pin(&pin))
            .map_err(manager_error)?;
        Ok(Self::from_cache(cache, pin, profile))
    }

    fn from_cache(cache: TrustCache, pin: Vec<u8>, profile: Profile) -> Self {
        Self {
            cache,
            pin,
            profile,
            last_catalog: None,
            catalog_problem: None,
        }
    }

    /// Validate the local cache identity and committed checkpoint before a
    /// refresh. This is a staging correlation token, not current trust.
    pub fn cache_binding(&self) -> Result<CacheBinding> {
        self.cache.binding().map_err(manager_error)
    }

    /// Read and authenticate an immutable offline fixture using upstream TUF.
    /// A failed metadata/policy refresh remains blocked for explicit recovery.
    /// Once policy is authenticated, remember it even if the index is absent
    /// or invalid. Never return bytes until the durable checkpoint commits.
    pub async fn refresh(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<AuthenticatedIndex> {
        let refresh = self
            .refresh_inner(files, PackageCheck::None, false, None)
            .await?;
        Ok(AuthenticatedIndex {
            index: refresh.data?.index,
            cache_revision: refresh.cache_revision,
            revocations: refresh.revocations,
        })
    }

    /// Authenticate the current exact selection and its package bytes in one
    /// refresh. This returns test-only data, never an installed or active mod.
    pub async fn verify_selected_package(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        request: &PackageRequest,
    ) -> Result<VerifiedTestPackage> {
        self.verify_package(files, request, false, None).await
    }

    async fn verify_package(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        request: &PackageRequest,
        persist_catalog: bool,
        marketplace: Option<&marketplace::MarketplacePackages>,
    ) -> Result<VerifiedTestPackage> {
        request.validate()?;
        let refresh = self
            .refresh_inner(
                files,
                PackageCheck::Selected(request),
                persist_catalog,
                marketplace,
            )
            .await?;
        match refresh.data?.contents {
            VerifiedContents::Selected(package) => Ok(package),
            _ => Err(refuse("selected package not verified")),
        }
    }

    async fn refresh_inner(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        package_check: PackageCheck<'_>,
        persist_catalog: bool,
        marketplace: Option<&marketplace::MarketplacePackages>,
    ) -> Result<Refresh> {
        let mirror = mirror::Mirror::new(files, self.profile)?;
        let previous = self.cache.summary().map_err(manager_error)?;
        let initialized = previous.revision > 1;
        let refresh = self.cache.begin_refresh().map_err(manager_error)?;
        let directory = refresh.metadata_dir();
        let prior = cache::Prior::load(&directory, &self.pin, initialized)?;
        self.profile.check_root(&prior.root)?;
        let repo = metadata::load(&prior.root, &directory, mirror.clone()).await?;
        mirror.ensure_healthy()?;
        metadata::check_repository(&repo)?;
        self.profile.check_repository(&repo)?;
        prior.check_after(&directory)?;
        let root_version = repo.root().signed.version.get();
        let revision = repo.targets().signed.version.get();
        let revoked = targets::revocations(&repo).await?;
        mirror.ensure_healthy()?;
        let mut all_revoked = previous.revoked_sha256;
        all_revoked.extend(revoked.iter().cloned());
        all_revoked.sort_unstable();
        all_revoked.dedup();
        let checked: Result<_> = async {
            let index = targets::index(&repo, self.profile).await?;
            mirror.ensure_healthy()?;
            let contents = match package_check {
                PackageCheck::None => VerifiedContents::IndexOnly,
                PackageCheck::Selected(request) => {
                    let selected = request.select(&index, &all_revoked, self.profile)?;
                    let package =
                        selected_target::read(&repo, &mirror, selected, marketplace).await?;
                    VerifiedContents::Selected(package)
                }
                PackageCheck::Complete => VerifiedContents::Complete(
                    complete_catalog::verify(&repo, &mirror, &index, &all_revoked, self.profile)
                        .await?,
                ),
            };
            mirror.ensure_healthy()?;
            let record = if persist_catalog {
                catalog::parse_index(&index.bytes, Some(&repo), &all_revoked, self.profile)?;
                let expiry = metadata::check_repository(&repo)?;
                let verified_at = Timestamp::now();
                if verified_at >= expiry {
                    return Err(refuse("signed catalog metadata expired"));
                }
                let text = std::str::from_utf8(&index.bytes)
                    .map_err(|_| refuse("authenticated index is not UTF-8"))?;
                Some((text.to_owned(), verified_at.to_string(), expiry.to_string()))
            } else {
                metadata::check_repository(&repo)?;
                None
            };
            Ok((RefreshData { index, contents }, record))
        }
        .await;
        drop(repo);
        prior.check_after(&directory)?;
        let state = match &checked {
            Ok((_, Some((text, verified_at, expires_at)))) => refresh.commit_catalog(
                &revoked,
                text.clone(),
                verified_at.clone(),
                expires_at.clone(),
            ),
            _ => refresh.commit(&revoked),
        }
        .map_err(manager_error)?;
        // Return authenticated denials even when the index or a package failed.
        Ok(Refresh {
            revocations: AuthenticatedRevocations {
                revision,
                root_version,
                root_sha256: digest(&self.pin),
                binding: state.binding().clone(),
                sha256: state.revoked_sha256,
            },
            cache_revision: state.revision,
            data: checked.map(|(data, _)| data),
        })
    }
}
