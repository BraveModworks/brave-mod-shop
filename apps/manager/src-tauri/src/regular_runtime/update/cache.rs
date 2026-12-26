//! The disk cache saves bandwidth but never authorizes a runtime. Each launch
//! obtains current digests from GitHub before using cached bytes.
use super::{
    super::{assets, session::recovery::checked_root},
    Candidate, VerifiedAsset,
};
use crate::Res;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    fs,
    io::{self, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

const UNAVAILABLE: &str = "native.runtimeUnavailable";
const RECEIPT: &str = "verified.json";
const MAX_RECEIPT: usize = 1024;
const REPARSE: u32 = 0x400;

pub(super) struct Cache {
    build: PathBuf,
    objects: PathBuf,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    revision: u32,
    sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compatibility_sha256: Option<String>,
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
        let build = parent.join(build);
        let objects = parent.join("objects");
        for dir in [&app_local, &parent, &build, &objects] {
            checked_root(dir).map_err(|_| UNAVAILABLE)?;
        }
        Ok(Self { build, objects })
    }

    pub(super) fn accept(&self, candidate: &Candidate) -> Res<()> {
        let cached = match read_file(&self.build.join(RECEIPT), MAX_RECEIPT) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(UNAVAILABLE.into()),
        };
        let receipt: Receipt = serde_json::from_slice(&cached).map_err(|_| UNAVAILABLE)?;
        if candidate.revision < receipt.revision
            || (candidate.revision == receipt.revision
                && (candidate.manifest.sha256 != receipt.sha256
                    || receipt.compatibility_sha256.as_ref().is_some_and(|digest| {
                        candidate
                            .compatibility
                            .as_ref()
                            .is_none_or(|asset| &asset.sha256 != digest)
                    })))
        {
            return Err(UNAVAILABLE.into());
        }
        Ok(())
    }

    pub(super) fn read_asset(
        &self,
        name: &str,
        asset: &VerifiedAsset,
    ) -> Option<Cow<'static, [u8]>> {
        if let Some(bytes) = assets::find_embedded(|bytes| asset.matches(bytes)) {
            return Some(Cow::Borrowed(bytes));
        }
        [&self.objects.join(&asset.sha256), &self.build.join(name)]
            .into_iter()
            .find_map(|path| {
                let bytes = read_file(path, asset.size).ok()?;
                asset.matches(&bytes).then_some(Cow::Owned(bytes))
            })
    }

    pub(super) fn delta_base(&self, digest: &[u8; 32]) -> Option<Cow<'static, [u8]>> {
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        let matches = |bytes: &[u8]| bytes.starts_with(b"MZ") && assets::sha256(bytes) == digest;
        if let Some(bytes) = assets::find_embedded(matches) {
            return Some(Cow::Borrowed(bytes));
        }
        let bytes = read_file(&self.objects.join(&digest), assets::MAX_RUNTIME_FILE).ok()?;
        matches(&bytes).then_some(Cow::Owned(bytes))
    }

    pub(super) fn commit(&self, runtime: &assets::Runtime, candidate: &Candidate) -> Res<()> {
        checked_root(&self.build).map_err(|_| UNAVAILABLE)?;
        checked_root(&self.objects).map_err(|_| UNAVAILABLE)?;
        self.accept(candidate)?;
        for (asset, bytes) in candidate.files.iter().zip(runtime.files()) {
            if !asset.matches(bytes) {
                return Err(UNAVAILABLE.into());
            }
            if assets::find_embedded(|embedded| asset.matches(embedded)).is_none()
                && !read_file(&self.objects.join(&asset.sha256), asset.size)
                    .is_ok_and(|cached| asset.matches(&cached))
            {
                write(&self.objects, &asset.sha256, bytes).map_err(|_| UNAVAILABLE)?;
            }
        }
        let receipt = Receipt {
            revision: candidate.revision,
            sha256: candidate.manifest.sha256.clone(),
            compatibility_sha256: candidate
                .compatibility
                .as_ref()
                .map(|asset| asset.sha256.clone()),
        };
        let bytes = serde_json::to_vec(&receipt).map_err(|_| UNAVAILABLE)?;
        write(&self.build, RECEIPT, &bytes).map_err(|_| UNAVAILABLE.into())
    }
}

fn write(directory: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(directory.join(name))
        .map_err(|error| error.error)?;
    Ok(())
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
