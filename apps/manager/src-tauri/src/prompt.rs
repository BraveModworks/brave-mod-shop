//! Confirmations the manager asks before it changes local state.
//!
//! A prompt opens its own window over the manager, drawn in the app's design
//! instead of a system message box. Rust chooses every message key and value.
//! The prompt window may call only `prompt_ready` and `prompt_answer`
//! (capabilities/prompt.json); the manager webview can neither open a prompt
//! nor answer one, so a script in the main window can't approve a change for
//! the person.

use bms_manager::preferences::AppearancePreferences;
use serde::Serialize;
use std::{
    sync::{mpsc, Mutex},
    thread,
    time::Duration,
};
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Window, WindowEvent,
};

use crate::{with_prefs, Prefs, Res};

/// Each prompt window is labelled `prompt-<id>`; capabilities/prompt.json
/// grants `prompt-*` windows the two prompt commands and nothing else.
const PREFIX: &str = "prompt-";
pub(crate) const MAIN: &str = "main";
/// A prompt that hasn't drawn by then is closed and counts as cancelled, so a
/// broken page can't leave the manager disabled behind an invisible window.
const DRAW_LIMIT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Tone {
    Info,
    /// For changes that can affect the browser or are hard to undo. The prompt
    /// then starts on Cancel.
    Warning,
}

/// One labelled line, such as a package ID or digest, shown in monospace.
#[derive(Debug, Serialize)]
pub(crate) struct Fact {
    pub label: &'static str,
    pub value: String,
}

/// A labelled list of short tokens, such as requested capabilities.
#[derive(Debug, Serialize)]
pub(crate) struct Tags {
    pub label: &'static str,
    pub items: Vec<String>,
}

/// What to ask. `title`, `body`, `confirm` and the labels are keys from the
/// bundled locale catalogs (src/lib/locales), translated by the prompt window.
#[derive(Debug, Serialize)]
pub(crate) struct Prompt {
    pub tone: Tone,
    pub title: &'static str,
    pub body: &'static str,
    pub confirm: &'static str,
    pub facts: Vec<Fact>,
    pub tags: Option<Tags>,
}

impl Prompt {
    /// Upgrading a legacy preview store keeps its bundles and history.
    pub(crate) fn migrate_store() -> Self {
        Self {
            tone: Tone::Info,
            title: "prompt.migrateTitle",
            body: "prompt.migrateBody",
            confirm: "prompt.migrateConfirm",
            facts: Vec::new(),
            tags: None,
        }
    }

    /// Every catalog key the prompt window translates, Cancel included.
    #[cfg(test)]
    pub(crate) fn keys(&self) -> Vec<&'static str> {
        let mut keys = vec![self.title, self.body, self.confirm, "common.cancel"];
        keys.extend(self.facts.iter().map(|fact| fact.label));
        keys.extend(self.tags.iter().map(|tags| tags.label));
        keys
    }
}

/// Fails a test when a prompt uses a key missing from any locale catalog.
#[cfg(test)]
pub(crate) fn assert_keys_in_catalogs(prompt: &Prompt) {
    let catalogs = [
        include_str!("../../src/lib/locales/en-US.json"),
        include_str!("../../src/lib/locales/pt-PT.json"),
        include_str!("../../src/lib/locales/es.json"),
        include_str!("../../src/lib/locales/de.json"),
    ];
    for catalog in catalogs {
        let catalog: serde_json::Value = serde_json::from_str(catalog).unwrap();
        for key in prompt.keys() {
            assert!(catalog[key].is_string(), "missing {key}");
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    prompt: &'a Prompt,
    appearance: AppearancePreferences,
    /// Windows 11 rounds a restored window's corners; the dimmed backdrop follows them.
    rounded: bool,
    /// WebKitGTK draws nothing before a window is on screen, so on Linux the
    /// page can't wait for its first frame before it asks to be shown.
    draws_hidden: bool,
}

struct Pending {
    id: u64,
    answer: mpsc::Sender<bool>,
}

/// The prompt on screen, if any. Each prompt has its own id and window, so
/// only that window can answer it, and a late event from an earlier prompt
/// can't answer a newer one.
#[derive(Default)]
pub(crate) struct Prompts {
    pending: Mutex<Option<Pending>>,
    next: Mutex<u64>,
}

impl Prompts {
    fn begin(&self, answer: mpsc::Sender<bool>) -> Res<u64> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending.is_some() {
            return Err("Finish the open confirmation first.".into());
        }
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        *next += 1;
        *pending = Some(Pending { id: *next, answer });
        Ok(*next)
    }

    fn current(&self) -> Option<u64> {
        let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.as_ref().map(|p| p.id)
    }

    /// Answers prompt `id` if it is still the one on screen.
    fn finish(&self, id: u64, accepted: bool) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending.as_ref().is_some_and(|p| p.id == id) {
            if let Some(p) = pending.take() {
                let _ = p.answer.send(accepted);
            }
        }
    }
}

