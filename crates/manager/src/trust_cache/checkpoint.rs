//! Atomic, versioned integrity checkpoint for one local trust cache.

use super::inventory::{self, FileRecord};
use crate::{
    digest, fail, read_bounded, regular_file, stage_file, sync_directory, valid_digest,
    verify_snapshot, Result, Snapshot,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, path::Path};

const FILE_NAME: &str = "checkpoint.json";
const SCHEMA_VERSION: u32 = 2;
// A canonical UTF-8 JSON index may double in size when escaped as a string.
const MAX_CHECKPOINT_BYTES: usize = 512 * 1024 + 2 * MAX_CATALOG_BYTES;
const MAX_CATALOG_BYTES: usize = 1024 * 1024;
const MAX_REVOKED: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Checkpoint {
    schema_version: u32,
    pub(super) revision: u64,
    pub(super) pin_sha256: String,
    pub(super) cache_instance_id: String,
    pub(super) files: Vec<FileRecord>,
    pub(super) revoked_sha256: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) catalog: Option<CachedCatalog>,
}

/// Last catalog validated by the trusted native verifier and committed with
/// its metadata. These bytes provide display data only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachedCatalog {
    index: String,
    verified_at: String,
    expires_at: String,
    cache_revision: u64,
}

impl CachedCatalog {
    pub(super) fn new(index: String, verified_at: String, expires_at: String) -> Self {
        Self {
            index,
            verified_at,
            expires_at,
            cache_revision: 0,
        }
    }

    pub fn index(&self) -> &str {
        &self.index
    }
    pub fn verified_at(&self) -> &str {
        &self.verified_at
    }
    pub fn expires_at(&self) -> &str {
        &self.expires_at
    }
    pub fn cache_revision(&self) -> u64 {
        self.cache_revision
    }

    fn validate(&self, checkpoint_revision: u64) -> Result<()> {
        if self.index.is_empty()
            || self.index.len() > MAX_CATALOG_BYTES
            || !(2..=checkpoint_revision).contains(&self.cache_revision)
            || [&self.verified_at, &self.expires_at]
                .into_iter()
                .any(|time| {
                    time.is_empty() || time.len() > 40 || time.chars().any(char::is_control)
                })
        {
            return Err(fail("invalid protected catalog checkpoint"));
        }
        Ok(())
    }
}

impl Checkpoint {
    pub(super) fn initial(pin_sha256: String, cache_instance_id: String) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            revision: 1,
            pin_sha256,
            cache_instance_id,
            files: Vec::new(),
            revoked_sha256: Vec::new(),
            catalog: None,
        }
    }

    pub(super) fn advanced(
        &self,
        files: Vec<FileRecord>,
        revoked: &[String],
        catalog: Option<CachedCatalog>,
    ) -> Result<Self> {
        if revoked.len() > MAX_REVOKED || revoked.iter().any(|hash| !valid_digest(hash)) {
            return Err(fail("invalid verified revocation input"));
        }
        let revoked_sha256: BTreeSet<_> =
            self.revoked_sha256.iter().chain(revoked).cloned().collect();
        if revoked_sha256.len() > MAX_REVOKED {
            return Err(fail("trust revocation capacity exhausted"));
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| fail("trust checkpoint revision exhausted"))?;
        let catalog = catalog
            .map(|mut record| {
                record.cache_revision = revision;
                record
            })
            .or_else(|| self.catalog.clone());
        let next = Self {
            schema_version: SCHEMA_VERSION,
            revision,
            pin_sha256: self.pin_sha256.clone(),
            cache_instance_id: self.cache_instance_id.clone(),
            files,
            revoked_sha256: revoked_sha256.into_iter().collect(),
            catalog,
        };
        next.validate()?;
        Ok(next)
    }

    fn validate(&self) -> Result<()> {
        if self.schema_version != SCHEMA_VERSION
            || self.revision == 0
            || !valid_digest(&self.pin_sha256)
            || !super::identity::valid(&self.cache_instance_id)
            || self.revoked_sha256.len() > MAX_REVOKED
            || self.revoked_sha256.iter().any(|hash| !valid_digest(hash))
            || self
                .revoked_sha256
                .windows(2)
                .any(|pair| pair[0] >= pair[1])
            || (self.revision == 1 && (!self.files.is_empty() || !self.revoked_sha256.is_empty()))
        {
            return Err(fail("invalid trust checkpoint"));
        }
        if let Some(record) = &self.catalog {
            record.validate(self.revision)?;
        }
        inventory::validate(&self.files, self.revision > 1)
    }

    pub(super) fn marker(&self) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self).map_err(|_| fail("cannot encode trust checkpoint"))?;
        Ok(digest(&bytes).into_bytes())
    }
}

pub(super) fn read(root: &Path) -> Result<Checkpoint> {
    let bytes = read_bounded(&root.join(FILE_NAME), MAX_CHECKPOINT_BYTES)?;
    let snapshot: Snapshot<Checkpoint> =
        serde_json::from_slice(&bytes).map_err(|_| fail("invalid trust checkpoint envelope"))?;
    verify_snapshot(&snapshot)?;
    snapshot.state.validate()?;
    Ok(snapshot.state)
}

pub(super) fn write(root: &Path, state: &Checkpoint, initial: bool) -> Result<()> {
    state.validate()?;
    let payload = serde_json::to_vec(state).map_err(|_| fail("cannot encode trust checkpoint"))?;
    let bytes = serde_json::to_vec(&Snapshot {
        state,
        sha256: digest(&payload),
    })
    .map_err(|_| fail("cannot encode trust checkpoint envelope"))?;
    if bytes.len() > MAX_CHECKPOINT_BYTES {
        return Err(fail("trust checkpoint exceeds size bound"));
    }
    let target = root.join(FILE_NAME);
    let pending = stage_file(root, &bytes)?;
    if initial {
        fs::hard_link(&pending.0, &target)
            .map_err(|_| fail("cannot initialize trust checkpoint"))?;
    } else {
        regular_file(&target)?;
        let result = fs::rename(&pending.0, &target);
        #[cfg(windows)]
        crate::windows_snapshot::finish_replace(root, &pending.0, &target, result)
            .map_err(|_| fail("cannot commit trust checkpoint"))?;
        #[cfg(not(windows))]
        result.map_err(|_| fail("cannot commit trust checkpoint"))?;
    }
    sync_directory(root)
}
