//! Background retrieval of the manager's first-party runtime releases.
//! An update can be staged during a session. Only the normal, consented
//! restart path can select it for activation.
use super::{assets, restart};
use crate::{
    detect_brave, lock_regular_owner,
    manager_updates::{
        github,
        release::{Release, VerifiedAsset},
    },
    Res, Store,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager};

mod cache;

static REFRESHING: AtomicBool = AtomicBool::new(false);

struct RefreshGuard;
impl Drop for RefreshGuard {
    fn drop(&mut self) {
        REFRESHING.store(false, Ordering::Release);
    }
}

const INTERVAL: Duration = Duration::from_secs(30 * 60);
const MANIFEST: &str = "runtime.json";
const BINARIES: [&str; 3] = [
    "runtime-controller.exe",
    "runtime-launcher.exe",
    "runtime-adapter.dll",
];

struct Candidate {
    revision: u32,
    manifest: VerifiedAsset,
    files: [VerifiedAsset; 3],
}

fn release_for(build: &str, releases: &[Release]) -> Res<Option<Candidate>> {
    let prefix = format!("runtime-v1-brave-{build}-r");
    let newest = releases
        .iter()
        .filter_map(|release| {
            if release.draft || !release.prerelease {
                return None;
            }
            let suffix = release.tag_name.strip_prefix(&prefix)?;
            let revision = suffix.parse::<u32>().ok()?;
            (revision != 0 && suffix == revision.to_string()).then_some((revision, release))
        })
        .max_by_key(|(revision, _)| *revision);
    let Some((revision, release)) = newest else {
        return Ok(None);
    };
    let manifest = release.asset(MANIFEST, assets::MAX_MANIFEST)?;
    let [controller, launcher, adapter] =
        BINARIES.map(|name| release.asset(name, assets::MAX_RUNTIME_FILE));
    Ok(Some(Candidate {
        revision,
        manifest,
        files: [controller?, launcher?, adapter?],
    }))
}

pub(crate) fn start(app: &AppHandle) {
    if !assets::available() || !github::enabled(app) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let _ = refresh(&app).await;
            tokio::time::sleep(INTERVAL).await;
        }
    });
}

fn seen(app: &AppHandle, build: &str, revision: u32) -> Res<bool> {
    let store = app.state::<Store>();
    let _owner = lock_regular_owner(&store)?;
    let runtime = store.regular.lock().map_err(|_| "native.recovery")?;
    Ok(runtime.has_seen_update(build, revision))
}

pub(super) async fn refresh(app: &AppHandle) -> Res<()> {
    if !assets::available() || !github::enabled(app) {
        return Err("native.runtimeUnavailable".into());
    }
    if REFRESHING.swap(true, Ordering::AcqRel) {
        return Err("native.busy".into());
    }
    let _guard = RefreshGuard;
    let Some(build) = detect_brave()
        .await
        .into_iter()
        .find(|brave| brave.channel == "Release")
        .and_then(|brave| brave.build)
    else {
        return Ok(());
    };
    // The writer check also prevents overlapping managers from publishing cache state.
    seen(app, &build, 0)?;
    let Some(candidate) = release_for(&build, &github::releases().await?)? else {
        return Ok(());
    };
    let cache_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "native.runtimeUnavailable")?;
    let cache = cache::Cache::new(cache_dir, &build)?;
    cache.accept(candidate.revision, &candidate.manifest.sha256)?;
    if seen(app, &build, candidate.revision)? {
        return Ok(());
    }
    let manifest = github::download_asset(&candidate.manifest).await?;
    let pins = assets::parse_pins(&manifest).map_err(|_| "native.runtimeUnavailable")?;
    if pins.version != build {
        return Err("native.unsupportedBuild".into());
    }
    let pins = tauri::async_runtime::spawn_blocking(move || {
        restart::validate_build(&pins)?;
        Ok::<_, String>(pins)
    })
    .await
    .map_err(|_| "native.runtimeUnavailable")??;
    let mut files = [Vec::new(), Vec::new(), Vec::new()];
    for (index, asset) in candidate.files.iter().enumerate() {
        files[index] = match cache.read_asset(BINARIES[index], asset) {
            Some(bytes) => bytes,
            None => github::download_asset(asset).await?,
        };
    }
    let verified = assets::Runtime::downloaded(pins, candidate.revision, files)
        .map_err(|_| "native.runtimeUnavailable")?;
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<Store>();
        let _owner = lock_regular_owner(&store)?;
        cache.commit(&verified, &candidate)?;
        let mut runtime = store.regular.lock().map_err(|_| "native.recovery")?;
        runtime.offer_update(verified)
    })
    .await
    .map_err(|_| "native.runtimeUnavailable")?
}

#[cfg(test)]
mod tests;
