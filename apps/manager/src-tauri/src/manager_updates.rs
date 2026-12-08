//! Manager self-update is a GitHub-verified development-preview channel.
//! No generic updater permissions, URLs, paths or executable bytes enter IPC.
use crate::{Res, Store};
use serde::Serialize;
use tauri::{AppHandle, State};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateStatus {
    current: String,
    enabled: bool,
    version: Option<String>,
}

#[cfg(all(windows, feature = "regular-profile-dev"))]
pub(crate) mod github;
#[cfg(all(windows, feature = "regular-profile-dev"))]
pub(crate) mod release;

#[tauri::command]
pub(crate) async fn check_manager_update(app: AppHandle) -> Res<UpdateStatus> {
    let current = app.package_info().version.to_string();
    #[cfg(all(windows, feature = "regular-profile-dev"))]
    if github::enabled(&app) {
        let update = github::check(&app).await?;
        return Ok(UpdateStatus {
            current,
            enabled: true,
            version: update.map(|u| u.version),
        });
    }
    Ok(UpdateStatus {
        current,
        enabled: false,
        version: None,
    })
}

#[tauri::command]
pub(crate) async fn install_manager_update(
    app: AppHandle,
    s: State<'_, Store>,
    version: String,
) -> Res<()> {
    #[cfg(all(windows, feature = "regular-profile-dev"))]
    return github::install(app, s, version).await;
    #[cfg(not(all(windows, feature = "regular-profile-dev")))]
    {
        let _ = (app, s, version);
        Err("appUpdate.desktopUnavailable".into())
    }
}
