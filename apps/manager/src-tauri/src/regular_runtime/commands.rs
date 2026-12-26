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
use super::{
    plan::{self, ApprovedSet, Member},
    Activation, Package, Progress, RegularRuntime, RegularStatus, Step,
};
use crate::{
    lock_regular_owner,
    prompt::{self, Fact, Prompt, Tags, Tone},
    Res, Store,
};
use bms_manager::PreviewManager;
use tauri::{
    ipc::{Channel, JavaScriptChannelId},
    Manager, State,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExpectedSession {
    id: Option<String>,
    generation: u64,
}

fn check_session(expected: Option<&ExpectedSession>, status: &RegularStatus) -> Res<()> {
    if expected.is_some_and(|s| s.id != status.id || s.generation != status.generation) {
        return Err("native.selectionChanged".into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn regular_status(app: tauri::AppHandle) -> Res<RegularStatus> {
    tauri::async_runtime::spawn_blocking(move || snapshot(&app.state::<Store>()))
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
        snapshot(&s)
    }
    #[cfg(not(all(windows, feature = "regular-profile-dev")))]
    {
        let _ = (app, s);
        Err(super::UNAVAILABLE.into())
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
        Err(super::UNAVAILABLE.into())
    }
}

fn snapshot(s: &State<'_, Store>) -> Res<RegularStatus> {
    let _owner = lock_regular_owner(s)?;
    let mut runtime = s.regular.lock().map_err(|_| "native.recovery")?;
    runtime.observe_installation()?;
    Ok(runtime.status())
}

#[tauri::command]
pub(crate) async fn plan_regular_previews(
    app: tauri::AppHandle,
    requested: Vec<Member>,
    revision: u64,
    expected: ExpectedSession,
) -> Res<plan::Review> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<Store>();
        let guard = lock_regular_owner(&store)?;
        let manager = guard.as_ref().map_err(|_| "native.selectionChanged")?;
        let mut runtime = store.regular.lock().map_err(|_| "native.recovery")?;
        runtime.observe_installation()?;
        let status = runtime.status();
        check_session(Some(&expected), &status)?;
        plan::review(manager, &requested, revision, &status)
    })
    .await
    .map_err(|_| "native.runtimeUnavailable")?
}

fn current_set(status: &RegularStatus) -> Option<String> {
    if status.members.is_empty() {
        status.id.clone()
    } else {
        Some(
            status
                .members
                .iter()
                .map(|member| member.id.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        )
    }
}

struct Selection {
    set: ApprovedSet,
    max_stack_members: u16,
    previous: Option<String>,
    version: String,
    capabilities: Vec<String>,
    generation: u64,
    brave_build: String,
    degraded: bool,
    /// Consent to restart Brave, or only to start it.
    restart: bool,
    mixed_scaling: bool,
}

/// The native layout only accepts windows at 100% scaling. Refuse to start
/// when no screen has it, and report whether only some screens do.
fn check_scaling(scales: &[f64]) -> Res<bool> {
    let supported = scales.iter().filter(|scale| **scale == 1.0).count();
    if supported == 0 && !scales.is_empty() {
        return Err("native.scalingUnsupported".into());
    }
    Ok(supported < scales.len())
}

fn screen_scales(app: &tauri::AppHandle) -> Vec<f64> {
    if !cfg!(windows) {
        return Vec::new();
    }
    // An unreadable screen list must not block a start that may work.
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(tauri::Monitor::scale_factor)
        .collect()
}

fn selection(
    s: &State<'_, Store>,
    id: &str,
    digest: &str,
    companions: Vec<Member>,
    revision: u64,
    expected: Option<&ExpectedSession>,
) -> Res<Selection> {
    let guard = lock_regular_owner(s)?;
    let manager = guard.as_ref().map_err(|_| "native.selectionChanged")?;
    let mut runtime = s.regular.lock().map_err(|_| "native.recovery")?;
    runtime.observe_installation()?;
    runtime.preflight()?;
    let layout = manager
        .read_exact_tab_preview_with_options(id, digest, revision)
        .map_err(|_| "native.selectionChanged")?;
    let preview = manager
        .inspect_preview(id)
        .map_err(|_| "native.selectionChanged")?;
    let mut capabilities = preview.capabilities().to_vec();
    let mut requested = companions;
    if requested.len() > 2 || (!requested.is_empty() && expected.is_none()) {
        return Err("native.selectionChanged".into());
    }
    requested.push(Member {
        id: id.into(),
        sha256: digest.into(),
    });
    let status = runtime.status();
    check_session(expected, &status)?;
    let set = plan::review(manager, &requested, revision, &status)?.approved(id)?;
    if set.theme.is_some() {
        capabilities.push("ui.theme".into());
    }
    runtime.check_capabilities(&capabilities)?;
    let degraded = status.group_border == Some(false)
        && capabilities
            .iter()
            .any(|capability| capability == "ui.tab-groups");
    Ok(Selection {
        previous: current_set(&status),
        set,
        max_stack_members: layout.max_stack_members,
        version: preview.version().to_string(),
        capabilities,
        generation: status.generation,
        brave_build: status.installed_build.ok_or("native.unsupportedBuild")?,
        degraded,
        restart: status.browser_running,
        mixed_scaling: false,
    })
}

// Bounded process waits happen away from the UI thread, holding writer
// ownership and revalidating the exact session generation after consent.
async fn apply(
    app: tauri::AppHandle,
    generation: u64,
    kind: Operation,
    package_id: Option<String>,
    on_progress: Option<Channel<Step>>,
    operation: impl FnOnce(&PreviewManager, &mut RegularRuntime, Progress<'_>) -> Res<()>
        + Send
        + 'static,
) -> Res<RegularStatus> {
    tauri::async_runtime::spawn_blocking(move || {
        // This path is entered only after consent. A closed UI channel
        // never interrupts a recovery or grants activation.
        let progress = |step| {
            if let Some(channel) = &on_progress {
                let _ = channel.send(step);
            }
        };
        progress(Step::Checking);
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
                operation(manager, runtime, &progress)
            })?;
        }
        #[cfg(not(all(windows, feature = "regular-profile-dev")))]
        {
            let _ = (kind, package_id);
            operation(manager, &mut runtime, &progress)?;
        }
        Ok(runtime.status())
    })
    .await
    .map_err(|_| "native.startFailed".to_string())?
}

