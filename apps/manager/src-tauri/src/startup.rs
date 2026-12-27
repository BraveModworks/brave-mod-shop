//! Opt-in start at sign-in. Registration and launch requests are deliberately
//! separate: a settings change never launches Brave in the current session.
use crate::Res;
use serde::Serialize;
use std::ffi::OsString;
use tauri::AppHandle;
#[cfg(windows)]
use {
    crate::installer::startup::{installed, Mode, ORDERED},
    std::sync::Mutex,
    tauri::Manager,
};

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    available: bool,
    enabled: bool,
    open_brave: bool,
    at_sign_in: bool,
    browser_running: bool,
}

pub(crate) struct SignIn {
    #[cfg(windows)]
    pending: Mutex<bool>,
}

impl SignIn {
    pub fn new(_args: &[OsString]) -> Self {
        Self {
            #[cfg(windows)]
            pending: Mutex::new(matches!(_args, [flag] if flag == ORDERED)),
        }
    }
}

/// Linux starts only the manager. It then offers to start Brave with the mods
/// used last, but doesn't open Brave by itself.
#[cfg(target_os = "linux")]
fn linux_status(app: &AppHandle, change: Option<bool>) -> Res<Status> {
    use crate::linux::{
        autostart::{Entry, Mode},
        install,
    };
    use tauri::Manager;
    let config = app.path().config_dir().map_err(|_| "startup.failed")?;
    let Some(entry) = Entry::new(&config, &app.config().identifier, install()) else {
        return if change.is_some() {
            Err("startup.unavailable".into())
        } else {
            Ok(Status::default())
        };
    };
    if let Some(enabled) = change {
        entry.set(enabled).map_err(|_| "startup.failed")?;
    }
    let mode = entry.mode().map_err(|_| "startup.failed")?;
    Ok(Status {
        available: mode != Mode::Foreign,
        enabled: mode == Mode::Enabled,
        ..Status::default()
    })
}

#[cfg(windows)]
fn browser_running() -> bool {
    #[cfg(feature = "regular-profile-dev")]
    {
        bms_supervisor::RuntimeTabPreview::regular_browser_running().unwrap_or(true)
    }
    #[cfg(not(feature = "regular-profile-dev"))]
    false
}

#[cfg(windows)]
fn status(app: &AppHandle, change: Option<Mode>) -> Res<Status> {
    let state = app.state::<SignIn>();
    let mut pending = state.pending.lock().map_err(|_| "startup.failed")?;
    let Some(shortcut) = installed(app.config()).map_err(|_| "startup.failed")? else {
        *pending = false;
        return if change.is_some() {
            Err("startup.unavailable".into())
        } else {
            Ok(Status::default())
        };
    };
    if let Some(desired) = change {
        *pending = false;
        shortcut.set(desired).map_err(|_| "startup.failed")?;
    }
    let mode = shortcut.mode().map_err(|_| "startup.failed")?;
    let open_brave = mode == Mode::Ordered;
    *pending &= open_brave;
    let browser_running = browser_running();
    let at_sign_in = *pending;
    if browser_running {
        *pending = false;
    }
    Ok(Status {
        available: mode != Mode::Foreign,
        enabled: matches!(mode, Mode::Manager | Mode::Ordered),
        open_brave,
        at_sign_in,
        browser_running,
    })
}

