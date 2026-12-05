//! Verify signed test catalogs and install exact packages in a disabled state.
//! Catalog metadata comes from an offline fixture or the fixed marketplace origin.
#![forbid(unsafe_code)]

mod cache;
mod catalog;
mod install;
mod marketplace;
mod metadata;
mod mirror;
mod selected_target;
mod selection;
mod strict_json;
mod targets;

pub use catalog::{
    AuthorClaim, AuthorCompatibility, AuthorListing, AuthorRole, CatalogEntry, CatalogSignature,
    CatalogSnapshot, CatalogStatus, CatalogUpdate, Category, InstalledCatalogMod,
    OfflineCatalogView, TestCatalogReview, TestCompatibility, UpdateFinding,
};
#[cfg(all(windows, feature = "isolated-tab-preview"))]
pub use install::RuntimeTabFixture;
pub use install::{
    InstallRequest, InstallReview, InstallStoreStatus, IsolatedPreviewLease, OfflineInstallStore,
    PackageReview, PreviewLeaseRequest, RemovalReview, RemoveRequest, StoredTestPackage,
};
pub use marketplace::MarketplacePackages;
pub use selected_target::VerifiedTestPackage;
pub use selection::{InstalledFloor, PackageRequest};

use bms_manager::trust_cache::TrustCache;
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt, path::Path};
use tough::{ExpirationEnforcement, Limits, Repository, RepositoryLoader};
use url::Url;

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
    root_version: u64,
    cache_revision: u64,
    revoked_sha256: Vec<String>,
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
        self.root_version
    }
    pub fn cache_revision(&self) -> u64 {
        self.cache_revision
    }
    pub fn revoked_sha256(&self) -> &[String] {
        &self.revoked_sha256
    }
}

/// Exclusive offline verifier bound to a trusted out-of-band root and a
/// dedicated protected cache. No network transport or arbitrary target path.
pub struct OfflineVerifier {
    cache: TrustCache,
    pin: Vec<u8>,
    last_catalog: Option<CatalogSnapshot>,
    catalog_problem: Option<VerifyError>,
}

impl OfflineVerifier {
    pub fn initialize(directory: &Path, pin: Vec<u8>) -> Result<Self> {
        metadata::root(&pin)?;
        let cache = TrustCache::initialize(directory, &pin).map_err(manager_error)?;
        Ok(Self::from_cache(cache, pin))
    }

    pub fn open(directory: &Path, pin: Vec<u8>) -> Result<Self> {
        metadata::root(&pin)?;
        let cache = TrustCache::open(directory, &pin).map_err(manager_error)?;
        Ok(Self::from_cache(cache, pin))
    }

    fn recover_unchanged(directory: &Path, pin: Vec<u8>) -> Result<Self> {
        metadata::root(&pin)?;
        let cache = TrustCache::recover_unchanged(directory, &pin).map_err(manager_error)?;
        Ok(Self::from_cache(cache, pin))
    }

    fn from_cache(cache: TrustCache, pin: Vec<u8>) -> Self {
        Self {
            cache,
            pin,
            last_catalog: None,
            catalog_problem: None,
        }
    }

