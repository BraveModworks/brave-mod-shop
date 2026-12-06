use crate::{lock_regular_owner, with_prefs, Prefs, Res, Store};
use bms_manager::preferences::Locale;
use semver::Version;
use std::{sync::atomic::{AtomicBool, Ordering}, time::Duration};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri_plugin_updater::{Update, UpdaterExt};

const IDENTIFIER: &str = "community.bravemodworks.sdk-native-preview";
const ASSET: &str = "BraveModworks-SDK-Native-Development-Preview-setup.exe";
const KEY: Option<&str> = option_env!("BMS_PREVIEW_UPDATER_PUBLIC_KEY");
static INSTALLING: AtomicBool = AtomicBool::new(false);
struct InstallGuard;
impl Drop for InstallGuard {
    fn drop(&mut self) { INSTALLING.store(false, Ordering::Release); }
}

fn preview_version(v: &Version) -> bool {
    v.build.is_empty() && v.pre.as_str().strip_prefix("sdk-preview.")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}
fn newer(current: &Version, next: &Version) -> bool {
    preview_version(current) && preview_version(next) && next > current
}
fn expected_url(version: &str) -> String {
    format!("https://github.com/BraveModworks/brave-mod-shop/releases/download/v{version}/{ASSET}")
}

pub(super) fn enabled(app: &AppHandle) -> bool {
    app.config().identifier == IDENTIFIER && preview_version(&app.package_info().version)
        && KEY.is_some_and(|key| !key.trim().is_empty())
}

pub(super) fn register(app: &mut tauri::App) -> tauri::Result<()> {
    if enabled(app.handle()) {
        app.handle().plugin(tauri_plugin_updater::Builder::new()
            .pubkey(KEY.unwrap()).installer_arg("--install").build())?;
    }
    Ok(())
}

pub(super) async fn check(app: &AppHandle) -> Res<Option<Update>> {
    if !enabled(app) { return Err("appUpdate.desktopUnavailable".into()); }
    let update = app.updater_builder().timeout(Duration::from_secs(30))
        .version_comparator(|current, release| newer(&current, &release.version))
        .build().map_err(|_| "appUpdate.checkFailed")?
        .check().await.map_err(|_| "appUpdate.checkFailed")?;
    if let Some(update) = &update {
        if update.download_url.as_str() != expected_url(&update.version) {
            return Err("appUpdate.checkFailed".into());
        }
    }
    Ok(update)
}

fn idle(s: &State<'_, Store>) -> Res<()> {
    let _owner = lock_regular_owner(s)?;
    s.regular.lock().map_err(|_| "native.recovery")?.allow_mutation()
}

fn consent(app: &AppHandle, p: &State<'_, Prefs>, update: &Update) -> Res<bool> {
    let locale = with_prefs(p, |store| store.snapshot()
        .map(|s| s.preferences.appearance.locale).map_err(|_| "appUpdate.failed".into()))?;
    let source = match locale {
        Locale::English => include_str!("../../../src/lib/locales/en-US.json"),
        Locale::Portuguese => include_str!("../../../src/lib/locales/pt-PT.json"),
        Locale::Spanish => include_str!("../../../src/lib/locales/es.json"),
        Locale::German => include_str!("../../../src/lib/locales/de.json"),
    };
    let strings: serde_json::Value = serde_json::from_str(source).map_err(|_| "appUpdate.failed")?;
    let title = strings["appUpdate.now"].as_str().ok_or("appUpdate.failed")?;
    let body = strings["appUpdate.desktopConsent"].as_str().ok_or("appUpdate.failed")?
        .replace("{version}", &update.version);
    Ok(app.dialog().message(body).title(title).buttons(MessageDialogButtons::OkCancel).blocking_show())
}

pub(super) async fn install(app: AppHandle, s: State<'_, Store>, p: State<'_, Prefs>, version: String) -> Res<()> {
    if INSTALLING.swap(true, Ordering::AcqRel) { return Err("native.busy".into()); }
    let _guard = InstallGuard;
    idle(&s)?;
    let update = check(&app).await?.filter(|u| u.version == version)
        .ok_or("appUpdate.checkFailed")?;
    if !consent(&app, &p, &update)? { return Ok(()); }
    // The audited updater verifies the artifact AND its signed version. It
    // receives only the fixed GitHub release URL selected by this channel.
    let bytes = update.download(|_, _| {}, || {}).await.map_err(|_| "appUpdate.failed")?;
    // Recheck after network/consent. Hold the owner and runtime guards until
    // the installer handoff so another native activation cannot race it.
    let _owner = lock_regular_owner(&s)?;
    let mut regular = s.regular.lock().map_err(|_| "native.recovery")?;
    regular.allow_mutation()?;
    update.install(bytes).map_err(|_| "appUpdate.failed".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(s: &str) -> Version { Version::parse(s).unwrap() }
    #[test]
    fn only_strictly_newer_versions_on_the_same_channel() {
        let current = v("0.2.0-sdk-preview.1");
        for next in ["0.2.0-sdk-preview.2", "0.2.0-sdk-preview.10", "0.2.1-sdk-preview.1", "0.3.0-sdk-preview.1"] {
            assert!(newer(&current, &v(next)), "{next}");
        }
        for next in ["0.2.0-sdk-preview.1", "0.1.9-sdk-preview.9", "0.3.0", "0.3.0-alpha.1", "0.3.0-sdk-preview.x", "0.3.0-sdk-preview.1+other"] {
            assert!(!newer(&current, &v(next)), "{next}");
        }
        assert!(!newer(&v("0.2.0"), &v("0.3.0-sdk-preview.1")));
    }
}
