//! Collect a bounded consistent-snapshot mirror. The verifier still checks every
//! signature, role and target against the protected root and prior checkpoint.
use super::{read_response, unavailable, MarketplacePackages};
use crate::{metadata, mirror, refuse, targets, Result};
use reqwest::StatusCode;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const MAX_REFRESH: Duration = Duration::from_secs(30);
const MAX_REQUEST: Duration = Duration::from_secs(15);
const TIMESTAMP: &str = "metadata/timestamp.json";

impl MarketplacePackages {
    pub(crate) async fn catalog_files(&self, pin: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
        metadata::root(pin)?;
        let version = metadata::version(&metadata::signed(pin)?["version"])?;
        let mut download = Download {
            source: self,
            deadline: Instant::now() + MAX_REFRESH,
            remaining: mirror::MAX_BYTES,
            files: BTreeMap::new(),
        };
        download.roots(version).await?;
        let timestamp = download.required(TIMESTAMP, metadata::MAX_METADATA).await?;
        let timestamp = metadata::signed(&timestamp)?;
        let snapshot = metadata::bindings("timestamp", &timestamp)?;
        let snapshot = metadata::signed(&download.bound(&snapshot[0]).await?)?;
        let bindings = metadata::bindings("snapshot", &snapshot)?;
        let mut top = None;
        for binding in bindings {
            let bytes = download.bound(&binding).await?;
            if binding.role == "targets" {
                top = Some(metadata::signed(&bytes)?);
            }
        }
        let top = top.ok_or_else(|| refuse("missing top-level catalog metadata"))?;
        // Policy revocations are mandatory; refuse a missing or mismatched policy
        // before the verifier touches the protected trust cache.
        download
            .target(&top, targets::POLICY, targets::MAX_POLICY, true)
            .await?;
        // Even when the index cannot be downloaded, pass any fetched policy to
        // the verifier so it can retain independently authenticated revocations.
        let _ = download
            .target(&top, targets::INDEX, targets::MAX_INDEX, false)
            .await;
        Ok(download.files)
    }
}

struct Download<'a> {
    source: &'a MarketplacePackages,
    deadline: Instant,
    remaining: usize,
    files: BTreeMap<String, Vec<u8>>,
}

impl Download<'_> {
    async fn get(&mut self, path: &str, max: usize) -> Result<Option<Vec<u8>>> {
        let mut segments = vec!["v1", "catalog"];
        segments.extend(path.split('/'));
        let timeout = self.deadline.saturating_duration_since(Instant::now());
        if timeout.is_zero() || self.remaining == 0 {
            return Err(refuse("catalog download budget exhausted"));
        }
        let response = self
            .source
            .client
            .get(self.source.endpoint(&segments)?)
            .timeout(timeout.min(MAX_REQUEST))
            .send()
            .await
            .map_err(unavailable)?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let bytes = read_response(response, "application/json", max.min(self.remaining)).await?;
        if bytes.is_empty() {
            return Err(refuse("empty catalog file"));
        }
        self.remaining -= bytes.len();
        self.files.insert(path.to_owned(), bytes.clone());
        Ok(Some(bytes))
    }

    async fn required(&mut self, path: &str, max: usize) -> Result<Vec<u8>> {
        self.get(path, max)
            .await?
            .ok_or_else(|| refuse("catalog file unavailable"))
    }

    async fn roots(&mut self, current: u64) -> Result<()> {
        for offset in 1..=metadata::MAX_ROOT_UPDATES + 1 {
            let path = format!("metadata/{}.root.json", current + offset);
            if self.get(&path, metadata::MAX_METADATA).await?.is_none() {
                return Ok(());
            }
        }
        Err(refuse("catalog root rotation exceeds the download limit"))
    }

    async fn bound(&mut self, binding: &metadata::Binding<'_>) -> Result<Vec<u8>> {
        let bytes = self
            .required(&binding.path, binding.length as usize)
            .await?;
        binding.check(&bytes)?;
        Ok(bytes)
    }

    async fn target(&mut self, top: &Value, name: &str, max: usize, required: bool) -> Result<()> {
        let target = &top["targets"][name];
        let length = target["length"]
            .as_u64()
            .filter(|length| (1..=max as u64).contains(length))
            .ok_or_else(|| refuse("catalog target length outside limits"))?;
        let sha256 = target["hashes"]["sha256"]
            .as_str()
            .filter(|hash| crate::valid_digest(hash))
            .ok_or_else(|| refuse("catalog target digest required"))?;
        let path = mirror::fixture_target_path(&format!("targets/{sha256}.{name}"))
            .ok_or_else(|| refuse("unexpected catalog target"))?;
        let bytes = if required {
            Some(self.required(&path, length as usize).await?)
        } else {
            self.get(&path, length as usize).await?
        };
        if let Some(bytes) = bytes {
            if bytes.len() as u64 != length || crate::digest(&bytes) != sha256 {
                return Err(refuse("catalog target differs from signed binding"));
            }
        }
        Ok(())
    }
}