    /// Read and authenticate an immutable offline fixture using upstream TUF.
    /// A failed metadata/policy refresh remains blocked for explicit recovery.
    /// Once policy is authenticated, remember it even if the index is absent
    /// or invalid. Never return bytes until the durable checkpoint commits.
    pub async fn refresh(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<AuthenticatedIndex> {
        self.refresh_inner(files, None, false, None)
            .await
            .map(|(index, _)| index)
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
        self.refresh_inner(files, Some(request), persist_catalog, marketplace)
            .await?
            .1
            .ok_or_else(|| refuse("selected package not verified"))
    }

    async fn refresh_inner(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        request: Option<&PackageRequest>,
        persist_catalog: bool,
        marketplace: Option<&marketplace::MarketplacePackages>,
    ) -> Result<(AuthenticatedIndex, Option<VerifiedTestPackage>)> {
        let mirror = mirror::Mirror::new(files)?;
        let previous = self.cache.summary().map_err(manager_error)?;
        let initialized = previous.revision > 1;
        let refresh = self.cache.begin_refresh().map_err(manager_error)?;
        let directory = refresh.metadata_dir();
        let prior = cache::Prior::load(&directory, &self.pin, initialized)?;
        let repo = load(&prior.root, &directory, mirror.clone()).await?;
        mirror.ensure_healthy()?;
        check_repository(&repo)?;
        prior.check_after(&directory)?;
        let root_version = repo.root().signed.version.get();
        let revoked = targets::revocations(&repo).await?;
        mirror.ensure_healthy()?;
        let mut all_revoked = previous.revoked_sha256;
        all_revoked.extend(revoked.iter().cloned());
        let checked: Result<_> = async {
            let index = targets::index(&repo).await?;
            mirror.ensure_healthy()?;
            let package = if let Some(request) = request {
                let selected = request.select(&index, &all_revoked)?;
                Some(selected_target::read(&repo, &mirror, selected, marketplace).await?)
            } else {
                None
            };
            mirror.ensure_healthy()?;
            let record = if persist_catalog {
                all_revoked.sort_unstable();
                catalog::parse_index(&index.bytes, Some(&repo), &all_revoked)?;
                let expiry = check_repository(&repo)?;
                let verified_at = Timestamp::now();
                if verified_at >= expiry {
                    return Err(refuse("signed catalog metadata expired"));
                }
                let text = std::str::from_utf8(&index.bytes)
                    .map_err(|_| refuse("authenticated index is not UTF-8"))?;
                Some((text.to_owned(), verified_at.to_string(), expiry.to_string()))
            } else {
                check_repository(&repo)?;
                None
            };
            Ok((index, package, record))
        }
        .await;
        drop(repo);
        prior.check_after(&directory)?;
        let state = match &checked {
            Ok((_, _, Some((text, verified_at, expires_at)))) => refresh.commit_catalog(
                &revoked,
                text.clone(),
                verified_at.clone(),
                expires_at.clone(),
            ),
            _ => refresh.commit(&revoked),
        }
        .map_err(manager_error)?;
        // A refused selected package must not erase newly learned revocations.
        let (index, package, _) = checked?;
        Ok((
            AuthenticatedIndex {
                index,
                root_version,
                cache_revision: state.revision,
                revoked_sha256: state.revoked_sha256,
            },
            package,
        ))
    }
}

async fn load(root: &[u8], directory: &Path, mirror: mirror::Mirror) -> Result<Repository> {
    let url = |suffix: &str| {
        Url::parse(&format!("{}{suffix}/", mirror::ORIGIN))
            .map_err(|_| refuse("invalid fixed verifier origin"))
    };
    let limits = Limits {
        max_root_size: metadata::MAX_METADATA as u64,
        max_timestamp_size: metadata::MAX_METADATA as u64,
        max_snapshot_size: metadata::MAX_METADATA as u64,
        max_targets_size: metadata::MAX_METADATA as u64,
        max_root_updates: metadata::MAX_ROOT_UPDATES,
    };
    RepositoryLoader::new(&root, url("metadata")?, url("targets")?)
        .transport(mirror)
        .limits(limits)
        .datastore(directory)
        .expiration_enforcement(ExpirationEnforcement::Safe)
        .load()
        .await
        .map_err(|_| refuse("TUF metadata verification failed"))
}

fn check_repository(repo: &Repository) -> Result<Timestamp> {
    let now = Timestamp::now();
    let mut expiry = repo
        .root()
        .signed
        .expires
        .min(repo.timestamp().signed.expires)
        .min(repo.snapshot().signed.expires)
        .min(repo.targets().signed.expires);
    if !repo.root().signed.consistent_snapshot || expiry <= now {
        return Err(refuse("expired or unsupported authenticated repository"));
    }
    if let Some(delegations) = &repo.targets().signed.delegations {
        for role in &delegations.roles {
            let loaded = role
                .targets
                .as_ref()
                .ok_or_else(|| refuse("delegated role was not authenticated"))?;
            if loaded.signed.expires <= now || loaded.signed.delegations.is_some() {
                return Err(refuse("expired or unsupported delegated role"));
            }
            expiry = expiry.min(loaded.signed.expires);
        }
    }
    Ok(expiry)
}