fn label(id: u64) -> String {
    format!("{PREFIX}{id}")
}

/// The prompt id in a prompt window's label.
fn id_from(label: &str) -> Option<u64> {
    label.strip_prefix(PREFIX)?.parse().ok()
}

/// Keeps the manager disabled while a prompt is open. The manager is enabled
/// again before the prompt closes, so Windows returns focus to it rather than
/// to another app.
struct Modal(WebviewWindow);

impl Modal {
    fn new(main: WebviewWindow) -> Self {
        let _ = main.set_enabled(false);
        Self(main)
    }
}

impl Drop for Modal {
    fn drop(&mut self) {
        let _ = self.0.set_enabled(true);
        let _ = self.0.set_focus();
    }
}

/// Shows `prompt` over the manager and waits for the person. Returns `true`
/// only for the confirm button; Cancel, Escape and closing the prompt return
/// `false`.
pub(crate) async fn confirm(app: &AppHandle, prompt: &Prompt) -> Res<bool> {
    let main = app
        .get_webview_window(MAIN)
        .ok_or("The manager window isn’t available.")?;
    // The question can come after the window was closed to the notification area.
    if !main.is_visible().unwrap_or(true) {
        crate::reveal(app);
    }
    let (answer, answered) = mpsc::channel();
    let id = app.state::<Prompts>().begin(answer)?;
    let window = match open(app, &main, prompt, id) {
        Ok(window) => window,
        Err(error) => {
            app.state::<Prompts>().finish(id, false);
            return Err(error);
        }
    };
    let modal = Modal::new(main);
    let accepted = tauri::async_runtime::spawn_blocking(move || answered.recv().unwrap_or(false))
        .await
        .unwrap_or(false);
    drop(modal);
    let _ = window.destroy();
    Ok(accepted)
}

fn appearance(app: &AppHandle) -> AppearancePreferences {
    with_prefs(&app.state::<Prefs>(), |store| {
        store.snapshot().map_err(|e| e.to_string())
    })
    .map(|snapshot| snapshot.preferences.appearance)
    .unwrap_or_default()
}

fn script(request: &Request<'_>) -> Res<String> {
    let json = serde_json::to_string(request).map_err(|e| e.to_string())?;
    Ok(format!("window.__BMW_PROMPT__ = {json};"))
}

fn open(app: &AppHandle, main: &WebviewWindow, prompt: &Prompt, id: u64) -> Res<WebviewWindow> {
    let script = script(&Request {
        prompt,
        appearance: appearance(app),
        rounded: cfg!(windows) && !main.is_maximized().unwrap_or(false),
        draws_hidden: cfg!(not(target_os = "linux")),
    })?;
    let window = WebviewWindowBuilder::new(app, label(id), WebviewUrl::App("index.html".into()))
        .title("BraveModworks")
        .parent(main)
        .map_err(|e| e.to_string())?
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .skip_taskbar(true)
        .visible(false)
        .initialization_script(&script)
        .build()
        .map_err(|e| e.to_string())?;
    #[cfg(windows)]
    disable_window_transitions(&window);
    cover(main.inner_position(), main.inner_size(), &window);
    let handle = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            handle.state::<Prompts>().finish(id, false);
        }
    });
    let watched = window.clone();
    thread::spawn(move || {
        thread::sleep(DRAW_LIMIT);
        if !watched.is_visible().unwrap_or(true) {
            let _ = watched.destroy();
        }
    });
    Ok(window)
}

/// Windows would otherwise animate the entire transparent window, including
/// the dim layer. Limit this preference to the prompt before its first show.
#[cfg(windows)]
fn disable_window_transitions(window: &WebviewWindow) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED,
    };

    if let Ok(hwnd) = window.hwnd() {
        let disabled = 1_i32;
        // SAFETY: the live prompt owns this HWND. DWM copies the BOOL during the call.
        // A compositor without this option can still show the confirmation.
        unsafe {
            DwmSetWindowAttribute(
                hwnd.0,
                DWMWA_TRANSITIONS_FORCEDISABLED as u32,
                std::ptr::from_ref(&disabled).cast(),
                std::mem::size_of_val(&disabled) as u32,
            );
        }
    }
}

/// Lays the prompt exactly over the manager's client area.
fn cover(
    position: tauri::Result<PhysicalPosition<i32>>,
    size: tauri::Result<PhysicalSize<u32>>,
    prompt: &WebviewWindow,
) {
    if let (Ok(position), Ok(size)) = (position, size) {
        let _ = prompt.set_position(position);
        let _ = prompt.set_size(size);
    }
}

