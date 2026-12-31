#[cfg(any(windows, native_runtime))]
use super::release::VerifiedAsset;
use super::release::{self, Channel, Release, Update, MAX_INSTALLER, RELEASES};
use crate::{
    lock_regular_owner,
    prompt::{self, Fact, Prompt, Tone},
    Res, Store,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri::{AppHandle, State};

#[cfg(target_os = "linux")]
mod appimage;
#[cfg(windows)]
mod setup;

const IDENTIFIER: &str = "community.bravemodworks.sdk-native-preview";
const MANAGER_IDENTIFIER: &str = "community.bravemodworks.manager";
const MANAGER_PRODUCT_NAME: &str = "BraveModworks";
const MAX_METADATA: usize = 4 * 1024 * 1024;
static INSTALLING: AtomicBool = AtomicBool::new(false);

struct InstallGuard;
impl Drop for InstallGuard {
    fn drop(&mut self) {
        INSTALLING.store(false, Ordering::Release);
    }
}

pub(super) fn channel(app: &AppHandle) -> Option<Channel> {
    let config = app.config();
    let version = &app.package_info().version;
    if config.identifier == IDENTIFIER && Channel::SdkPreview.allows_version(version) {
        Some(Channel::SdkPreview)
    } else if config.identifier == MANAGER_IDENTIFIER
        && config.product_name.as_deref() == Some(MANAGER_PRODUCT_NAME)
        && Channel::BetaOrStable.allows_version(version)
    {
        Some(Channel::BetaOrStable)
    } else {
        None
    }
}

#[cfg(windows)]
pub(crate) fn enabled(app: &AppHandle) -> bool {
    channel(app).is_some()
}

/// A build folder has nothing to update.
#[cfg(target_os = "linux")]
pub(crate) fn enabled(app: &AppHandle) -> bool {
    channel(app).is_some() && crate::linux::install() != crate::linux::Install::Development
}

/// Whether the person installs updates with their package manager.
pub(crate) fn manual() -> bool {
    #[cfg(target_os = "linux")]
    return matches!(crate::linux::install(), crate::linux::Install::Package(_));
    #[cfg(windows)]
    false
}

fn client(download: bool) -> Res<reqwest::Client> {
    let redirects = if download {
        reqwest::redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            if attempt.previous().len() < 5
                && url.scheme() == "https"
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && matches!(
                    url.host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.error("unexpected release redirect")
            }
        })
    } else {
        reqwest::redirect::Policy::none()
    };
    reqwest::Client::builder()
        .user_agent("BraveModworks Manager")
        .timeout(Duration::from_secs(if download { 120 } else { 30 }))
        .redirect(redirects)
        .build()
        .map_err(|_| "appUpdate.checkFailed".into())
}

async fn read_bounded(mut response: reqwest::Response, limit: usize) -> Res<Vec<u8>> {
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|length| length > limit as u64)
    {
        return Err("appUpdate.failed".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "appUpdate.failed")? {
        if chunk.len() > limit - bytes.len() {
            return Err("appUpdate.failed".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) async fn check(app: &AppHandle) -> Res<Option<Update>> {
    let Some(channel) = channel(app) else {
        return Err("appUpdate.desktopUnavailable".into());
    };
    release::select_for(channel, &app.package_info().version, &releases().await?)
}

pub(crate) async fn releases() -> Res<Vec<Release>> {
    let response = client(false)?
        .get(RELEASES)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| "appUpdate.checkFailed")?;
    let bytes = read_bounded(response, MAX_METADATA)
        .await
        .map_err(|_| "appUpdate.checkFailed")?;
    serde_json::from_slice(&bytes).map_err(|_| "appUpdate.checkFailed".into())
}

#[cfg(any(windows, native_runtime))]
pub(crate) async fn download_asset(asset: &VerifiedAsset) -> Res<Vec<u8>> {
    let bytes = fetch_asset(&asset.url, asset.size).await?;
    if !asset.matches(&bytes) {
        return Err("appUpdate.failed".into());
    }
    Ok(bytes)
}

fn idle(s: &State<'_, Store>) -> Res<()> {
    let _owner = lock_regular_owner(s)?;
    s.regular
        .lock()
        .map_err(|_| "native.recovery")?
        .allow_mutation()
}

fn consent(version: &str) -> Prompt {
    Prompt {
        tone: Tone::Warning,
        title: "appUpdate.now",
        body: if cfg!(target_os = "linux") {
            "appUpdate.appImageConsent"
        } else {
            "appUpdate.desktopConsent"
        },
        confirm: "appUpdate.now",
        facts: vec![Fact {
            label: "common.version",
            value: version.to_owned(),
        }],
        tags: None,
    }
}

async fn download(update: &Update) -> Res<Vec<u8>> {
    let bytes = fetch_asset(&update.url, update.size().min(MAX_INSTALLER)).await?;
    update.verify(&bytes)?;
    Ok(bytes)
}

async fn fetch_asset(url: &str, limit: usize) -> Res<Vec<u8>> {
    let response = client(true)?
        .get(url)
        .send()
        .await
        .map_err(|_| "appUpdate.failed")?;
    read_bounded(response, limit).await
}

pub(super) async fn install(app: AppHandle, s: State<'_, Store>, version: String) -> Res<()> {
    if INSTALLING.swap(true, Ordering::AcqRel) {
        return Err("native.busy".into());
    }
    let _guard = InstallGuard;
    idle(&s)?;
    let update = check(&app)
        .await?
        .filter(|u| u.version == version)
        .ok_or("appUpdate.checkFailed")?;
    #[cfg(target_os = "linux")]
    let image = match crate::linux::install() {
        crate::linux::Install::AppImage(image) => image,
        crate::linux::Install::Package(_) => {
            return crate::linux::open(update.page().as_ref());
        }
        crate::linux::Install::Development => return Err("appUpdate.desktopUnavailable".into()),
    };
    if !prompt::confirm(&app, &consent(&update.version))
        .await
        .map_err(|_| "appUpdate.failed")?
    {
        return Ok(());
    }
    let bytes = download(&update).await?;
    #[cfg(windows)]
    let staged = setup::stage(&app, &update, &bytes)?;
    #[cfg(target_os = "linux")]
    let staged = appimage::stage(&image, &update, &bytes)?;
    // No new native session or store mutation can race the verified setup
    // handoff. Exit only after setup, or the new AppImage, successfully starts.
    let _owner = lock_regular_owner(&s)?;
    let mut regular = s.regular.lock().map_err(|_| "native.recovery")?;
    regular.allow_mutation()?;
    staged.launch(&update)?;
    // Windows would keep showing the icon of a process that just ends.
    #[cfg(windows)]
    app.cleanup_before_exit();
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_is_localized_and_names_the_version() {
        let prompt = consent("0.2.0-sdk-preview.2");
        crate::prompt::assert_keys_in_catalogs(&prompt);
        assert_eq!(prompt.facts[0].value, "0.2.0-sdk-preview.2");
    }
}
