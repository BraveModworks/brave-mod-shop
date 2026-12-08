//! Revision-bound activation, Stop, recovery and operator-approved restart.
//! Consent prompts, native runtime assets and paths are owned by Rust.
#[cfg(all(windows, feature = "regular-profile-dev"))]
use super::diagnostic::Operation;
#[cfg(not(all(windows, feature = "regular-profile-dev")))]
enum Operation {
    Enable,
    Disable,
    Recover,
}
use super::{ActivationStep, Package, RegularRuntime, RegularStatus};
use crate::{
    lock_regular_owner,
    prompt::{self, Fact, Prompt, Tags, Tone},
    Res, Store,
};
use bms_manager::PreviewManager;
use tauri::{ipc::Channel, Manager, State};

/// The capabilities the regular-profile runtime applies.
const CAPABILITIES: [&str; 3] = ["ui.layout.tabs", "ui.layout.rows", "ui.tab-groups"];

#[tauri::command]
pub(crate) async fn regular_status(s: State<'_, Store>) -> Res<RegularStatus> {
    Ok(snapshot(&s)?.0)
}

#[tauri::command]
pub(crate) async fn set_crash_logging(s: State<'_, Store>, enabled: bool) -> Res<RegularStatus> {
    #[cfg(all(windows, feature = "regular-profile-dev"))]
    {
        let _owner = lock_regular_owner(&s)?;
        let mut runtime = s.regular.lock().map_err(|_| "native.crashLoggingFailed")?;
        runtime.set_crash_logging(enabled)?;
        Ok(runtime.status())
    }
    #[cfg(not(all(windows, feature = "regular-profile-dev")))]
    {
        let _ = (s, enabled);
        Err("native.runtimeUnavailable".into())
    }
}

fn snapshot(s: &State<'_, Store>) -> Res<(RegularStatus, u64)> {
    let _owner = lock_regular_owner(s)?;
    let mut runtime = s.regular.lock().map_err(|_| "native.recovery")?;
    Ok((runtime.status(), runtime.generation()))
}

fn selection(s: &State<'_, Store>, id: &str, digest: &str, revision: u64) -> Res<(String, u64)> {
    let guard = lock_regular_owner(s)?;
    let manager = guard.as_ref().map_err(|_| "native.selectionChanged")?;
    let mut runtime = s.regular.lock().map_err(|_| "native.recovery")?;
    runtime.preflight()?;
    manager
        .read_exact_tab_preview(id, digest, revision)
        .map_err(|_| "native.selectionChanged")?;
    manager
        .inspect_preview(id)
        .map(|p| (p.version().to_string(), runtime.generation()))
        .map_err(|_| "native.selectionChanged".into())
}

// Bounded process waits happen away from the UI thread, holding writer
// ownership and revalidating the exact session generation after consent.
async fn apply(
    app: tauri::AppHandle,
    generation: u64,
    kind: Operation,
    package_id: Option<String>,
    operation: impl FnOnce(&PreviewManager, &mut RegularRuntime) -> Res<()> + Send + 'static,
) -> Res<RegularStatus> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<Store>();
        let guard = lock_regular_owner(&store)?;
        let manager = guard.as_ref().map_err(|_| "native.selectionChanged")?;
        let mut runtime = store.regular.lock().map_err(|_| "native.recovery")?;
        if runtime.generation() != generation {
            return Err("native.selectionChanged".into());
        }
        #[cfg(all(windows, feature = "regular-profile-dev"))]
        {
            let package = package_id.as_ref().and_then(|id| {
                manager
                    .entries()
                    .iter()
                    .find(|entry| &entry.id == id)
                    .map(|entry| Package {
                        id: entry.id.clone(),
                        version: entry.version.clone(),
                    })
            });
            runtime.log_operation(kind, package.as_ref(), |runtime| {
                operation(manager, runtime)
            })?;
        }
        #[cfg(not(all(windows, feature = "regular-profile-dev")))]
        {
            let _ = (kind, package_id);
            operation(manager, &mut runtime)?;
        }
        Ok(runtime.status())
    })
    .await
    .map_err(|_| "native.startFailed".to_string())?
}

