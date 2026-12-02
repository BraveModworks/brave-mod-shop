//! Durable local namespace bindings. Only the trusted host may enroll an
//! independently observed regular-profile incarnation; this is not attestation.
use super::{fail, PreviewManager, Result, State};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, num::NonZeroU64};

const MAX_PROFILE_HISTORY: usize = 128;

/// Stable, opaque, host-generated identifier for a profile incarnation.
/// Never use names, paths, process IDs, window handles, or guest-provided values.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProfileKey([u8; 16]);

impl ProfileKey {
    pub fn new(value: [u8; 16]) -> Result<Self> {
        if value == [0; 16] {
            return Err(fail("invalid profile identity"));
        }
        Ok(Self(value))
    }
}

/// Trusted host input only; not deserializable from IPC or mod data.
/// The caller must verify the actual browser profile and private state.
#[derive(Clone, Copy)]
pub enum ProfileContext {
    Regular(ProfileKey),
    Private,
    Unverified,
}

impl ProfileContext {
    fn regular(self) -> Result<ProfileKey> {
        match self {
            Self::Regular(key) => ProfileKey::new(key.0),
            Self::Private | Self::Unverified => Err(fail("regular profile identity required")),
        }
    }
}

/// Local ordinal, never an authority token or a browser handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct ProfileId(NonZeroU64);

impl ProfileId {
    fn from_index(index: usize) -> Self {
        Self(NonZeroU64::new(index as u64 + 1).expect("bounded profile index"))
    }

    fn index(self) -> Option<usize> {
        usize::try_from(self.0.get() - 1).ok()
    }
}

/// History is append-only: retired keys cannot be re-enrolled, and an ordinal
/// cannot acquire another profile's saved values. Retirement clears settings.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProfileBinding {
    key: ProfileKey,
    retired: bool,
}

pub(super) fn validate(state: &State) -> Result<()> {
    if state.profiles.len() > MAX_PROFILE_HISTORY {
        return Err(fail("profile history limit reached"));
    }
    let mut keys = BTreeSet::new();
    for binding in &state.profiles {
        ProfileKey::new(binding.key.0)?;
        if !keys.insert(binding.key) {
            return Err(fail("duplicate profile identity"));
        }
    }
    let ids = state
        .overrides
        .iter()
        .filter_map(|s| s.profile)
        .chain(state.grouped_overrides.iter().filter_map(|s| s.profile));
    for id in ids {
        if !id
            .index()
            .and_then(|i| state.profiles.get(i))
            .is_some_and(|p| !p.retired)
        {
            return Err(fail("settings require an enrolled regular profile"));
        }
    }
    Ok(())
}

impl PreviewManager {
    /// Explicit trusted-host enrollment, preserving all previous namespaces.
    /// Caller must supply a stable incarnation key established independently
    /// of mod metadata. This never opens or modifies a browser profile.
    pub fn register_profile(&mut self, context: ProfileContext, revision: u64) -> Result<()> {
        let key = context.regular()?;
        self.check_config_revision(revision)?;
        if let Some(existing) = self.state.profiles.iter().find(|p| p.key == key) {
            return if existing.retired {
                Err(fail("retired profile identity"))
            } else {
                Ok(())
            };
        }
        if self.state.profiles.len() >= MAX_PROFILE_HISTORY {
            return Err(fail("profile history limit reached"));
        }
        let mut next = self.state.clone();
        next.profiles.push(ProfileBinding {
            key,
            retired: false,
        });
        self.commit(next)
    }

    pub(super) fn enrolled_profile(&self, context: ProfileContext) -> Result<ProfileId> {
        let key = context.regular()?;
        self.healthy()?;
        self.verify_current_state()?;
        self.state
            .profiles
            .iter()
            .position(|p| p.key == key && !p.retired)
            .map(ProfileId::from_index)
            .ok_or_else(|| fail("profile identity is not enrolled"))
    }

    /// Retire the exact incarnation and atomically remove its settings.
    /// Retain a bounded tombstone so stale observations cannot revive it.
    pub fn retire_profile(&mut self, context: ProfileContext, revision: u64) -> Result<()> {
        self.check_config_revision(revision)?;
        let id = self.enrolled_profile(context)?;
        let mut next = self.state.clone();
        let index = id
            .index()
            .ok_or_else(|| fail("invalid profile identifier"))?;
        next.profiles[index].retired = true;
        next.overrides.retain(|s| s.profile != Some(id));
        next.grouped_overrides.retain(|s| s.profile != Some(id));
        self.commit(next)
    }
}
