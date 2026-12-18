//! Authenticate the two top-level catalog targets; no package is fetched.
use crate::{digest, refuse, release_profile::Profile, strict_json, valid_digest, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use tough::{IntoVec, Repository, TargetName};

pub(crate) const POLICY: &str = "policy/revocations.json";
pub(crate) const INDEX: &str = "catalog/index.json";
pub(crate) const MAX_POLICY: usize = 256 * 1024;
pub(crate) const MAX_INDEX: usize = 1024 * 1024;

async fn read_top(repo: &Repository, name: &str, limit: usize) -> Result<Vec<u8>> {
    let name = TargetName::new(name).map_err(|_| refuse("invalid fixed target name"))?;
    let target = repo
        .targets()
        .signed
        .targets
        .get(&name)
        .ok_or_else(|| refuse("required target is not owned by top-level targets"))?;
    if target.length == 0 || target.length > limit as u64 {
        return Err(refuse("signed target exceeds permitted length"));
    }
    let bytes = repo
        .read_target(&name)
        .await
        .map_err(|_| refuse("cannot authenticate target"))?
        .ok_or_else(|| refuse("required target missing"))?
        .into_vec()
        .await
        .map_err(|_| refuse("target bytes failed verification"))?;
    // Consume the entire stream before using a single byte. TUF authenticates
    // SHA-256; enforce exact length as well as the independently bound maximum.
    if bytes.len() as u64 != target.length {
        return Err(refuse("signed target length mismatch"));
    }
    Ok(bytes)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    schema_version: u32,
    revoked_sha256: Vec<String>,
}

pub(crate) async fn revocations(repo: &Repository) -> Result<Vec<String>> {
    let bytes = read_top(repo, POLICY, MAX_POLICY).await?;
    let policy: Policy = serde_json::from_value(strict_json::decode(&bytes)?)
        .map_err(|_| refuse("invalid authenticated revocation policy"))?;
    if policy.schema_version != 1
        || policy.revoked_sha256.len() > 2048
        || policy.revoked_sha256.iter().any(|hash| !valid_digest(hash))
        || policy.revoked_sha256.iter().collect::<BTreeSet<_>>().len()
            != policy.revoked_sha256.len()
    {
        return Err(refuse("invalid revocation policy entries"));
    }
    Ok(policy.revoked_sha256)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IndexEnvelope {
    schema_version: u32,
    kind: String,
    revision: u64,
    entries: Vec<Value>,
}

pub(crate) struct Index {
    pub(crate) bytes: Vec<u8>,
    pub(crate) sha256: String,
    pub(crate) revision: u64,
}

pub(crate) async fn index(repo: &Repository, profile: Profile) -> Result<Index> {
    let bytes = read_top(repo, INDEX, MAX_INDEX).await?;
    let index: IndexEnvelope = serde_json::from_value(strict_json::decode(&bytes)?)
        .map_err(|_| refuse("invalid authenticated index envelope"))?;
    if index.schema_version != 1
        || index.kind != profile.index_kind()
        || index.revision != repo.targets().signed.version.get()
        || index.entries.len() > 128
    {
        return Err(refuse("unsupported catalog envelope or revision"));
    }
    Ok(Index {
        sha256: digest(&bytes),
        bytes,
        revision: index.revision,
    })
}