/// Asks before applying the exact SDK package to the regular Brave profile.
fn consent(id: &str, sha256: &str, selection: &Selection) -> Prompt {
    let mut prompt = Prompt {
        tone: Tone::Warning,
        title: match (selection.restart, selection.degraded) {
            (true, true) => "native.degradedConsentTitle",
            (true, false) => "native.consentTitle",
            (false, true) => "native.degradedStartTitle",
            (false, false) => "native.startTitle",
        },
        body: if selection.restart {
            "native.consentBody"
        } else {
            "native.startBody"
        },
        confirm: if selection.restart {
            "native.restartConfirm"
        } else {
            "native.startConfirm"
        },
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
    };
    for member in selection.set.members.iter().skip(1) {
        prompt.facts.push(Fact {
            label: "common.package",
            value: member.id.clone(),
        });
        prompt.facts.push(Fact {
            label: "prompt.sha256",
            value: member.sha256.clone(),
        });
    }
    if let Some(previous) = selection
        .previous
        .as_ref()
        .filter(|previous| *previous != id)
    {
        prompt.facts.insert(
            0,
            Fact {
                label: "common.active",
                value: previous.clone(),
            },
        );
    }
    prompt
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
fn recovery(restart: bool) -> Prompt {
    let (title, body, confirm) = if restart {
        (
            "native.recoverTitle",
            "native.recoverBody",
            "native.recover",
        )
    } else {
        ("native.clearTitle", "native.clearBody", "native.clear")
    };
    Prompt {
        tone: Tone::Warning,
        title,
        body,
        confirm,
        facts: Vec::new(),
        tags: None,
    }
}

// Preserve the existing single-layout IPC shape for older clients.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub(crate) async fn enable_regular_preview(
    webview: tauri::Webview,
    id: String,
    sha256: String,
    revision: u64,
    expected: Option<ExpectedSession>,
    on_progress: Option<JavaScriptChannelId>,
    at_sign_in: Option<bool>,
    companions: Option<Vec<Member>>,
) -> Res<RegularStatus> {
    let app = webview.app_handle().clone();
    let on_progress = on_progress.map(|id| id.channel_on(webview));
    let at_sign_in = at_sign_in.unwrap_or(false);
    let check_app = app.clone();
    let (check_id, check_digest) = (id.clone(), sha256.clone());
    let mut selected = tauri::async_runtime::spawn_blocking(move || {
        if at_sign_in {
            crate::startup::claim(&check_app)?;
        }
        let mut selected = selection(
            &check_app.state::<Store>(),
            &check_id,
            &check_digest,
            companions.unwrap_or_default(),
            revision,
            expected.as_ref(),
        )?;
        selected.mixed_scaling = check_scaling(&screen_scales(&check_app))?;
        Ok::<_, String>(selected)
    })
    .await
    .map_err(|_| "native.runtimeUnavailable")??;
    selected.restart &= !at_sign_in;
    let approved = prompt::confirm(&app, &consent(&id, &sha256, &selected))
        .await
        .map_err(|_| "native.startFailed")?;
    if !approved {
        return snapshot(&app.state::<Store>()).map(RegularStatus::declined);
    }
    apply(
        app,
        selected.generation,
        Operation::Enable,
        Some(id.clone()),
        on_progress,
        move |manager, runtime, progress| {
            let preview = manager
                .read_exact_tab_preview_with_options(&id, &sha256, revision)
                .map_err(|_| "native.selectionChanged")?;
            let status = runtime.status();
            let set =
                plan::review(manager, &selected.set.members, revision, &status)?.approved(&id)?;
            if set != selected.set
                || status.generation != selected.generation
                || status.installed_build.as_ref() != Some(&selected.brave_build)
                || preview.max_stack_members != selected.max_stack_members
            {
                return Err("native.selectionChanged".into());
            }
            runtime.start(
                Activation {
                    generation: selected.generation,
                    package: Package {
                        id,
                        version: selected.version,
                    },
                    set,
                    preview,
                    required: selected.capabilities,
                    mixed_scaling: selected.mixed_scaling,
                },
                at_sign_in || !selected.restart,
                progress,
            )
        },
    )
    .await
}

