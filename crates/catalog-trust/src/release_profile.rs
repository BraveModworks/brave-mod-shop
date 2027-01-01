//! A release repository has separate trust roots and reviewed release records.
//! Nothing in this policy grants native browser activation.
use crate::{digest, metadata, refuse, valid_digest, Result};
use serde_json::{Map, Value};
use std::{borrow::Cow, collections::BTreeSet};
use tough::Repository;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Profile {
    Test,
    Release,
}

impl Profile {
    pub(crate) fn index_kind(self) -> &'static str {
        match self {
            Self::Test => "offline-test-catalog",
            Self::Release => "release-catalog",
        }
    }

    pub(crate) fn store_purpose(self) -> &'static str {
        match self {
            Self::Test => "bms-offline-install-v1",
            Self::Release => "bms-release-install-v1",
        }
    }

    // Keep existing test checkpoints byte-compatible. A release checkpoint
    // cannot be reopened as a test checkpoint even with the same root bytes.
    pub(crate) fn cache_pin(self, pin: &[u8]) -> Cow<'_, [u8]> {
        match self {
            Self::Test => Cow::Borrowed(pin),
            Self::Release => {
                Cow::Owned(format!("bms-release-cache-v1\0{}", digest(pin)).into_bytes())
            }
        }
    }

    pub(crate) fn check_root(self, bytes: &[u8]) -> Result<()> {
        metadata::root(bytes)?;
        if self == Self::Release {
            role_keys(&metadata::signed(bytes)?)?;
        }
        Ok(())
    }

    pub(crate) fn check_repository(self, repo: &Repository) -> Result<()> {
        if self == Self::Test {
            return Ok(());
        }
        let root = serde_json::to_value(&repo.root().signed)
            .map_err(|_| refuse("cannot inspect authenticated release root"))?;
        let mut keys = role_keys(&root)?;
        let targets = serde_json::to_value(&repo.targets().signed)
            .map_err(|_| refuse("cannot inspect authenticated release delegations"))?;
        if let Some(delegations) = targets.get("delegations").filter(|v| !v.is_null()) {
            // Publisher roles must not share public keys with first-party
            // roles. Compare public bytes, not just role/key identifiers.
            for key in key_map(&delegations["keys"])?.values() {
                if !keys.insert(public_key(key)?.to_owned()) {
                    return Err(refuse("release publisher key is not independent"));
                }
            }
        }
        Ok(())
    }
}

fn key_map(value: &Value) -> Result<&Map<String, Value>> {
    value
        .as_object()
        .filter(|keys| !keys.is_empty() && keys.len() <= 64)
        .ok_or_else(|| refuse("invalid release key map"))
}

fn public_key(key: &Value) -> Result<&str> {
    if key["keytype"] != "ed25519" || key["scheme"] != "ed25519" {
        return Err(refuse("release profile requires Ed25519 keys"));
    }
    key["keyval"]["public"]
        .as_str()
        .filter(|value| valid_digest(value))
        .ok_or_else(|| refuse("invalid release public key"))
}

fn role_keys(root: &Value) -> Result<BTreeSet<String>> {
    let keys = key_map(&root["keys"])?;
    let roles = root["roles"]
        .as_object()
        .filter(|roles| roles.len() == 4)
        .ok_or_else(|| refuse("invalid first-party release roles"))?;
    let mut ids = BTreeSet::new();
    let mut public = BTreeSet::new();
    for (name, minimum) in [
        ("root", 2),
        ("targets", 2),
        ("snapshot", 1),
        ("timestamp", 1),
    ] {
        let role = roles
            .get(name)
            .ok_or_else(|| refuse("missing release role"))?;
        let role_ids = role["keyids"]
            .as_array()
            .filter(|ids| !ids.is_empty() && ids.len() <= 64)
            .ok_or_else(|| refuse("invalid release role keys"))?;
        if !role["threshold"]
            .as_u64()
            .is_some_and(|threshold| (minimum..=role_ids.len() as u64).contains(&threshold))
        {
            return Err(refuse("release role threshold insufficient"));
        }
        for id in role_ids {
            let id = id
                .as_str()
                .ok_or_else(|| refuse("invalid release key ID"))?;
            let key = keys.get(id).ok_or_else(|| refuse("missing release key"))?;
            if !ids.insert(id) || !public.insert(public_key(key)?.to_owned()) {
                return Err(refuse("release first-party roles share key material"));
            }
        }
    }
    if ids.len() != keys.len() {
        return Err(refuse("unused release root key"));
    }
    Ok(public)
}
