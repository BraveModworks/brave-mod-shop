//! Protected local datastore transaction for a future native TUF verifier.
//!
//! Only the trusted Rust host may open this cache or commit verifier output.
//! It supplies an out-of-band authenticated root, performs TUF verification,
//! and validates revocation policy. This module is storage, not a verifier,
//! signed catalog client, package installer, or webview IPC endpoint.

mod checkpoint;
mod identity;
mod inventory;

use crate::{
    digest, fail, lock_store, read_bounded, regular_directory, stage_file, sync_directory, Result,
    StoreLock,
};
pub use checkpoint::CachedCatalog;
use checkpoint::Checkpoint;
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

const METADATA_DIR: &str = "metadata";
const PENDING: &str = "refresh.pending";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustCacheSummary {
    pub revision: u64,
    pub revoked_sha256: Vec<String>,
    binding: CacheBinding,
}

impl TrustCacheSummary {
    pub fn binding(&self) -> &CacheBinding {
        &self.binding
    }
}

/// Read-only identity of one validated, durably committed local checkpoint.
/// This is not a signature, freshness assertion or production authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheBinding {
    cache_instance_id: String,
    checkpoint_revision: u64,
}

impl CacheBinding {
    pub fn cache_instance_id(&self) -> &str {
        &self.cache_instance_id
    }

    pub fn checkpoint_revision(&self) -> u64 {
        self.checkpoint_revision
    }
}

pub struct TrustCache {
    root: PathBuf,
    _lock: StoreLock,
    state: Checkpoint,
    faulted: bool,
}

/// An exclusive refresh scope. Dropping it without an explicit successful
/// commit or unchanged abort deliberately leaves a durable recovery blocker.
#[must_use = "finish the verified refresh or leave it blocked for recovery"]
pub struct Refresh<'a> {
    cache: &'a mut TrustCache,
}

fn validate_root(root: &Path) -> Result<()> {
    if root
        .components()
        .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(fail("trust directory must not contain parent traversal"));
    }
    regular_directory(root)
}

fn pin_digest(root_pin: &[u8]) -> Result<String> {
    if root_pin.is_empty() || root_pin.len() > inventory::MAX_FILE_BYTES {
        return Err(fail("invalid out-of-band root size"));
    }
    Ok(digest(root_pin))
}

fn require_no_pending(root: &Path) -> Result<()> {
    match fs::symlink_metadata(root.join(PENDING)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err(fail(
            "trust refresh interrupted; explicit recovery required",
        )),
    }
}

impl TrustCache {
    /// Explicit first use in an existing empty, host-owned directory.
    /// Never bootstrap an existing or incomplete cache.
    pub fn initialize(root: &Path, root_pin: &[u8]) -> Result<Self> {
        validate_root(root)?;
        let pin = pin_digest(root_pin)?;
        if fs::read_dir(root)
            .map_err(|_| fail("cannot inspect trust cache directory"))?
            .next()
            .is_some()
        {
            return Err(fail("new trust cache must be empty"));
        }
        let lock = lock_store(root, true)?;
        fs::create_dir(root.join(METADATA_DIR))
            .map_err(|_| fail("cannot initialize trust metadata directory"))?;
        let state = Checkpoint::initial(pin, identity::initialize(root)?);
        checkpoint::write(root, &state, true)?;
        Ok(Self::from_state(root, lock, state))
    }

    /// Refuse missing, changed, corrupt, interrupted or differently pinned
    /// state. Never let the verifier interpret damage as a new installation.
    pub fn open(root: &Path, root_pin: &[u8]) -> Result<Self> {
        let cache = Self::open_bound(root, root_pin)?;
        cache.verify_current()?;
        Ok(cache)
    }

    /// Explicitly clear an interrupted refresh after restart only if the
    /// marker and the complete metadata inventory match the pinned checkpoint.
    /// This leaves the checkpoint, including all learned revocations, intact.
    pub fn recover_unchanged(root: &Path, root_pin: &[u8]) -> Result<Self> {
        let mut cache = Self::open_bound(root, root_pin)?;
        cache.faulted = true;
        Refresh { cache: &mut cache }.abort_unchanged()?;
        Ok(cache)
    }

    fn open_bound(root: &Path, root_pin: &[u8]) -> Result<Self> {
        validate_root(root)?;
        let pin = pin_digest(root_pin)?;
        let lock = lock_store(root, false)?;
        let state = checkpoint::read(root)?;
        if state.pin_sha256 != pin {
            return Err(fail("trust cache belongs to a different pinned root"));
        }
        identity::verify(root, &state.cache_instance_id)?;
        Ok(Self::from_state(root, lock, state))
    }

    fn from_state(root: &Path, lock: StoreLock, state: Checkpoint) -> Self {
        Self {
            root: root.to_owned(),
            _lock: lock,
            state,
            faulted: false,
        }
    }

    fn verify_checkpoint(&self) -> Result<()> {
        validate_root(&self.root)?;
        if checkpoint::read(&self.root)? != self.state {
            return Err(fail("trust checkpoint changed outside this writer"));
        }
        identity::verify(&self.root, &self.state.cache_instance_id)
    }