/// Asks before applying the exact SDK package to the regular Brave profile.
fn consent(id: &str, version: &str, sha256: &str) -> Prompt {
    Prompt {
        tone: Tone::Warning,
        title: "native.consentTitle",
        body: "native.consentBody",
        confirm: "native.restartConfirm",
        facts: vec![
            Fact {
                label: "common.package",
                value: id.to_owned(),
            },
            Fact {
                label: "common.version",
                value: version.to_owned(),
            },
            Fact {
                label: "prompt.sha256",
                value: sha256.to_owned(),
            },
        ],
        tags: Some(Tags {
            label: "preview.capabilities",
            items: CAPABILITIES.map(str::to_owned).to_vec(),
        }),
    }
}

fn disable(id: &str) -> Prompt {
    Prompt {
        tone: Tone::Warning,
        title: "native.disableTitle",
        body: "native.disableBody",
        confirm: "native.restartConfirm",
        facts: vec![Fact {
            label: "common.package",
            value: id.to_owned(),
        }],
        tags: None,
    }
}

/// Asks the person to acknowledge recovery after an unclean session.
fn recovery() -> Prompt {
    Prompt {
        tone: Tone::Warning,
        title: "native.recoverTitle",
        body: "native.recoverBody",
        confirm: "native.recover",
        facts: Vec::new(),
        tags: None,
    }
}

#[tauri::command]
pub(crate) async fn enable_regular_preview(
    app: tauri::AppHandle,
    s: State<'_, Store>,
    id: String,
    sha256: String,
    revision: u64,
    on_progress: Channel<ActivationStep>,
) -> Res<RegularStatus> {
    let (version, generation) = selection(&s, &id, &sha256, revision)?;
    let approved = prompt::confirm(&app, &consent(&id, &version, &sha256))
        .await
        .map_err(|_| "native.startFailed")?;
    if !approved {
        return Ok(snapshot(&s)?.0);
    }
    let progress = move |step| {
        let _ = on_progress.send(step);
    };
    progress(ActivationStep::CHECKING);
    apply(
        app,
        generation,
        Operation::Enable,
        Some(id.clone()),
        move |manager, runtime| {
            let bytes = manager
                .read_exact_tab_preview(&id, &sha256, revision)
                .map_err(|_| "native.selectionChanged")?;
            runtime.start(Package { id, version }, &sha256, &bytes, progress)
        },
    )
    .await
}

#[tauri::command]
pub(crate) async fn disable_regular_preview(
    app: tauri::AppHandle,
    s: State<'_, Store>,
) -> Res<RegularStatus> {
    let (status, generation) = snapshot(&s)?;
    let Some(id) = status.id.clone() else {
        return Ok(status);
    };
    let approved = prompt::confirm(&app, &disable(&id))
        .await
        .map_err(|_| "native.startFailed")?;
    if !approved {
        return Ok(snapshot(&s)?.0);
    }
    apply(
        app,
        generation,
        Operation::Disable,
        Some(id.clone()),
        move |_, runtime| {
            if runtime.status().id.as_deref() != Some(id.as_str()) {
                return Err("native.selectionChanged".into());
            }
            runtime.stop_and_restart()
        },
    )
    .await
}

#[tauri::command]
pub(crate) async fn recover_regular_preview(
    app: tauri::AppHandle,
    s: State<'_, Store>,
) -> Res<RegularStatus> {
    let (status, generation) = snapshot(&s)?;
    if status.phase != "recovery" {
        return Ok(status);
    }
    let approved = prompt::confirm(&app, &recovery())
        .await
        .map_err(|_| "native.startFailed")?;
    if !approved {
        return Ok(snapshot(&s)?.0);
    }
    apply(app, generation, Operation::Recover, None, |_, runtime| {
        if runtime.status().phase != "recovery" {
            return Err("native.selectionChanged".into());
        }
        runtime.recover_and_restart()
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_names_the_exact_package_digest_and_capabilities() {
        let prompt = consent("org.example.tabs", "1.2.3", "ab12");
        assert_eq!(prompt.tone, Tone::Warning);
        let facts: Vec<_> = prompt
            .facts
            .iter()
            .map(|fact| (fact.label, fact.value.as_str()))
            .collect();
        assert_eq!(
            facts,
            [
                ("common.package", "org.example.tabs"),
                ("common.version", "1.2.3"),
                ("prompt.sha256", "ab12"),
            ]
        );
        assert_eq!(prompt.tags.unwrap().items, CAPABILITIES);
    }

    #[test]
    fn regular_prompt_keys_are_in_every_catalog() {
        for prompt in [consent("id", "1.0.0", "00"), disable("id"), recovery()] {
            prompt::assert_keys_in_catalogs(&prompt);
        }
    }
}
