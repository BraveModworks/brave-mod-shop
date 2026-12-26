//! Background retrieval of the manager's first-party runtime releases.
//! An update can be staged during a session. Only the normal, consented
//! restart path can select it for activation.
use super::{assets, compatibility, install::InstalledBuild, measure::Measured};
use crate::{
    lock_regular_owner,
    manager_updates::{
        github,
        release::{Release, VerifiedAsset},
    },
    Res, Store,
};
use std::{
    borrow::Cow,
    ops::AsyncFn,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

mod cache;
mod delta;

static REFRESHING: AtomicBool = AtomicBool::new(false);

struct RefreshGuard;
impl Drop for RefreshGuard {
    fn drop(&mut self) {
        REFRESHING.store(false, Ordering::Release);
    }
}

const INTERVAL: Duration = Duration::from_secs(30 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(2 * 60);
const LOCAL_INTERVAL: Duration = Duration::from_secs(2);
const MIN_NETWORK_INTERVAL: Duration = Duration::from_secs(15);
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
    compatibility: Option<VerifiedAsset>,
    signature: Option<VerifiedAsset>,
    // Not in the cache receipt: a runtime first cached by a manager that didn't
    // know this asset must stay usable, and it is bound to the manifest.
    compatibility_v2: Option<VerifiedAsset>,
    signature_v2: Option<VerifiedAsset>,
    delta: Option<VerifiedAsset>,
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
        compatibility: release.optional_asset(compatibility::SIDECAR, assets::MAX_MANIFEST)?,
        signature: release
            .optional_asset(compatibility::SIGNATURE, compatibility::SIGNATURE_LEN)?,
        compatibility_v2: release
            .optional_asset(compatibility::SIDECAR_V2, assets::MAX_MANIFEST)?,
        signature_v2: release
            .optional_asset(compatibility::SIGNATURE_V2, compatibility::SIGNATURE_LEN)?,
        delta: release
            .optional_asset(delta::NAME, delta::MAX_BYTES)
            .ok()
            .flatten(),
    }))
}

#[derive(Default)]
struct Schedule {
    previous: Option<InstalledBuild>,
    last_attempt: Option<Instant>,
    interval: Duration,
    changed: bool,
}

impl Schedule {
    fn due(&mut self, installed: Option<InstalledBuild>, now: Instant) -> bool {
        if self.previous != installed {
            // The updater may replace files without changing the displayed version.
            self.changed = true;
            self.previous = installed;
            return false;
        }
        let delay = if self.changed {
            MIN_NETWORK_INTERVAL
        } else {
            self.interval
        };
        installed.is_some()
            && self
                .last_attempt
                .is_none_or(|last| now.duration_since(last) >= delay)
    }

    fn started(&mut self, now: Instant) {
        self.last_attempt = Some(now);
        self.changed = false;
    }

    fn finished(&mut self, result: Res<()>) {
        self.interval = match result {
            Ok(()) => INTERVAL,
            Err(error) if error == "native.busy" || error == "native.selectionChanged" => {
                MIN_NETWORK_INTERVAL
            }
            Err(_) => RETRY_INTERVAL,
        };
    }
}

pub(crate) fn start(app: &AppHandle) {
    if !assets::available() {
        return;
    }
    if !github::enabled(app) {
        if let Ok(mut runtime) = app.state::<Store>().regular.lock() {
            runtime.disable_runtime_lookup();
        }
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut schedule = Schedule::default();
        let mut inflight: Option<mpsc::Receiver<Res<()>>> = None;
        loop {
            if let Some(result) = inflight.as_ref().and_then(|job| match job.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("native.runtimeUnavailable".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            }) {
                schedule.finished(result);
                inflight = None;
            }
            let installed = observe(&app).await.ok().flatten();
            let now = Instant::now();
            if schedule.due(installed, now) && inflight.is_none() {
                schedule.started(now);
                let (send, receive) = mpsc::channel();
                inflight = Some(receive);
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = send.send(refresh(&app).await);
                });
            }
            tokio::time::sleep(LOCAL_INTERVAL).await;
        }
    });
}

async fn observe(app: &AppHandle) -> Res<Option<InstalledBuild>> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<Store>();
        let _owner = lock_regular_owner(&store)?;
        let mut runtime = store.regular.lock().map_err(|_| "native.recovery")?;
        runtime.observe_installation()?;
        Ok(runtime.installed_build().cloned())
    })
    .await
    .map_err(|_| "native.runtimeUnavailable")?
}

async fn optional_download(asset: Option<&VerifiedAsset>) -> Res<Option<Vec<u8>>> {
    match asset {
        Some(asset) => github::download_asset(asset).await.map(Some),
        None => Ok(None),
    }
}

