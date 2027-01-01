//! Exact selected package identity and review binding. Never renders listing
//! content or supplies permission/activation authority.
use crate::{
    digest, refuse, release_profile::Profile, strict_json, targets::Index, valid_digest, Result,
};
use serde::Deserialize;
use serde_json::Value;

pub(crate) mod review;
use review::Preview;
use std::collections::BTreeSet;

pub(crate) const MAX_BUNDLE: u64 = 327_740;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageRequest {
    pub index_sha256: String,
    pub id: String,
    pub package_sha256: String,
    #[serde(default)]
    pub installed_floor: Option<InstalledFloor>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstalledFloor {
    pub id: String,
    pub version: String,
    pub sha256: String,
}

pub(crate) struct Selected {
    pub id: String,
    pub version: String,
    pub target: String,
    pub sha256: String,
    pub length: u64,
    pub format: String,
    pub(crate) manifest: Value,
}

pub(crate) fn id_valid(id: &str) -> bool {
    if id.len() > 128 || id.split('.').count() < 3 {
        return false;
    }
    id.split('.').all(|segment| {
        if segment.is_empty() || segment.len() > 48 || !segment.as_bytes()[0].is_ascii_lowercase() {
            return false;
        }
        segment.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
    })
}

pub(crate) fn version(value: &str) -> Result<[u32; 3]> {
    let mut parts = value.split('.');
    let mut result = [0; 3];
    for number in &mut result {
        let part = parts
            .next()
            .ok_or_else(|| refuse("invalid package version"))?;
        if part.is_empty()
            || part.len() > 9
            || (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(refuse("invalid package version"));
        }
        *number = part
            .parse()
            .map_err(|_| refuse("invalid package version"))?;
    }
    if parts.next().is_some() {
        return Err(refuse("invalid package version"));
    }
    Ok(result)
}

pub(crate) fn string<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    value[field]
        .as_str()
        .ok_or_else(|| refuse("missing selected package identity"))
}

impl PackageRequest {
    pub(crate) fn validate(&self) -> Result<()> {
        if !valid_digest(&self.index_sha256)
            || !valid_digest(&self.package_sha256)
            || !id_valid(&self.id)
        {
            return Err(refuse("invalid exact package selection"));
        }
        if let Some(floor) = &self.installed_floor {
            if floor.id != self.id || !valid_digest(&floor.sha256) {
                return Err(refuse("invalid installed package floor"));
            }
            version(&floor.version)?;
        }
        Ok(())
    }

    pub(crate) fn select(
        &self,
        index: &Index,
        revoked: &[String],
        profile: Profile,
    ) -> Result<Selected> {
        if index.sha256 != self.index_sha256 || revoked.contains(&self.package_sha256) {
            return Err(refuse("stale or revoked exact package selection"));
        }
        let data = strict_json::decode(&index.bytes)?;
        let entries = data["entries"]
            .as_array()
            .ok_or_else(|| refuse("invalid catalog entry list"))?;
        let mut ids = BTreeSet::new();
        let mut found = None;
        for raw in entries {
            let id = string(&raw["preview"]["manifest"], "id")?;
            if !id_valid(id) || !ids.insert(id) {
                return Err(refuse("invalid or duplicate catalog package identity"));
            }
            if id == self.id {
                found = Some(raw.clone());
            }
        }
        let entry = review::parse(
            found.ok_or_else(|| refuse("selected package absent from catalog"))?,
            profile,
        )?;
        let selected = Selected::from_preview(entry.package_target, entry.preview)?;
        if selected.sha256 != self.package_sha256 {
            return Err(refuse("selected package digest mismatch"));
        }
        self.check_floor(&selected)?;
        Ok(selected)
    }

    fn check_floor(&self, selected: &Selected) -> Result<()> {
        let current = version(&selected.version)?;
        if let Some(floor) = &self.installed_floor {
            let installed = version(&floor.version)?;
            if current < installed || (current == installed && selected.sha256 != floor.sha256) {
                return Err(refuse("package downgrade or same-version replacement"));
            }
        }
        Ok(())
    }
}

impl Selected {
    pub(crate) fn from_preview(target: String, preview: Preview) -> Result<Self> {
        let id = string(&preview.manifest, "id")?.to_owned();
        let selected_version = string(&preview.manifest, "version")?.to_owned();
        version(&selected_version)?;
        if !id_valid(&id) || target != format!("mods/{id}/{selected_version}.bms") {
            return Err(refuse("invalid reviewed package target"));
        }
        Ok(Self {
            id,
            version: selected_version,
            target,
            sha256: preview.artifact.sha256,
            length: preview.artifact.bytes,
            format: preview.artifact.format,
            manifest: preview.manifest,
        })
    }
}

impl Selected {
    pub(crate) fn verify_bytes(&self, bytes: &[u8]) -> Result<()> {
        if bytes.len() as u64 != self.length
            || digest(bytes) != self.sha256
            || !bytes.starts_with(self.format.as_bytes())
        {
            return Err(refuse("selected package bytes mismatch"));
        }
        let package = bms_sdk::verify_package(bytes)
            .map_err(|_| refuse("SDK rejected authenticated package bytes"))?;
        if package.id() != self.id || package.version().to_string() != self.version {
            return Err(refuse("SDK package identity mismatch"));
        }
        // The SDK already checked all entry lengths, checksum and semantics.
        // Bind the full manifest, not just the package ID/version.
        let length = bytes
            .get(8..12)
            .and_then(|v| <[u8; 4]>::try_from(v).ok())
            .map(u32::from_le_bytes)
            .ok_or_else(|| refuse("missing bundle manifest length"))? as usize;
        let manifest = bytes
            .get(12..12 + length)
            .ok_or_else(|| refuse("missing bundle manifest"))?;
        if strict_json::decode(manifest)? != self.manifest {
            return Err(refuse("bundle manifest differs from selected review"));
        }
        Ok(())
    }
}