    fn verify_inventory(&self) -> Result<()> {
        let actual = inventory::collect(&self.root.join(METADATA_DIR), self.state.revision > 1)?;
        if actual != self.state.files {
            return Err(fail("cached trust metadata differs from checkpoint"));
        }
        Ok(())
    }

    fn verify_current(&self) -> Result<()> {
        if self.faulted {
            return Err(fail("trust cache requires recovery or reopen"));
        }
        self.verify_checkpoint()?;
        require_no_pending(&self.root)?;
        self.verify_inventory()
    }

    /// Cached integrity and known revocations only; not current authorization.
    pub fn summary(&self) -> Result<TrustCacheSummary> {
        Ok(TrustCacheSummary {
            binding: self.binding()?,
            revision: self.state.revision,
            revoked_sha256: self.state.revoked_sha256.clone(),
        })
    }

    /// Validate the complete current checkpoint before returning its binding.
    pub fn binding(&self) -> Result<CacheBinding> {
        self.verify_current()?;
        Ok(CacheBinding {
            cache_instance_id: self.state.cache_instance_id.clone(),
            checkpoint_revision: self.state.revision,
        })
    }

    /// Read a validated checkpoint and the optional reviewed catalog stored in it.
    pub fn catalog(&self) -> Result<(TrustCacheSummary, Option<&CachedCatalog>)> {
        Ok((self.summary()?, self.state.catalog.as_ref()))
    }

    /// Read the verified cached `root.json` bytes once initialized (revision > 1),
    /// or `None` on an uninitialized cache so callers fall back to the out-of-band pin.
    pub fn cached_root_bytes(&self) -> Result<Option<Vec<u8>>> {
        self.verify_current()?;
        if self.state.revision <= 1 {
            return Ok(None);
        }
        let path = self.root.join(METADATA_DIR).join("root.json");
        read_bounded(&path, inventory::MAX_FILE_BYTES).map(Some)
    }

    /// Publish and flush an interruption marker before the non-atomic
    /// verifier datastore can be touched.
    pub fn begin_refresh(&mut self) -> Result<Refresh<'_>> {
        if let Err(error) = self.verify_current() {
            self.faulted = true;
            return Err(error);
        }
        self.faulted = true;
        let marker = stage_file(&self.root, &self.state.marker()?)?;
        fs::hard_link(&marker.0, self.root.join(PENDING))
            .map_err(|_| fail("cannot publish trust refresh marker"))?;
        sync_directory(&self.root)?;
        Ok(Refresh { cache: self })
    }
}

impl Refresh<'_> {
    /// Pass this path only to the trusted verifier's datastore configuration.
    pub fn metadata_dir(&self) -> PathBuf {
        self.cache.root.join(METADATA_DIR)
    }

    fn verify_marker(&self) -> Result<()> {
        self.cache.verify_checkpoint()?;
        let marker = read_bounded(&self.cache.root.join(PENDING), 64)?;
        if marker != self.cache.state.marker()? {
            return Err(fail("trust refresh marker changed"));
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        let pending = self.cache.root.join(PENDING);
        #[cfg(windows)]
        let removed = crate::windows_snapshot::remove_file_with_retry(&pending);
        #[cfg(not(windows))]
        let removed = fs::remove_file(&pending);
        removed.map_err(|_| fail("cannot clear trust refresh marker"))?;
        sync_directory(&self.cache.root)?;
        self.cache.faulted = false;
        Ok(())
    }

    /// Call only after the trusted verifier has completed a successful TUF
    /// refresh and verified the top-level revocation policy. No signature or
    /// expiry decisions are made here. The complete role inventory and
    /// monotonic union of previously verified revocations commit together.
    pub fn commit(self, verified_revocations: &[String]) -> Result<TrustCacheSummary> {
        self.commit_inner(verified_revocations, None)
    }

    /// Use only after validating index bytes, presentation and delegated target
    /// bindings in the same authenticated refresh as the supplied policy.
    pub fn commit_catalog(
        self,
        verified_revocations: &[String],
        index: String,
        verified_at: String,
        expires_at: String,
    ) -> Result<TrustCacheSummary> {
        self.commit_inner(
            verified_revocations,
            Some(CachedCatalog::new(index, verified_at, expires_at)),
        )
    }

    fn commit_inner(
        mut self,
        verified_revocations: &[String],
        catalog: Option<CachedCatalog>,
    ) -> Result<TrustCacheSummary> {
        self.verify_marker()?;
        let files = inventory::seal(&self.metadata_dir())?;
        let next = self
            .cache
            .state
            .advanced(files, verified_revocations, catalog)?;
        checkpoint::write(&self.cache.root, &next, false)?;
        self.cache.state = next;
        self.finish()?;
        self.cache.summary()
    }

    /// Permit a normal retry only if the entire previous datastore is still
    /// byte-identical. Never discard verified intermediate metadata on failure.
    pub fn abort_unchanged(mut self) -> Result<()> {
        self.verify_marker()?;
        self.cache.verify_inventory()?;
        self.finish()
    }
}