#[tauri::command]
pub(crate) async fn get_startup(app: AppHandle) -> Res<Status> {
    #[cfg(windows)]
    return tauri::async_runtime::spawn_blocking(move || status(&app, None))
        .await
        .map_err(|_| "startup.failed")?;
    #[cfg(target_os = "linux")]
    return linux_status(&app, None);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = app;
        Ok(Status::default())
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn consent(open_brave: bool) -> crate::prompt::Prompt {
    use crate::prompt::{Prompt, Tone};
    Prompt {
        tone: Tone::Warning,
        title: "startup.consentTitle",
        body: if open_brave {
            "startup.orderedBody"
        } else {
            "startup.managerBody"
        },
        confirm: "startup.confirm",
        facts: Vec::new(),
        tags: None,
    }
}

#[tauri::command]
pub(crate) async fn set_startup(app: AppHandle, enabled: bool, open_brave: bool) -> Res<Status> {
    #[cfg(windows)]
    {
        let mode = match (enabled, open_brave) {
            (false, _) => Mode::Disabled,
            (true, false) => Mode::Manager,
            (true, true) if cfg!(feature = "regular-profile-dev") => Mode::Ordered,
            _ => return Err("startup.unavailable".into()),
        };
        if enabled {
            let current = get_startup(app.clone()).await?;
            if !current.available {
                return Err("startup.unavailable".into());
            }
            if current.enabled && current.open_brave == open_brave {
                return Ok(current);
            }
            if !crate::prompt::confirm(&app, &consent(open_brave))
                .await
                .map_err(|_| "startup.failed")?
            {
                return get_startup(app).await;
            }
        }
        tauri::async_runtime::spawn_blocking(move || status(&app, Some(mode)))
            .await
            .map_err(|_| "startup.failed")?
    }
    #[cfg(target_os = "linux")]
    {
        if open_brave {
            return Err("startup.unavailable".into());
        }
        let current = linux_status(&app, None)?;
        if enabled == current.enabled {
            return Ok(current);
        }
        if enabled
            && !crate::prompt::confirm(&app, &consent(false))
                .await
                .map_err(|_| "startup.failed")?
        {
            return Ok(current);
        }
        linux_status(&app, Some(enabled))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (app, enabled, open_brave);
        Err("startup.unavailable".into())
    }
}

#[cfg(all(windows, feature = "regular-profile-dev"))]
fn consume(pending: &mut bool, ordered: bool, running: bool) -> Res<()> {
    if !std::mem::take(pending) || !ordered {
        return Err("startup.unavailable".into());
    }
    if running {
        return Err("startup.alreadyRunning".into());
    }
    Ok(())
}

/// Stock and mod startup share a single claim. Cancellation never falls
/// through to a second launch. The shortcut is checked again on use.
pub(crate) fn claim(app: &AppHandle) -> Res<()> {
    #[cfg(all(windows, feature = "regular-profile-dev"))]
    {
        let state = app.state::<SignIn>();
        let mut pending = state.pending.lock().map_err(|_| "startup.failed")?;
        let ordered = installed(app.config())
            .map_err(|_| "startup.failed")?
            .is_some_and(|link| link.mode().is_ok_and(|mode| mode == Mode::Ordered));
        consume(&mut pending, ordered, browser_running())
    }
    #[cfg(not(all(windows, feature = "regular-profile-dev")))]
    {
        let _ = app;
        Err("startup.unavailable".into())
    }
}

#[tauri::command]
pub(crate) async fn launch_startup_brave(app: AppHandle) -> Res<bool> {
    #[cfg(all(windows, feature = "regular-profile-dev"))]
    return tauri::async_runtime::spawn_blocking(move || {
        match claim(&app) {
            Err(e) if matches!(e.as_str(), "startup.unavailable" | "startup.alreadyRunning") => {
                return Ok(false)
            }
            result => result?,
        }
        let store = app.state::<crate::Store>();
        let guard = crate::lock_regular_owner(&store)?;
        let manager = guard.as_ref().map_err(|_| "native.selectionChanged")?;
        if manager.safe_mode() || manager.active_preview().is_some() {
            return Ok(false);
        }
        let mut runtime = store.regular.lock().map_err(|_| "native.recovery")?;
        match runtime.launch_stock_at_sign_in() {
            Err(e) if e == "startup.alreadyRunning" => Ok(false),
            result => result.map(|_| true),
        }
    })
    .await
    .map_err(|_| "startup.failed")?;
    #[cfg(not(all(windows, feature = "regular-profile-dev")))]
    {
        let _ = app;
        Ok(false)
    }
}

#[cfg(all(test, windows, feature = "regular-profile-dev"))]
mod tests {
    use super::*;

    #[test]
    fn registration_consent_distinguishes_the_two_modes() {
        assert_eq!(consent(false).body, "startup.managerBody");
        assert_eq!(consent(true).body, "startup.orderedBody");
        assert_eq!(consent(true).tone, crate::prompt::Tone::Warning);
    }

    #[test]
    fn only_a_single_exact_sign_in_flag_can_request_a_launch() {
        for args in [vec![], vec!["--start-at-sign-in"], vec![ORDERED, "other"]] {
            let state = SignIn::new(&args.into_iter().map(OsString::from).collect::<Vec<_>>());
            assert!(!state.pending.into_inner().unwrap());
        }
        let mut pending = SignIn::new(&[ORDERED.into()]).pending.into_inner().unwrap();
        assert_eq!(consume(&mut pending, true, false), Ok(()));
        assert!(consume(&mut pending, true, false).is_err());
    }

    #[test]
    fn a_revoked_shortcut_or_running_browser_cancels_the_sign_in_request() {
        for (ordered, running) in [(false, false), (true, true)] {
            let mut pending = true;
            assert!(consume(&mut pending, ordered, running).is_err());
            assert!(!pending);
        }
    }
}
