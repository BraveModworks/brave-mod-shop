//! Versioned, local application preferences, separate from preview objects.
//!
//! The trusted Rust host supplies an existing, dedicated, application-owned
//! directory. No caller-supplied path, network operation, native activation,
//! signature bypass, or profile access is part of the preference wire contract.

mod model;
pub use model::*;

use crate::{
    digest, fail, lock_store, read_bounded, regular_directory, regular_file, stage_file,
    sync_directory, verify_snapshot, Result, Snapshot, StoreLock,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

const FILE_NAME: &str = "preferences.json";
const SCHEMA_VERSION: u32 = 1;
const MAX_BYTES: usize = 16 * 1024;
// All values sent over JSON IPC must be exact JavaScript integers.
const MAX_REVISION: u64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreferenceSnapshot {
    schema_version: u32,
    pub revision: u64,
    pub preferences: Preferences,
}

impl PreferenceSnapshot {
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

pub struct PreferenceStore {
    root: PathBuf,
    _lock: StoreLock,
    state: PreferenceSnapshot,
    faulted: bool,
}

fn validate_root(root: &Path) -> Result<()> {
    if root.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(fail(
            "preference directory must not contain parent traversal",
        ));
    }
    regular_directory(root)
}

fn validate_state(state: &PreferenceSnapshot) -> Result<()> {
    if state.schema_version != SCHEMA_VERSION || !(1..=MAX_REVISION).contains(&state.revision) {
        return Err(fail("unsupported or invalid preference snapshot"));
    }
    Ok(())
}

fn read_state(root: &Path) -> Result<PreferenceSnapshot> {
    let bytes = read_bounded(&root.join(FILE_NAME), MAX_BYTES)?;
    let snapshot: Snapshot<PreferenceSnapshot> =
        serde_json::from_slice(&bytes).map_err(|_| fail("invalid preference snapshot"))?;
    verify_snapshot(&snapshot)?;
    validate_state(&snapshot.state)?;
    Ok(snapshot.state)
}

fn write_state(root: &Path, state: &PreferenceSnapshot, initial: bool) -> Result<()> {
    validate_state(state)?;
    let payload = serde_json::to_vec(state).map_err(|_| fail("cannot serialize preferences"))?;
    let bytes = serde_json::to_vec(&Snapshot {
        state: state.clone(),
        sha256: digest(&payload),
    })
    .map_err(|_| fail("cannot serialize preference snapshot"))?;
    if bytes.len() > MAX_BYTES {
        return Err(fail("preference snapshot exceeds size bound"));
    }
    let target = root.join(FILE_NAME);
    let pending = stage_file(root, &bytes)?;
    if initial {
        fs::hard_link(&pending.0, &target).map_err(|_| fail("cannot initialize preferences"))?;
    } else {
        regular_file(&target)?;
        let result = fs::rename(&pending.0, &target);
        #[cfg(windows)]
        crate::windows_snapshot::finish_replace(root, &pending.0, &target, result)
            .map_err(|_| fail("cannot commit preferences"))?;
        #[cfg(not(windows))]
        result.map_err(|_| fail("cannot commit preferences"))?;
    }
    sync_directory(root)
}

impl PreferenceStore {
    /// Explicit first use; never overwrite an existing or partially initialized store.
    pub fn initialize(root: &Path) -> Result<Self> {
        validate_root(root)?;
        if fs::read_dir(root)
            .map_err(|_| fail("cannot inspect preference directory"))?
            .next()
            .is_some()
        {
            return Err(fail("new preference directory must be empty"));
        }
        let lock = lock_store(root, true)?;
        let state = PreferenceSnapshot {
            schema_version: SCHEMA_VERSION,
            revision: 1,
            preferences: Preferences::default(),
        };
        write_state(root, &state, true)?;
        Ok(Self::from_state(root, lock, state))
    }

    /// Reopen only a complete, valid snapshot. Missing/corrupt state is an error.
    pub fn open(root: &Path) -> Result<Self> {
        validate_root(root)?;
        let lock = lock_store(root, false)?;
        let state = read_state(root)?;
        Ok(Self::from_state(root, lock, state))
    }

    fn from_state(root: &Path, lock: StoreLock, state: PreferenceSnapshot) -> Self {
        Self {
            root: root.to_owned(),
            _lock: lock,
            state,
            faulted: false,
        }
    }

    /// Check durable state before returning data. No silent fallback to defaults.
    pub fn snapshot(&self) -> Result<PreferenceSnapshot> {
        self.verify_current()?;
        Ok(self.state.clone())
    }

    fn verify_current(&self) -> Result<()> {
        if self.faulted {
            return Err(fail("preference store must be reopened"));
        }
        validate_root(&self.root)?;
        if read_state(&self.root)? != self.state {
            return Err(fail("preference snapshot changed outside this writer"));
        }
        Ok(())
    }

    /// Compare-and-swap prevents a stale webview or concurrent UI action from
    /// overwriting a later edit. Persist before returning the new revision.
    pub fn replace(
        &mut self,
        expected_revision: u64,
        preferences: Preferences,
    ) -> Result<PreferenceSnapshot> {
        if let Err(error) = self.verify_current() {
            self.faulted = true;
            return Err(error);
        }
        if expected_revision != self.state.revision {
            return Err(fail("stale preference revision"));
        }
        if preferences == self.state.preferences {
            return Ok(self.state.clone());
        }
        let revision = self
            .state
            .revision
            .checked_add(1)
            .filter(|revision| *revision <= MAX_REVISION)
            .ok_or_else(|| fail("preference revision exhausted"))?;
        let next = PreferenceSnapshot {
            schema_version: SCHEMA_VERSION,
            revision,
            preferences,
        };
        if let Err(error) = write_state(&self.root, &next, false) {
            self.faulted = true;
            return Err(error);
        }
        self.state = next;
        Ok(self.state.clone())
    }

    /// Reset settings only. This cannot delete any mod, package floor, cache,
    /// signing key, log, or browser data.
    pub fn reset(
        &mut self,
        expected_revision: u64,
        group: ResetGroup,
    ) -> Result<PreferenceSnapshot> {
        let mut preferences = self.state.preferences.clone();
        match group {
            ResetGroup::Appearance => preferences.appearance = AppearancePreferences::default(),
            ResetGroup::Updates => preferences.updates = UpdatePreferences::default(),
            ResetGroup::All => preferences = Preferences::default(),
        }
        self.replace(expected_revision, preferences)
    }
}
