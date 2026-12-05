//! Read exactly one currently reviewed package through the authenticated TUF
//! repository. Opaque bytes are returned only after the trust checkpoint commits.
use crate::{digest, mirror::Mirror, refuse, selection::Selected, MarketplacePackages, Result};
use serde_json::{json, Value};
use tough::{schema::Target, IntoVec, Repository, TargetName};

pub struct VerifiedTestPackage {
    pub(crate) id: String,
    pub(crate) version: String,
    pub(crate) sha256: String,
    pub(crate) bytes: Vec<u8>,
}

impl VerifiedTestPackage {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

fn exact_target(target: &Target, selected: &Selected) -> bool {
    target.length == selected.length
        && serde_json::to_value(&target.hashes)
            .is_ok_and(|hashes| hashes == json!({"sha256": selected.sha256}))
}

pub(crate) fn check_publisher(repo: &Repository, selected: &Selected) -> Result<()> {
    let name = &target_name(selected)?;
    let top = &repo.targets().signed;
    if top.targets.contains_key(name) {
        return Err(refuse("package must be owned by its delegated publisher"));
    }
    let delegations = top
        .delegations
        .as_ref()
        .ok_or_else(|| refuse("missing package publisher delegation"))?;
    let mut matched = false;
    for role in &delegations.roles {
        let loaded = role
            .targets
            .as_ref()
            .ok_or_else(|| refuse("missing authenticated publisher role"))?;
        if let Some(target) = loaded.signed.targets.get(name) {
            let record: Value =
                serde_json::to_value(role).map_err(|_| refuse("invalid publisher role"))?;
            if matched
                || !role.terminating
                || record["paths"] != json!([format!("mods/{}/*", selected.id)])
                || record.get("path_hash_prefixes").is_some()
                || !exact_target(target, selected)
            {
                return Err(refuse("publisher scope or package metadata mismatch"));
            }
            matched = true;
        }
    }
    if !matched {
        return Err(refuse("selected package missing from publisher metadata"));
    }
    // Use the library's actual delegation resolution as well as the explicit
    // uniqueness/scope checks. No custom signature or path matching.
    let target = top
        .find_target(name, false)
        .map_err(|_| refuse("selected package not reachable through TUF"))?;
    if !exact_target(target, selected) {
        return Err(refuse("resolved TUF target differs from reviewed package"));
    }
    Ok(())
}

fn target_name(selected: &Selected) -> Result<TargetName> {
    TargetName::new(selected.target.as_str()).map_err(|_| refuse("invalid selected target"))
}

pub(crate) async fn read(
    repo: &Repository,
    mirror: &Mirror,
    selected: Selected,
    marketplace: Option<&MarketplacePackages>,
) -> Result<VerifiedTestPackage> {
    check_publisher(repo, &selected)?;
    let bytes = match marketplace {
        Some(source) => source.fetch(&selected).await?,
        None => {
            mirror.permit_packages([&selected])?;
            read_mirror(repo, mirror, &selected).await?
        }
    };
    selected.verify_bytes(&bytes)?;
    Ok(VerifiedTestPackage {
        id: selected.id,
        version: selected.version,
        sha256: digest(&bytes),
        bytes,
    })
}

pub(crate) async fn read_mirror(
    repo: &Repository,
    mirror: &Mirror,
    selected: &Selected,
) -> Result<Vec<u8>> {
    let name = target_name(selected)?;
    let bytes = repo
        .read_target(&name)
        .await
        .map_err(|_| refuse("cannot read selected package"))?
        .ok_or_else(|| refuse("selected package target absent"))?
        .into_vec()
        .await
        .map_err(|_| refuse("selected package authentication failed"))?;
    mirror.ensure_healthy()?;
    Ok(bytes)
}
