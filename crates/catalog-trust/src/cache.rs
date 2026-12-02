//! Compare previously checkpointed role bytes before trusting a new refresh.
use crate::{metadata, refuse, strict_json, Result};
use jiff::Timestamp;
use serde_json::Value;
use std::{collections::BTreeMap, fs, io::Read, path::Path};

pub(crate) struct Prior {
    pub(crate) root: Vec<u8>,
    roles: BTreeMap<String, Value>,
    clock: Option<Timestamp>,
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(metadata::MAX_METADATA as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| refuse("cannot read protected metadata"))?;
    if bytes.is_empty() || bytes.len() > metadata::MAX_METADATA {
        return Err(refuse("protected metadata outside size bounds"));
    }
    Ok(bytes)
}

fn clock(path: &Path) -> Result<Timestamp> {
    let value = strict_json::decode(&read(path)?)?;
    value
        .as_str()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| refuse("invalid protected clock checkpoint"))
}

impl Prior {
    // Only call while holding the validated TrustCache refresh guard. The
    // application-owned datastore must not have any other writer.
    pub(crate) fn load(directory: &Path, pin: &[u8], initialized: bool) -> Result<Self> {
        let mut prior = Self {
            root: pin.to_vec(),
            roles: BTreeMap::new(),
            clock: None,
        };
        if initialized {
            prior.root = read(&directory.join("root.json"))?;
            let time = clock(&directory.join("latest_known_time.json"))?;
            if time > Timestamp::now() {
                return Err(refuse("clock moved backward"));
            }
            prior.clock = Some(time);
            for entry in
                fs::read_dir(directory).map_err(|_| refuse("cannot inspect protected metadata"))?
            {
                let entry = entry.map_err(|_| refuse("cannot inspect protected metadata entry"))?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| refuse("invalid protected role name"))?;
                if name != "latest_known_time.json" {
                    prior
                        .roles
                        .insert(name, metadata::signed(&read(&entry.path())?)?);
                }
            }
        }
        metadata::root(&prior.root)?;
        Ok(prior)
    }

    pub(crate) fn check_after(&self, directory: &Path) -> Result<()> {
        for (name, old) in &self.roles {
            let current = metadata::signed(&read(&directory.join(name))?)?;
            let old_version = metadata::version(&old["version"])?;
            let new_version = metadata::version(&current["version"])?;
            if new_version < old_version || (new_version == old_version && &current != old) {
                return Err(refuse("metadata rollback or same-version replacement"));
            }
        }
        let current = clock(&directory.join("latest_known_time.json"))?;
        if current > Timestamp::now() || self.clock.is_some_and(|old| current < old) {
            return Err(refuse("protected clock moved backward"));
        }
        Ok(())
    }
}