async fn download_files(
    cache: &cache::Cache,
    candidate: &Candidate,
    download: impl AsyncFn(&VerifiedAsset) -> Res<Vec<u8>>,
) -> Res<[Cow<'static, [u8]>; 3]> {
    let mut files =
        std::array::from_fn(|index| cache.read_asset(BINARIES[index], &candidate.files[index]));
    let missing_size = files
        .iter()
        .zip(&candidate.files)
        .filter_map(|(bytes, asset)| bytes.is_none().then_some(asset.size))
        .sum();
    if let Some(asset) = candidate
        .delta
        .as_ref()
        .filter(|asset| asset.size < missing_size)
    {
        if let Ok(bytes) = download(asset).await {
            if let Some(reconstructed) =
                delta::reconstruct(&bytes, &candidate.files, |digest| cache.delta_base(digest))
            {
                return Ok(reconstructed);
            }
        }
    }
    for (bytes, asset) in files.iter_mut().zip(&candidate.files) {
        if bytes.is_none() {
            *bytes = Some(Cow::Owned(download(asset).await?));
        }
    }
    let [Some(controller), Some(launcher), Some(adapter)] = files else {
        return Err("native.runtimeUnavailable".into());
    };
    Ok([controller, launcher, adapter])
}

pub(super) async fn refresh(app: &AppHandle) -> Res<()> {
    if !assets::available() || !github::enabled(app) {
        return Err("native.runtimeUnavailable".into());
    }
    if REFRESHING.swap(true, Ordering::AcqRel) {
        return Err("native.busy".into());
    }
    let _guard = RefreshGuard;
    let Some(installed) = observe(app).await? else {
        return Ok(());
    };
    set_lookup(app, &installed, "checking")?;
    let result = refresh_for(app, &installed).await;
    set_lookup(
        app,
        &installed,
        if result.is_ok() { "complete" } else { "failed" },
    )?;
    result
}

fn set_lookup(app: &AppHandle, installed: &InstalledBuild, status: &'static str) -> Res<()> {
    let store = app.state::<Store>();
    let _owner = lock_regular_owner(&store)?;
    let mut runtime = store.regular.lock().map_err(|_| "native.recovery")?;
    runtime.set_runtime_lookup(installed, status);
    Ok(())
}

async fn refresh_for(app: &AppHandle, installed: &InstalledBuild) -> Res<()> {
    let key = compatibility::pinned_key()?;
    let build = &installed.version;
    let Some(candidate) = release_for(build, &github::releases().await?)? else {
        return Ok(());
    };
    let cache_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "native.runtimeUnavailable")?;
    let cache = cache::Cache::new(cache_dir, build)?;
    cache.accept(&candidate)?;
    let measured = {
        let store = app.state::<Store>();
        let _owner = lock_regular_owner(&store)?;
        let runtime = store.regular.lock().map_err(|_| "native.recovery")?;
        if runtime.installed_build() != Some(installed)
            || runtime.has_seen_update(build, candidate.revision)
        {
            return Ok(());
        }
        runtime.measured(installed)
    };
    let manifest = github::download_asset(&candidate.manifest).await?;
    let pins = assets::parse_pins(&manifest).map_err(|_| "native.runtimeUnavailable")?;
    if &pins.version != build {
        return Err("native.unsupportedBuild".into());
    }
    if pins
        .artifact_digests()
        .into_iter()
        .zip(&candidate.files)
        .any(|(digest, asset)| !digest.eq_ignore_ascii_case(&asset.sha256))
    {
        return Err("native.runtimeVerificationFailed".into());
    }
    if key.is_some() && (candidate.compatibility.is_none() || candidate.signature.is_none()) {
        return Err("native.runtimeVerificationFailed".into());
    }
    let sidecar = optional_download(candidate.compatibility.as_ref()).await?;
    let signature = optional_download(candidate.signature.as_ref()).await?;
    let mut features = compatibility::verify(
        key,
        sidecar.as_deref(),
        signature.as_deref(),
        &manifest,
        build,
        candidate.revision,
    )?;
    if let Some(sidecar) = optional_download(candidate.compatibility_v2.as_ref()).await? {
        let signature = optional_download(candidate.signature_v2.as_ref()).await?;
        features = features.extend(compatibility::read(
            2,
            key,
            &sidecar,
            signature.as_deref(),
            &manifest,
            build,
            candidate.revision,
        )?)?;
    }
    let measured = match measured {
        Some(measured) => measured,
        None => {
            let installed = installed.clone();
            tauri::async_runtime::spawn_blocking(move || Measured::take(&installed))
                .await
                .map_err(|_| "native.runtimeUnavailable")?
                .ok_or("native.unsupportedBuild")?
        }
    };
    if !measured.matches(installed, &pins) {
        return Err("native.unsupportedBuild".into());
    }
    let files = download_files(&cache, &candidate, github::download_asset).await?;
    let mut verified = assets::Runtime::downloaded(pins, candidate.revision, features, files)
        .map_err(|_| "native.runtimeUnavailable")?;
    verified
        .features
        .qualify_stack_palette(candidate.revision, &assets::sha256(&manifest));
    let app = app.clone();
    let installed = installed.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<Store>();
        let _owner = lock_regular_owner(&store)?;
        let mut runtime = store.regular.lock().map_err(|_| "native.recovery")?;
        runtime.observe_installation()?;
        if runtime.installed_build() != Some(&installed) {
            return Err("native.selectionChanged".into());
        }
        runtime.record_measurement(measured);
        cache.commit(&verified, &candidate)?;
        runtime.offer_update(verified)
    })
    .await
    .map_err(|_| "native.runtimeUnavailable")?
}

#[cfg(test)]
mod tests;
