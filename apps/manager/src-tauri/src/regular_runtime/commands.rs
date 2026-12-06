//! IPC exposes only a revision-bound SDK selection and a stop request.
//! Consent text, native runtime assets and paths are owned by Rust.
use super::RegularStatus;
use crate::{lock_regular_owner, with_prefs, Prefs, Res, Store};
use bms_manager::preferences::Locale;
use tauri::State;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

#[tauri::command]
pub(crate) async fn regular_status(s: State<'_, Store>) -> Res<RegularStatus> {
    let _owner = lock_regular_owner(&s)?;
    Ok(s.regular.lock().map_err(|_| "native.recovery")?.status())
}

fn selection(s: &State<'_, Store>, id: &str, digest: &str, revision: u64) -> Res<String> {
    let guard = lock_regular_owner(s)?;
    let manager = guard.as_ref().map_err(|_| "native.selectionChanged")?;
    s.regular
        .lock()
        .map_err(|_| "native.recovery")?
        .preflight()?;
    manager
        .read_exact_tab_preview(id, digest, revision)
        .map_err(|_| "native.selectionChanged")?;
    manager
        .inspect_preview(id)
        .map(|p| p.version().to_string())
        .map_err(|_| "native.selectionChanged".into())
}

fn consent_copy(locale: Locale, recover: bool) -> Res<(String, String)> {
    let source = match locale {
        Locale::English => include_str!("../../../src/lib/locales/en-US.json"),
        Locale::Portuguese => include_str!("../../../src/lib/locales/pt-PT.json"),
        Locale::Spanish => include_str!("../../../src/lib/locales/es.json"),
        Locale::German => include_str!("../../../src/lib/locales/de.json"),
    };
    let catalog: serde_json::Value =
        serde_json::from_str(source).map_err(|_| "native.startFailed")?;
    let read = |key: &str| {
        catalog[key]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "native.startFailed".to_string())
    };
    if recover {
        Ok((read("native.recoverTitle")?, read("native.recoverBody")?))
    } else {
        Ok((read("native.consentTitle")?, read("native.consentBody")?))
    }
}

#[tauri::command]
pub(crate) async fn enable_regular_preview(
    app: tauri::AppHandle,
    s: State<'_, Store>,
    p: State<'_, Prefs>,
    id: String,
    sha256: String,
    revision: u64,
) -> Res<RegularStatus> {
    let version = selection(&s, &id, &sha256, revision)?;
    let locale = with_prefs(&p, |store| {
        store
            .snapshot()
            .map(|snapshot| snapshot.preferences.appearance.locale)
            .map_err(|_| "native.startFailed".to_string())
    })?;
    let (title, body) = consent_copy(locale, false)?;
    let approved = app.dialog().message(format!(
        "{body}\n\n{id} {version}\nSHA-256: {sha256}\n\nui.layout.tabs, ui.layout.rows, ui.tab-groups"
    )).title(title).buttons(MessageDialogButtons::OkCancel).blocking_show();
    let guard = lock_regular_owner(&s)?;
    let mut runtime = s.regular.lock().map_err(|_| "native.recovery")?;
    if !approved {
        return Ok(runtime.status());
    }
    let bytes = guard
        .as_ref()
        .map_err(|_| "native.selectionChanged")?
        .read_exact_tab_preview(&id, &sha256, revision)
        .map_err(|_| "native.selectionChanged")?;
    runtime.start(id, &sha256, &bytes)?;
    Ok(runtime.status())
}

#[tauri::command]
pub(crate) async fn disable_regular_preview(s: State<'_, Store>) -> Res<RegularStatus> {
    let _owner = lock_regular_owner(&s)?;
    let mut runtime = s.regular.lock().map_err(|_| "native.recovery")?;
    runtime.stop();
    Ok(runtime.status())
}

#[tauri::command]
pub(crate) async fn recover_regular_preview(
    app: tauri::AppHandle,
    s: State<'_, Store>,
    p: State<'_, Prefs>,
) -> Res<RegularStatus> {
    // Do not display a recovery prompt in a manager without writer ownership.
    drop(lock_regular_owner(&s)?);
    let locale = with_prefs(&p, |store| {
        store
            .snapshot()
            .map(|snapshot| snapshot.preferences.appearance.locale)
            .map_err(|_| "native.startFailed".to_string())
    })?;
    let (title, body) = consent_copy(locale, true)?;
    let approved = app
        .dialog()
        .message(body)
        .title(title)
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show();
    let _owner = lock_regular_owner(&s)?;
    let mut runtime = s.regular.lock().map_err(|_| "native.recovery")?;
    if approved {
        runtime.recover()?;
    }
    Ok(runtime.status())
}