#[cfg(windows)]
pub(crate) fn is_open(app: &AppHandle) -> bool {
    app.state::<Prompts>().current().is_some()
}

/// Keeps an open prompt over the manager when the manager moves or resizes.
pub(crate) fn follow(main: &Window) {
    if main.label() != MAIN {
        return;
    }
    let app = main.app_handle();
    let open = app.state::<Prompts>().current();
    if let Some(prompt) = open.and_then(|id| app.get_webview_window(&label(id))) {
        cover(main.inner_position(), main.inner_size(), &prompt);
    }
}

/// The id of the prompt on screen, when `window` is its window.
fn open_prompt(window: &Window, state: &Prompts) -> Res<u64> {
    id_from(window.label())
        .filter(|id| state.current() == Some(*id))
        .ok_or_else(|| "Only the open confirmation window can do that.".into())
}

/// The prompt has drawn its first frame: show it and give it focus.
#[tauri::command]
pub(crate) fn prompt_ready(window: Window, state: State<'_, Prompts>) -> Res<()> {
    open_prompt(&window, &state)?;
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())
}

/// Delivers the person's answer to the waiting command.
#[tauri::command]
pub(crate) fn prompt_answer(window: Window, state: State<'_, Prompts>, accepted: bool) -> Res<()> {
    let id = open_prompt(&window, &state)?;
    state.finish(id, accepted);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Prompt {
        Prompt {
            tone: Tone::Warning,
            title: "prompt.migrateTitle",
            body: "prompt.migrateBody",
            confirm: "prompt.migrateConfirm",
            facts: vec![Fact {
                label: "common.package",
                value: "\";alert(1)//\u{2028}</script>".into(),
            }],
            tags: Some(Tags {
                label: "prompt.capabilities",
                items: vec!["ui.layout.tabs".into()],
            }),
        }
    }

    #[test]
    fn script_assigns_one_json_literal_of_keys_values_and_appearance() {
        let prompt = sample();
        let script = script(&Request {
            prompt: &prompt,
            appearance: AppearancePreferences::default(),
            rounded: true,
            draws_hidden: true,
        })
        .unwrap();
        let json = script
            .strip_prefix("window.__BMW_PROMPT__ = ")
            .and_then(|rest| rest.strip_suffix(';'))
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(
            value["prompt"],
            json!({
                "tone": "warning",
                "title": "prompt.migrateTitle",
                "body": "prompt.migrateBody",
                "confirm": "prompt.migrateConfirm",
                "facts": [{ "label": "common.package", "value": "\";alert(1)//\u{2028}</script>" }],
                "tags": { "label": "prompt.capabilities", "items": ["ui.layout.tabs"] }
            })
        );
        assert_eq!(value["appearance"]["locale"], "en-US");
        assert_eq!(value["rounded"], true);
    }

    #[test]
    fn every_prompt_key_is_in_every_catalog() {
        assert_keys_in_catalogs(&Prompt::migrate_store());
    }

    #[test]
    fn only_one_prompt_waits_at_a_time() {
        let prompts = Prompts::default();
        let (answer, answered) = mpsc::channel();
        let id = prompts.begin(answer).unwrap();
        let (second, _) = mpsc::channel();
        assert!(prompts.begin(second).is_err());
        prompts.finish(id, true);
        assert!(answered.recv().unwrap());
        let (third, _) = mpsc::channel();
        assert!(prompts.begin(third).unwrap() > id);
    }

    #[test]
    fn a_late_close_from_an_earlier_prompt_does_not_answer_the_next() {
        let prompts = Prompts::default();
        let (first, _) = mpsc::channel();
        let earlier = prompts.begin(first).unwrap();
        prompts.finish(earlier, true);
        let (answer, answered) = mpsc::channel();
        let current = prompts.begin(answer).unwrap();
        prompts.finish(earlier, false);
        assert!(
            answered.try_recv().is_err(),
            "the earlier close must be ignored"
        );
        prompts.finish(current, true);
        assert!(answered.recv().unwrap());
    }

    #[test]
    fn only_prompt_window_labels_carry_an_id() {
        assert_eq!(id_from(&label(7)), Some(7));
        for other in [
            "main",
            "installer",
            "prompt",
            "prompt-",
            "prompt-x",
            "prompt-1-2",
        ] {
            assert_eq!(id_from(other), None, "{other}");
        }
    }

    #[test]
    fn closing_without_an_answer_cancels() {
        let prompts = Prompts::default();
        let (answer, answered) = mpsc::channel();
        let id = prompts.begin(answer).unwrap();
        prompts.finish(id, false);
        assert!(!answered.recv().unwrap());
    }
}