#[tauri::command]
pub(crate) async fn disable_regular_preview(
    webview: tauri::Webview,
    s: State<'_, Store>,
    expected: Option<ExpectedSession>,
    on_progress: Option<JavaScriptChannelId>,
) -> Res<RegularStatus> {
    let app = webview.app_handle().clone();
    let on_progress = on_progress.map(|id| id.channel_on(webview));
    let status = snapshot(&s)?;
    check_session(expected.as_ref(), &status)?;
    let Some(id) = status.id.clone() else {
        return Ok(status);
    };
    let restart_allowed = status.compatibility == "compatible";
    let approved = prompt::confirm(
        &app,
        &disable(
            &current_set(&status).unwrap_or_else(|| id.clone()),
            restart_allowed,
        ),
    )
    .await
    .map_err(|_| "native.startFailed")?;
    if !approved {
        return snapshot(&s).map(RegularStatus::declined);
    }
    apply(
        app,
        status.generation,
        Operation::Disable,
        Some(id.clone()),
        on_progress,
        move |_, runtime, progress| {
            if runtime.status().id.as_deref() != Some(id.as_str()) {
                return Err("native.selectionChanged".into());
            }
            runtime.stop_and_restart(restart_allowed, progress)
        },
    )
    .await
}

#[tauri::command]
pub(crate) async fn recover_regular_preview(
    webview: tauri::Webview,
    s: State<'_, Store>,
    expected: Option<ExpectedSession>,
    on_progress: Option<JavaScriptChannelId>,
) -> Res<RegularStatus> {
    let app = webview.app_handle().clone();
    let on_progress = on_progress.map(|id| id.channel_on(webview));
    let status = snapshot(&s)?;
    check_session(expected.as_ref(), &status)?;
    if status.phase != "recovery" {
        return Ok(status);
    }
    let restart_allowed = status.recovery_restart;
    let approved = prompt::confirm(&app, &recovery(restart_allowed))
        .await
        .map_err(|_| "native.startFailed")?;
    if !approved {
        return snapshot(&s).map(RegularStatus::declined);
    }
    apply(
        app,
        status.generation,
        Operation::Recover,
        None,
        on_progress,
        move |_, runtime, progress| {
            if runtime.status().phase != "recovery" {
                return Err("native.selectionChanged".into());
            }
            runtime.recover_and_restart(restart_allowed, progress)
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPABILITIES: [&str; 3] = ["ui.layout.tabs", "ui.layout.rows", "ui.tab-groups"];

    fn fixture(capabilities: Vec<String>, degraded: bool) -> Selection {
        Selection {
            previous: None,
            set: ApprovedSet::default(),
            max_stack_members: 0,
            version: "1.2.3".into(),
            capabilities,
            generation: 1,
            brave_build: "159.1.101.63".into(),
            degraded,
            restart: true,
            mixed_scaling: false,
        }
    }

    #[test]
    fn only_screens_at_full_scale_can_show_the_mods() {
        assert_eq!(check_scaling(&[1.0]), Ok(false));
        assert_eq!(check_scaling(&[1.0, 1.0]), Ok(false));
        assert_eq!(check_scaling(&[1.5, 1.0]), Ok(true));
        assert_eq!(check_scaling(&[]), Ok(false));
        for scales in [&[1.25][..], &[1.5, 2.0]] {
            assert_eq!(
                check_scaling(scales),
                Err("native.scalingUnsupported".into())
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn declining_is_explicit_only_on_the_prompt_response() {
        let root = tempfile::tempdir().unwrap();
        let mut runtime = RegularRuntime::new(root.path().to_owned());
        let ordinary = runtime.status();
        let declined = ordinary.clone().declined();
        assert_eq!(serde_json::to_value(declined).unwrap()["cancelled"], true);
        assert!(serde_json::to_value(&ordinary)
            .unwrap()
            .get("cancelled")
            .is_none());
        assert_eq!(runtime.status(), ordinary);
    }

    #[cfg(windows)]
    #[test]
    fn queued_changes_require_the_same_identity_and_generation() {
        let root = tempfile::tempdir().unwrap();
        let mut status = RegularRuntime::new(root.path().to_owned()).status();
        status.generation = 5;
        status.id = Some("org.example.one".to_owned());
        let mut expected = ExpectedSession {
            id: status.id.clone(),
            generation: 5,
        };
        assert_eq!(check_session(Some(&expected), &status), Ok(()));
        expected.generation = 4;
        assert_eq!(
            check_session(Some(&expected), &status),
            Err("native.selectionChanged".into())
        );
        expected.generation = 5;
        expected.id = None;
        assert!(check_session(Some(&expected), &status).is_err());
        expected.id = Some("org.example.two".to_owned());
        assert!(check_session(Some(&expected), &status).is_err());
        assert_eq!(check_session(None, &status), Ok(()));
    }

    #[test]
    fn consent_binds_every_companion_digest() {
        let mut selected = fixture(vec!["ui.theme".into()], false);
        selected.set.members = ["layout", "surface", "accent"]
            .map(|id| Member {
                id: id.into(),
                sha256: format!("digest-{id}"),
            })
            .to_vec();
        let prompt = consent("layout", "digest-layout", &selected);
        for member in &selected.set.members {
            assert!(prompt
                .facts
                .iter()
                .any(|f| f.label == "common.package" && f.value == member.id));
            assert!(prompt
                .facts
                .iter()
                .any(|f| f.label == "prompt.sha256" && f.value == member.sha256));
        }
        prompt::assert_keys_in_catalogs(&prompt);
    }

    #[test]
    fn replacement_consent_identifies_both_packages() {
        let mut selection = fixture(Vec::new(), false);
        selection.previous = Some("org.example.one".into());
        let prompt = consent("org.example.two", "ab12", &selection);
        assert_eq!(prompt.facts[0].label, "common.active");
        assert_eq!(prompt.facts[0].value, "org.example.one");
        assert_eq!(prompt.facts[1].label, "common.package");
        assert_eq!(prompt.facts[1].value, "org.example.two");
        prompt::assert_keys_in_catalogs(&prompt);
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
    fn a_closed_brave_is_started_and_never_described_as_a_restart() {
        for degraded in [false, true] {
            let mut selected = fixture(Vec::new(), degraded);
            selected.restart = false;
            let prompt = consent("id", "00", &selected);
            assert_eq!(
                (prompt.body, prompt.confirm),
                ("native.startBody", "native.startConfirm")
            );
            assert_eq!(
                prompt.title,
                if degraded {
                    "native.degradedStartTitle"
                } else {
                    "native.startTitle"
                }
            );
            prompt::assert_keys_in_catalogs(&prompt);
        }
        assert_eq!(recovery(false).confirm, "native.clear");
        assert_eq!(recovery(true).confirm, "native.recover");
    }

    #[test]
    fn regular_prompt_keys_are_in_every_catalog() {
        let caps = CAPABILITIES.map(str::to_owned).to_vec();
        for prompt in [
            consent("id", "00", &fixture(caps.clone(), false)),
            consent("id", "00", &fixture(caps, true)),
            disable("id", true),
            disable("id", false),
            recovery(true),
            recovery(false),
        ] {
            prompt::assert_keys_in_catalogs(&prompt);
        }
    }
}
