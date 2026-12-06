//! IPC exposes only a revision-bound SDK selection and a stop request.
//! Consent prompts, native runtime assets and paths are owned by Rust.
use super::RegularStatus;
use crate::{
    lock_regular_owner,
    prompt::{self, Fact, Prompt, Tags, Tone},
    Res, Store,
};
use tauri::State;

/// The capabilities the regular-profile runtime applies.
const CAPABILITIES: [&str; 3] = ["ui.layout.tabs", "ui.layout.rows", "ui.tab-groups"];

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

/// Asks before applying the exact SDK package to the regular Brave profile.
fn consent(id: &str, version: &str, sha256: &str) -> Prompt {
    Prompt {
        tone: Tone::Warning,
        title: "native.consentTitle",
        body: "native.consentBody",
        confirm: "native.action",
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
    let version = selection(&s, &id, &sha256, revision)?;
    let approved = prompt::confirm(&app, &consent(&id, &version, &sha256))
        .await
        .map_err(|_| "native.startFailed")?;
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
) -> Res<RegularStatus> {
    // Do not display a recovery prompt in a manager without writer ownership.
    drop(lock_regular_owner(&s)?);
    let approved = prompt::confirm(&app, &recovery())
        .await
        .map_err(|_| "native.startFailed")?;
    let _owner = lock_regular_owner(&s)?;
    let mut runtime = s.regular.lock().map_err(|_| "native.recovery")?;
    if approved {
        runtime.recover()?;
    }
    Ok(runtime.status())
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
        for prompt in [consent("id", "1.0.0", "00"), recovery()] {
            prompt::assert_keys_in_catalogs(&prompt);
        }
    }
}
