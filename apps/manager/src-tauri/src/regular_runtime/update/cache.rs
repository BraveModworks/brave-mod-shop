//! The disk cache saves bandwidth but never authorizes a runtime. Each launch
//! obtains current digests from GitHub before using cached bytes.
use super::{
    super::{assets, session::recovery::checked_root},
    Candidate, VerifiedAsset, BINARIES,
};
use crate::Res;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

const UNAVAILABLE: &str = "native.runtimeUnavailable";
const RECEIPT: &str = "verified.json";
const MAX_RECEIPT: usize = 1024;
const REPARSE: u32 = 0x400;

pub(super) struct Cache(PathBuf);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    revision: u32,
    sha256: String,
}

impl Cache {
    pub(super) fn new(app_local: PathBuf, build: &str) -> Res<Self> {
        let parts: Vec<_> = build.split('.').collect();
        if parts.len() != 4
            || parts.iter().any(|part| {
                part.parse::<u32>().is_err() || !part.bytes().all(|b| b.is_ascii_digit())
            })
        {
            return Err(UNAVAILABLE.into());
        }
        let parent = app_local.join("regular-runtime-cache");
        let path = parent.join(build);
        for dir in [&app_local, &parent, &path] {
            checked_root(dir).map_err(|_| UNAVAILABLE)?;
        }
        Ok(Self(path))
    }

    pub(super) fn accept(&self, revision: u32, digest: &str) -> Res<()> {
        let cached = match read_file(&self.0.join(RECEIPT), MAX_RECEIPT) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(UNAVAILABLE.into()),
        };
        let receipt: Receipt = serde_json::from_slice(&cached).map_err(|_| UNAVAILABLE)?;
        if revision < receipt.revision || (revision == receipt.revision && digest != receipt.sha256)
        {
            return Err(UNAVAILABLE.into());
        }
        Ok(())
    }

    pub(super) fn read_asset(&self, name: &str, asset: &VerifiedAsset) -> Option<Vec<u8>> {
        let bytes = read_file(&self.0.join(name), asset.size).ok()?;
        asset.matches(&bytes).then_some(bytes)
    }

    pub(super) fn commit(&self, runtime: &assets::Runtime, candidate: &Candidate) -> Res<()> {
        checked_root(&self.0).map_err(|_| UNAVAILABLE)?;
        self.accept(candidate.revision, &candidate.manifest.sha256)?;
        for ((name, asset), bytes) in BINARIES
            .into_iter()
            .zip(&candidate.files)
            .zip(runtime.files())
        {
            if self.read_asset(name, asset).is_none() {
                self.write(name, bytes).map_err(|_| UNAVAILABLE)?;
            }
        }
        let receipt = Receipt {
            revision: candidate.revision,
            sha256: candidate.manifest.sha256.clone(),
        };
        let bytes = serde_json::to_vec(&receipt).map_err(|_| UNAVAILABLE)?;
        self.write(RECEIPT, &bytes).map_err(|_| UNAVAILABLE.into())
    }

    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        file.persist(self.0.join(name))
            .map_err(|error| error.error)?;
        Ok(())
    }
}

fn read_file(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.file_attributes() & REPARSE != 0 || meta.len() > limit as u64 {
        return Err(io::Error::other("invalid runtime cache file"));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other("runtime cache file exceeds bound"));
    }
    Ok(bytes)
}
