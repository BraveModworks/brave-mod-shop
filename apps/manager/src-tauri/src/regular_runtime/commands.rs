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
use super::{Package, RegularRuntime, RegularStatus};
use crate::{
    lock_regular_owner,
    prompt::{self, Fact, Prompt, Tags, Tone},
    Res, Store,
};
use bms_manager::PreviewManager;
use tauri::{Manager, State};

#[tauri::command]
pub(crate) async fn regular_status(app: tauri::AppHandle) -> Res<RegularStatus> {
    tauri::async_runtime::spawn_blocking(move || Ok(snapshot(&app.state::<Store>())?.0))
        .await
        .map_err(|_| "native.runtimeUnavailable")?
}

#[tauri::command]
pub(crate) async fn check_runtime_update(
    app: tauri::AppHandle,
    s: State<'_, Store>,
) -> Res<RegularStatus> {
    #[cfg(all(windows, feature = "regular-profile-dev"))]
    {
        super::update::refresh(&app).await?;
        Ok(snapshot(&s)?.0)
    }
    #[cfg(not(all(windows, feature = "regular-profile-dev")))]
    {
        let _ = (app, s);
        Err("native.runtimeUnavailable".into())
    }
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
    runtime.observe_installation()?;
    Ok((runtime.status(), runtime.generation()))
}

struct Selection {
    version: String,
    capabilities: Vec<String>,
    generation: u64,
    brave_build: String,
    degraded: bool,
}

fn selection(s: &State<'_, Store>, id: &str, digest: &str, revision: u64) -> Res<Selection> {
    let guard = lock_regular_owner(s)?;
    let manager = guard.as_ref().map_err(|_| "native.selectionChanged")?;
    let mut runtime = s.regular.lock().map_err(|_| "native.recovery")?;
    runtime.observe_installation()?;
    runtime.preflight()?;
    manager
        .read_exact_tab_preview_with_options(id, digest, revision)
        .map_err(|_| "native.selectionChanged")?;
    let preview = manager
        .inspect_preview(id)
        .map_err(|_| "native.selectionChanged")?;
    let capabilities = preview.capabilities().to_vec();
    runtime.check_capabilities(&capabilities)?;
    let status = runtime.status();
    let degraded = status.group_border == Some(false)
        && capabilities
            .iter()
            .any(|capability| capability == "ui.tab-groups");
    Ok(Selection {
        version: preview.version().to_string(),
        capabilities,
        generation: runtime.generation(),
        brave_build: status.installed_build.ok_or("native.unsupportedBuild")?,
        degraded,
    })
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
        runtime.observe_installation()?;
        // A controller may have exited while the consent window was open.
        runtime.status();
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
fn consent(id: &str, sha256: &str, selection: &Selection) -> Prompt {
    Prompt {
        tone: Tone::Warning,
        title: if selection.degraded {
            "native.degradedConsentTitle"
        } else {
            "native.consentTitle"
        },
        body: "native.consentBody",
        confirm: "native.restartConfirm",
        facts: vec![
            Fact {
                label: "common.package",
                value: id.to_owned(),
            },
            Fact {
                label: "common.version",
                value: selection.version.clone(),
            },
            Fact {
                label: "prompt.sha256",
                value: sha256.to_owned(),
            },
            Fact {
                label: "native.installedBraveBuild",
                value: selection.brave_build.clone(),
            },
        ],
        tags: Some(Tags {
            label: "preview.capabilities",
            items: selection.capabilities.clone(),
        }),
    }
}

fn disable(id: &str, restart_allowed: bool) -> Prompt {
    Prompt {
        tone: Tone::Warning,
        title: if restart_allowed {
            "native.disableTitle"
        } else {
            "native.stopForStock"
        },
        body: if restart_allowed {
            "native.disableBody"
        } else {
            "native.stopForStockBody"
        },
        confirm: if restart_allowed {
            "native.restartConfirm"
        } else {
            "native.stopForStock"
        },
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
) -> Res<RegularStatus> {
    let check_app = app.clone();
    let (check_id, check_digest) = (id.clone(), sha256.clone());
    let selected = tauri::async_runtime::spawn_blocking(move || {
        selection(
            &check_app.state::<Store>(),
            &check_id,
            &check_digest,
            revision,
        )
    })
    .await
    .map_err(|_| "native.runtimeUnavailable")??;
    let approved = prompt::confirm(&app, &consent(&id, &sha256, &selected))
        .await
        .map_err(|_| "native.startFailed")?;
    if !approved {
        return Ok(snapshot(&s)?.0);
    }
    apply(
        app,
        selected.generation,
        Operation::Enable,
        Some(id.clone()),
        move |manager, runtime| {
            let preview = manager
                .read_exact_tab_preview_with_options(&id, &sha256, revision)
                .map_err(|_| "native.selectionChanged")?;
            runtime.start(
                Package {
                    id,
                    version: selected.version,
                },
                &sha256,
                &preview.bytes,
                &selected.capabilities,
                preview.max_stack_members,
            )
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
    let restart_allowed = status.compatibility == "compatible";
    let approved = prompt::confirm(&app, &disable(&id, restart_allowed))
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
            runtime.stop_and_restart(restart_allowed)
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

    const CAPABILITIES: [&str; 3] = ["ui.layout.tabs", "ui.layout.rows", "ui.tab-groups"];

    fn fixture(capabilities: Vec<String>, degraded: bool) -> Selection {
        Selection {
            version: "1.2.3".into(),
            capabilities,
            generation: 1,
            brave_build: "159.1.101.63".into(),
            degraded,
        }
    }

    #[test]
    fn consent_names_the_exact_package_digest_and_capabilities() {
        let caps: Vec<String> = CAPABILITIES
            .into_iter()
            .chain(["settings.local"])
            .map(str::to_owned)
            .collect();
        let prompt = consent("org.example.tabs", "ab12", &fixture(caps.clone(), false));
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
                ("native.installedBraveBuild", "159.1.101.63"),
            ]
        );
        assert_eq!(prompt.tags.unwrap().items, caps);
    }

    #[test]
    fn degraded_consent_preserves_the_full_warning_and_stock_stop_never_promises_restart() {
        let prompt = consent(
            "id",
            "00",
            &fixture(CAPABILITIES.map(str::to_owned).to_vec(), true),
        );
        assert_eq!(prompt.title, "native.degradedConsentTitle");
        assert_eq!(prompt.body, "native.consentBody");
        let prompt = disable("id", false);
        assert_eq!(prompt.title, "native.stopForStock");
        assert_eq!(prompt.confirm, "native.stopForStock");
        assert_eq!(prompt.body, "native.stopForStockBody");
    }

    #[test]
    fn regular_prompt_keys_are_in_every_catalog() {
        let caps = CAPABILITIES.map(str::to_owned).to_vec();
        for prompt in [
            consent("id", "00", &fixture(caps.clone(), false)),
            consent("id", "00", &fixture(caps, true)),
            disable("id", true),
            disable("id", false),
            recovery(),
        ] {
            prompt::assert_keys_in_catalogs(&prompt);
        }
    }
}
