//! Memory-only transport. The .invalid origin is an identifier, never resolved.
use crate::{metadata, refuse, release_profile::Profile, valid_digest, Result};
use futures_util::stream;
use std::{
    collections::BTreeMap,
    fmt,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, OnceLock,
    },
};
use tough::{async_trait, Bytes, Transport, TransportError, TransportErrorKind, TransportStream};
use url::Url;

const MAX_FILES: usize = 256;
pub(crate) const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_REQUESTS: usize = 64;
pub(crate) const ORIGIN: &str = "https://packages.invalid/";

#[derive(Clone)]
pub(crate) struct Mirror {
    files: Arc<BTreeMap<String, Bytes>>,
    requests: Arc<AtomicUsize>,
    refused: Arc<AtomicBool>,
    packages: Arc<OnceLock<BTreeMap<String, String>>>,
    profile: Profile,
}

impl fmt::Debug for Mirror {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OfflineMirror")
            .field("files", &self.files.len())
            .finish()
    }
}

fn valid_path(path: &str) -> bool {
    path.len() <= 512
        && (path.starts_with("metadata/") || path.starts_with("targets/"))
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        })
}

pub(crate) fn fixture_target_path(path: &str) -> Option<String> {
    // tough 0.24 prefixes the whole target name with the digest. The Python
    // reference stores the digest-prefixed basename inside its parent.
    // Translate only the two literal allowed targets, preserving the hash.
    let (hash, name) = path.strip_prefix("targets/")?.split_once('.')?;
    if !valid_digest(hash) {
        return None;
    }
    match name {
        "policy/revocations.json" => Some(format!("targets/policy/{hash}.revocations.json")),
        "catalog/index.json" => Some(format!("targets/catalog/{hash}.index.json")),
        _ => None,
    }
}

impl Mirror {
    pub(crate) fn new(files: BTreeMap<String, Vec<u8>>, profile: Profile) -> Result<Self> {
        if files.len() > MAX_FILES {
            return Err(refuse("offline mirror has too many files"));
        }
        let mut total = 0;
        let mut bounded = BTreeMap::new();
        for (name, bytes) in files {
            if !valid_path(&name) || bytes.is_empty() || bytes.len() > metadata::MAX_METADATA {
                return Err(refuse("offline mirror file outside bounds"));
            }
            total += bytes.len();
            if total > MAX_BYTES {
                return Err(refuse("offline mirror exceeds byte budget"));
            }
            bounded.insert(name, Bytes::from(bytes));
        }
        Ok(Self {
            files: Arc::new(bounded),
            requests: Arc::new(AtomicUsize::new(0)),
            refused: Arc::new(AtomicBool::new(false)),
            packages: Arc::new(OnceLock::new()),
            profile,
        })
    }

    pub(crate) fn ensure_healthy(&self) -> Result<()> {
        if self.refused.load(Ordering::Relaxed) {
            return Err(refuse("offline transport refused a request"));
        }
        Ok(())
    }

    // Only called after the current signed index, exact selection, publisher
    // role and revocation checks have passed. Never accept an arbitrary path.
    pub(crate) fn permit_packages<'a>(
        &self,
        selected: impl IntoIterator<Item = &'a crate::selection::Selected>,
    ) -> Result<()> {
        let paths = selected.into_iter().map(|selected| {
            let request = format!("targets/{}.{}", selected.sha256, selected.target);
            let stored = format!(
                "targets/mods/{}/{}.{}.bms",
                selected.id, selected.sha256, selected.version
            );
            (request, stored)
        });
        self.packages
            .set(paths.collect())
            .map_err(|_| refuse("offline package read scope already assigned"))
    }

    fn get(&self, url: &Url) -> Result<Option<Bytes>> {
        // The metadata budget remains independent of the authenticated package
        // set. Complete reads grant up to one additional fetch per reviewed target.
        let limit = MAX_REQUESTS
            + self
                .packages
                .get()
                .map_or(0, |packages| packages.len().saturating_sub(1));
        if self.requests.fetch_add(1, Ordering::Relaxed) >= limit {
            return Err(refuse("offline transport request budget exhausted"));
        }
        if url.scheme() != "https"
            || url.host_str() != Some("packages.invalid")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(refuse("unexpected offline transport origin"));
        }
        let path = url
            .path()
            .strip_prefix('/')
            .ok_or_else(|| refuse("invalid request path"))?;
        if !valid_path(path) {
            return Err(refuse("invalid request path"));
        }
        if let Some(name) = path.strip_prefix("metadata/") {
            let Some(bytes) = self.files.get(path) else {
                return if metadata::is_root_request(name) {
                    Ok(None)
                } else {
                    Err(refuse("missing offline metadata"))
                };
            };
            metadata::check_fetch(name, bytes, &self.files)?;
            if metadata::is_root_request(name) {
                self.profile.check_root(bytes)?;
            }
            return Ok(Some(bytes.clone()));
        }
        let path = fixture_target_path(path)
            .or_else(|| {
                self.packages
                    .get()
                    .and_then(|packages| packages.get(path))
                    .cloned()
            })
            .ok_or_else(|| refuse("target outside offline read scope"))?;
        self.files
            .get(&path)
            .cloned()
            .map(Some)
            .ok_or_else(|| refuse("missing offline target"))
    }
}

#[async_trait]
impl Transport for Mirror {
    async fn fetch(&self, url: Url) -> std::result::Result<TransportStream, TransportError> {
        match self.get(&url) {
            Ok(Some(bytes)) => Ok(Box::pin(stream::iter([Ok(bytes)]))),
            Ok(None) => Err(TransportError::new(
                TransportErrorKind::FileNotFound,
                ORIGIN,
            )),
            Err(_) => {
                // Some upstream root-fetch errors are treated as end-of-chain.
                // Remember every non-404 refusal and reject the overall load.
                self.refused.store(true, Ordering::Relaxed);
                Err(TransportError::new(TransportErrorKind::Other, ORIGIN))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_refuses_unrelated_origins_and_noncanonical_names() {
        let mirror = Mirror::new(BTreeMap::new(), Profile::Test).unwrap();
        for address in [
            "https://example.invalid/metadata/2.root.json",
            "https://packages.invalid/metadata/2.root.json?x=1",
            "https://packages.invalid/metadata/2.%72oot.json",
            "https://packages.invalid/targets/mods/file.bms",
        ] {
            assert!(mirror.get(&Url::parse(address).unwrap()).is_err());
        }
        assert!(mirror
            .get(&Url::parse("https://packages.invalid/metadata/2.root.json").unwrap())
            .unwrap()
            .is_none());
        assert!(mirror
            .get(&Url::parse("https://packages.invalid/metadata/01.root.json").unwrap())
            .is_err());
    }

    #[test]
    fn translates_only_the_two_fixed_target_paths() {
        let hash = "a".repeat(64);
        assert_eq!(
            fixture_target_path(&format!("targets/{hash}.policy/revocations.json")),
            Some(format!("targets/policy/{hash}.revocations.json"))
        );
        assert_eq!(
            fixture_target_path(&format!("targets/{hash}.catalog/index.json")),
            Some(format!("targets/catalog/{hash}.index.json"))
        );
        assert!(fixture_target_path(&format!("targets/{hash}.mods/other.bms")).is_none());
        assert!(fixture_target_path("targets/invalid.catalog/index.json").is_none());
    }
}
