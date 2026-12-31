//! Scoped IPC commands for the manager webview. Native dialogs choose bundles
//! for the synthetic SDK host. The marketplace command returns display-only
//! listings from the fixed HTTPS origin.

mod diagnostics;
mod font_inventory;
mod image_picker;
#[cfg(windows)]
mod installer;
#[cfg(target_os = "linux")]
mod linux;
mod manager_updates;
mod marketplace;
mod mod_list;
mod preview_settings;
mod projects;
mod prompt;
mod regular_runtime;
#[cfg(windows)]
mod signal;
#[cfg(feature = "signed-test-qualification")]
mod signed_qualification;
mod startup;
#[cfg(windows)]
mod tray;

use projects::Projects;

use bms_manager::{
    preferences::{PreferenceSnapshot, PreferenceStore, Preferences, ResetGroup},
    CleanupPlan, PreviewEntry, PreviewManager,
};
use bms_sdk::{form_settings, inspect_file, Setting, ValidatedMod};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};
use tauri::{Manager, State};
use tauri_plugin_dialog::DialogExt;

/// Same bound the manager applies; checked before reading so a huge file is never loaded.
const MAX_BUNDLE: u64 = 512 * 1024;

struct Store {
    manager: Mutex<Result<PreviewManager, StoreProblem>>,
    regular: Mutex<regular_runtime::RegularRuntime>,
    dir: PathBuf,
    /// The cleanup plan the user is reviewing; only this exact plan can be run.
    plan: Mutex<Option<CleanupPlan>>,
}

type Res<T> = Result<T, String>;

impl Store {
    fn unopened(data: Option<&Path>) -> Self {
        Self {
            manager: Mutex::new(Err(StoreProblem::unavailable(
                "The store is still opening.",
            ))),
            regular: Mutex::new(regular_runtime::RegularRuntime::unopened()),
            dir: data.map(|d| d.join("preview-store")).unwrap_or_default(),
            plan: Mutex::new(None),
        }
    }

    /// Verify and open everything while holding both locks. Call `locked` once
    /// they are held: from then on, a command waits for the opened stores.
    fn open(&self, data: Res<PathBuf>, locked: impl FnOnce()) {
        let mut manager = self.manager.lock().unwrap_or_else(|e| e.into_inner());
        let regular = self.regular.lock();
        locked();
        let Ok(mut regular) = regular else { return };
        *manager = data
            .as_ref()
            .map_err(StoreProblem::unavailable)
            .and_then(|_| open_store(&self.dir));
        *regular = regular_runtime::RegularRuntime::new(
            data.map(|d| d.join("regular-tab-runtime"))
                .unwrap_or_default(),
        );
        #[cfg(native_runtime)]
        if manager.is_ok() {
            regular.log_manager_start();
        }
    }
}

/// Opening the stores verifies every imported mod and the bundled runtime.
/// Doing that in `setup` kept the window blank until it was done.
fn open_in_background(app: tauri::AppHandle, data: Res<PathBuf>) -> std::io::Result<()> {
    let (send, locked) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("open-stores".into())
        .spawn(move || {
            app.state::<Store>().open(data, || {
                let _ = send.send(());
            });
            #[cfg(native_runtime)]
            {
                regular_runtime::update::start(&app);
                regular_runtime::prune_sessions(&app);
            }
        })?;
    // Returns as soon as the thread holds the locks, or has ended.
    let _ = locked.recv();
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreProblem {
    message: String,
    requires_migration: bool,
}

impl StoreProblem {
    fn unavailable(error: impl ToString) -> Self {
        Self {
            message: error.to_string(),
            requires_migration: false,
        }
    }
}

fn lock<'a>(s: &'a State<'_, Store>) -> MutexGuard<'a, Result<PreviewManager, StoreProblem>> {
    s.manager.lock().unwrap_or_else(|e| e.into_inner())
}

// Runtime polling and recovery can write durable state. Only the instance
// holding the preview store's writer lock may perform those operations.
fn lock_regular_owner<'a>(
    s: &'a State<'_, Store>,
) -> Res<MutexGuard<'a, Result<PreviewManager, StoreProblem>>> {
    let guard = lock(s);
    guard.as_ref().map_err(|_| "native.selectionChanged")?;
    Ok(guard)
}

fn with<T>(s: &State<'_, Store>, f: impl FnOnce(&mut PreviewManager) -> Res<T>) -> Res<T> {
    let mut guard = lock(s);
    with_open(&mut guard, |manager| {
        s.regular
            .lock()
            .map_err(|_| "native.recovery")?
            .allow_mutation()?;
        f(manager)
    })
}

fn with_open<T>(
    store: &mut Result<PreviewManager, StoreProblem>,
    f: impl FnOnce(&mut PreviewManager) -> Res<T>,
) -> Res<T> {
    match store {
        Ok(manager) => f(manager),
        Err(e) => Err(format!(
            "The preview store couldn’t be opened: {}",
            e.message
        )),
    }
}

/// Initialize only a missing or empty directory; anything else is opened and must be valid.
fn open_store(dir: &Path) -> Result<PreviewManager, StoreProblem> {
    fs::create_dir_all(dir).map_err(StoreProblem::unavailable)?;
    let empty = fs::read_dir(dir)
        .map_err(StoreProblem::unavailable)?
        .next()
        .is_none();
    let opened = if empty {
        PreviewManager::initialize(dir)
    } else {
        PreviewManager::open(dir)
    };
    opened.map_err(|error| StoreProblem {
        message: error.to_string(),
        requires_migration: error.requires_migration(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bundle {
    id: String,
    name: String,
    version: String,
    sha256: String,
    size: u64,
    capabilities: Vec<String>,
    settings: Vec<Setting>,
    grouped_setting_count: usize,
    native_tab_policy: bool,
    native_claim: Option<regular_runtime::plan::Claim>,
}

fn bundle(package: &ValidatedMod, sha256: String, size: u64) -> Bundle {
    Bundle {
        id: package.id().to_owned(),
        name: package.name().to_owned(),
        version: package.version().to_string(),
        sha256,
        size,
        capabilities: package.capabilities().to_vec(),
        settings: package.settings().cloned().collect(),
        grouped_setting_count: package
            .form_settings()
            .map_or(0, |schema| schema.field_count()),
        native_tab_policy: bms_manager::supports_native_tab_policy(package),
        native_claim: regular_runtime::plan::claim(package),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    previews: Vec<Bundle>,
    active: Option<String>,
    safe_mode: bool,
    revision: u64,
}

fn status(m: &PreviewManager) -> Res<Status> {
    let previews = m
        .entries()
        .iter()
        .map(|e| {
            m.inspect_preview(&e.id)
                .map(|p| bundle(&p, e.sha256.clone(), e.size))
        })
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    Ok(Status {
        previews,
        active: m.active_preview().map(str::to_owned),
        safe_mode: m.safe_mode(),
        revision: m.revision(),
    })
}

#[tauri::command]
async fn store_status(s: State<'_, Store>) -> Result<Status, StoreProblem> {
    let guard = lock(&s);
    let manager = guard.as_ref().map_err(Clone::clone)?;
    status(manager).map_err(StoreProblem::unavailable)
}

#[tauri::command]
async fn migrate_preview_store(app: tauri::AppHandle, s: State<'_, Store>) -> Res<Option<Status>> {
    let needs_migration = |open: &Result<PreviewManager, StoreProblem>| {
        open.as_ref().is_err_and(|error| error.requires_migration)
    };
    if !needs_migration(&lock(&s)) {
        return Err("The preview store does not need migration.".into());
    }
    let confirmed = prompt::confirm(&app, &prompt::Prompt::migrate_store()).await?;
    if !confirmed {
        return Ok(None);
    }
    let mut guard = lock(&s);
    if !needs_migration(&guard) {
        return Err("The preview store changed. Reload and try again.".into());
    }
    let manager = PreviewManager::migrate_legacy(&s.dir).map_err(|error| error.to_string())?;
    let updated = status(&manager);
    *guard = Ok(manager);
    updated.map(Some)
}

fn pick_bundle(app: &tauri::AppHandle) -> Res<Option<PathBuf>> {
    let Some(picked) = app
        .dialog()
        .file()
        .add_filter("Developer bundle", &["bmsdev"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_BUNDLE {
        return Err("Choose a developer bundle file of 512 KiB or less.".into());
    }
    Ok(Some(path))
}

/// Imports a disabled, untrusted preview candidate chosen in the native dialog.
#[tauri::command]
async fn import_preview(app: tauri::AppHandle, s: State<'_, Store>) -> Res<Option<Status>> {
    let Some(path) = pick_bundle(&app)? else {
        return Ok(None);
    };
    let bytes = fs::read(&path).map_err(|e| e.to_string())?;
    with(&s, |m| {
        m.import_preview(&bytes).map_err(|e| e.to_string())?;
        status(m).map(Some)
    })
}

/// Checks a bundle with the SDK without importing it (Developer Studio).
#[tauri::command]
async fn inspect_bundle(app: tauri::AppHandle) -> Res<Option<Bundle>> {
    let Some(path) = pick_bundle(&app)? else {
        return Ok(None);
    };
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    let (package, sha256) = inspect_file(&path).map_err(|e| e.to_string())?;
    Ok(Some(bundle(&package, sha256, size)))
}

#[tauri::command]
async fn remove_preview(s: State<'_, Store>, id: String) -> Res<Status> {
    with(&s, |m| {
        if m.active_preview() == Some(id.as_str()) {
            m.disable_preview();
        }
        m.remove_preview(&id).map_err(|e| e.to_string())?;
        status(m)
    })
}

/// The UI passes the digest it displayed, binding the request to those exact bytes.
#[tauri::command]
async fn enable_preview(s: State<'_, Store>, id: String, sha256: String) -> Res<Status> {
    with(&s, |m| {
        m.enable_preview(&id, &sha256).map_err(|e| e.to_string())?;
        status(m)
    })
}

#[tauri::command]
async fn disable_preview(s: State<'_, Store>) -> Res<Status> {
    let mut guard = lock_regular_owner(&s)?;
    s.regular.lock().map_err(|_| "native.recovery")?.stop();
    with_open(&mut guard, |m| {
        m.disable_preview();
        status(m)
    })
}

#[tauri::command]
async fn set_safe_mode(s: State<'_, Store>, on: bool) -> Res<Status> {
    let mut guard = lock_regular_owner(&s)?;
    let mut regular = s.regular.lock().map_err(|_| "native.recovery")?;
    if on {
        regular.stop();
    } else {
        regular.allow_mutation()?;
    }
    with_open(&mut guard, |m| {
        m.set_safe_mode(on).map_err(|e| e.to_string())?;
        status(m)
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    path: String,
    bytes: u64,
    files: u64,
}

/// Bytes and file count under `dir`, without following links or reparse points.
fn usage(dir: &Path) -> (u64, u64) {
    let mut total = (0, 0);
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.is_dir() {
            let (b, f) = usage(&entry.path());
            total = (total.0 + b, total.1 + f);
        } else if meta.is_file() {
            total = (total.0 + meta.len(), total.1 + 1);
        }
    }
    total
}

#[tauri::command]
async fn storage_usage(s: State<'_, Store>) -> Res<Usage> {
    let (bytes, files) = usage(&s.dir);
    Ok(Usage {
        path: s.dir.display().to_string(),
        bytes,
        files,
    })
}

/// Opens the preview store in the system file manager. The path is the app's own, never one from the webview.
#[tauri::command]
async fn open_store_folder(s: State<'_, Store>) -> Res<()> {
    #[cfg(any(windows, target_os = "linux"))]
    if s.dir.as_os_str().is_empty() || !s.dir.is_dir() {
        return Err("The preview store folder is not available yet.".into());
    }
    #[cfg(target_os = "linux")]
    return linux::open(s.dir.as_os_str());
    #[cfg(windows)]
    {
        std::process::Command::new(installer::win::system_exe("explorer.exe"))
            .arg(&s.dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = s;
        Err("Opening the folder isn’t available on this system.".into())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    objects: Vec<PreviewEntry>,
    unused_images: usize,
    candidate_bytes: u64,
    retained_pending: usize,
}

/// Read-only plan of orphan bundles that cleanup would delete. The user reviews it first.
#[tauri::command]
async fn plan_cleanup(s: State<'_, Store>) -> Res<Plan> {
    let plan = with(&s, |m| m.plan_cleanup().map_err(|e| e.to_string()))?;
    let summary = Plan {
        objects: plan.objects().to_vec(),
        unused_images: plan.unused_image_count(),
        candidate_bytes: plan.candidate_bytes(),
        retained_pending: plan.retained_pending_files(),
    };
    *s.plan.lock().unwrap_or_else(|e| e.into_inner()) = Some(plan);
    Ok(summary)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Cleaned {
    removed_objects: usize,
    removed_images: usize,
    removed_bytes: u64,
    complete: bool,
}

/// Runs only the plan the user reviewed; the manager refuses it if the store changed since.
#[tauri::command]
async fn run_cleanup(s: State<'_, Store>) -> Res<Cleaned> {
    let plan = s
        .plan
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .ok_or("Review the cleanup plan first.")?;
    with(&s, |m| {
        let r = m.cleanup(&plan).map_err(|e| e.to_string())?;
        Ok(Cleaned {
            removed_objects: r.removed_objects,
            removed_images: r.removed_images,
            removed_bytes: r.removed_bytes,
            complete: r.complete,
        })
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BraveInstall {
    channel: &'static str,
    path: Option<String>,
    /// Full build, e.g. 158.1.100.59; None when it isn't installed or can't be read.
    build: Option<String>,
}

/// Newest `a.b.c.d` version directory inside a Brave `Application` folder.
#[cfg(any(not(target_os = "linux"), test))]
fn latest_build(app_dir: &Path) -> Option<String> {
    let parse = |s: &str| -> Option<Vec<u32>> {
        let parts: Vec<u32> = s
            .split('.')
            .map(|p| p.parse().ok())
            .collect::<Option<_>>()?;
        (parts.len() == 4).then_some(parts)
    };
    fs::read_dir(app_dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| parse(&n).map(|v| (v, n)))
        .max()
        .map(|(_, n)| n)
}

#[cfg(not(target_os = "linux"))]
fn brave_search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for var in [
        "ProgramW6432",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "LOCALAPPDATA",
    ] {
        let Some(raw) = std::env::var_os(var) else {
            continue;
        };
        let path = PathBuf::from(raw);
        if path.as_os_str().is_empty() {
            continue;
        }
        let seen = roots.iter().any(|existing: &PathBuf| {
            #[cfg(windows)]
            {
                existing
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&path.to_string_lossy())
            }
            #[cfg(not(windows))]
            {
                existing == &path
            }
        });
        if !seen {
            roots.push(path);
        }
    }
    roots
}

#[cfg(any(not(target_os = "linux"), test))]
fn detect_brave_in(roots: &[PathBuf]) -> Vec<BraveInstall> {
    [
        ("Release", "Brave-Browser"),
        ("Beta", "Brave-Browser-Beta"),
        ("Nightly", "Brave-Browser-Nightly"),
    ]
    .into_iter()
    .map(|(channel, folder)| {
        let found = roots.iter().find_map(|r| {
            let dir = r.join("BraveSoftware").join(folder).join("Application");
            if !dir.join("brave.exe").is_file() {
                return None;
            }
            latest_build(&dir).map(|b| (dir, b))
        });
        BraveInstall {
            channel,
            path: found.as_ref().map(|(d, _)| d.display().to_string()),
            build: found.map(|(_, b)| b),
        }
    })
    .collect()
}

/// Read-only detection from standard install folders. Never launches Brave or opens a profile.
#[tauri::command]
async fn detect_brave(#[allow(unused_variables)] app: tauri::AppHandle) -> Vec<BraveInstall> {
    #[cfg(target_os = "linux")]
    return linux::brave::detect(app.path().data_dir().ok().as_deref());
    #[cfg(not(target_os = "linux"))]
    detect_brave_in(&brave_search_roots())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FormCheck {
    ok: bool,
    field_count: usize,
    error: Option<String>,
}

/// Checks a grouped settings schema (SDK form settings) typed in Developer Studio.
#[tauri::command]
async fn form_schema_check(text: String) -> FormCheck {
    match form_settings::validate_form_schema(text.as_bytes()) {
        Ok(s) => FormCheck {
            ok: true,
            field_count: s.field_count(),
            error: None,
        },
        Err(e) => FormCheck {
            ok: false,
            field_count: 0,
            error: Some(e.to_string()),
        },
    }
}

/// Validates the schema, then normalizes one preview value against it. Stateless:
/// the SDK decides every value; nothing is stored or applied to Brave.
#[tauri::command]
async fn form_normalize(schema: String, key: String, value: Value) -> Res<Value> {
    form_settings::validate_form_schema(schema.as_bytes())
        .and_then(|s| s.normalize_preview_value(&key, &value))
        .map_err(|e| e.to_string())
}

// ---- Preferences (bms_manager::preferences) -------------------------------------

/// Opened on first use, which is the webview asking for its appearance.
struct Prefs {
    data: Res<PathBuf>,
    store: Mutex<Option<Res<PreferenceStore>>>,
}

impl Prefs {
    fn new(data: Res<PathBuf>) -> Self {
        Self {
            data,
            store: Mutex::new(None),
        }
    }
}

fn open_prefs(dir: &Path) -> Res<PreferenceStore> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let empty = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .next()
        .is_none();
    let opened = if empty {
        PreferenceStore::initialize(dir)
    } else {
        PreferenceStore::open(dir)
    };
    opened.map_err(|e| e.to_string())
}

fn with_prefs<T>(p: &State<'_, Prefs>, f: impl FnOnce(&mut PreferenceStore) -> Res<T>) -> Res<T> {
    let open = || open_prefs(&p.data.clone()?.join("preferences"));
    match p
        .store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(open)
    {
        Ok(store) => f(store),
        Err(e) => Err(format!("Preferences couldn’t be opened: {e}")),
    }
}

#[tauri::command]
async fn get_preferences(p: State<'_, Prefs>) -> Res<PreferenceSnapshot> {
    with_prefs(&p, |s| s.snapshot().map_err(|e| e.to_string()))
}

/// `--bg` of the light theme in tokens.css.
const LIGHT_BACKGROUND: tauri::window::Color = tauri::window::Color(247, 248, 250, 255);

fn opens_light(prefs: &State<'_, Prefs>, system: Option<tauri::Theme>) -> bool {
    use bms_manager::preferences::Theme;
    with_prefs(prefs, |s| s.snapshot().map_err(|e| e.to_string())).is_ok_and(|saved| {
        match saved.preferences.appearance.theme {
            Theme::Light => true,
            Theme::System => system == Some(tauri::Theme::Light),
            Theme::Dark => false,
        }
    })
}

/// Revision-bound: a stale webview write is refused instead of overwriting a newer edit.
#[tauri::command]
async fn set_preferences(
    p: State<'_, Prefs>,
    expected_revision: u64,
    preferences: Preferences,
) -> Res<PreferenceSnapshot> {
    with_prefs(&p, |s| {
        s.replace(expected_revision, preferences)
            .map_err(|e| e.to_string())
    })
}

#[tauri::command]
async fn reset_preferences(
    p: State<'_, Prefs>,
    expected_revision: u64,
    group: ResetGroup,
    confirmation: Option<String>,
) -> Res<PreferenceSnapshot> {
    with_prefs(&p, |s| {
        reset_preference_group(s, expected_revision, group, confirmation.as_deref())
    })
}

fn reset_preference_group(
    store: &mut PreferenceStore,
    expected_revision: u64,
    group: ResetGroup,
    confirmation: Option<&str>,
) -> Res<PreferenceSnapshot> {
    if group == ResetGroup::All && confirmation != Some("RESET") {
        return Err("Type RESET to restore all preferences.".into());
    }
    store
        .reset(expected_revision, group)
        .map_err(|e| e.to_string())
}

/// Brings the manager's window back from the notification area or taskbar.
pub(crate) fn reveal(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window(prompt::MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The notification-area menu in the manager's language. Only Windows has one.
#[tauri::command]
async fn set_tray_labels(app: tauri::AppHandle, open: String, quit: String) -> Res<()> {
    #[cfg(windows)]
    return tray::set_labels(&app, &open, &quit);
    #[cfg(not(windows))]
    {
        let _ = (app, open, quit);
        Ok(())
    }
}

// ---- Author projects (bms_sdk::project) -----------------------------------------

pub fn run() {
    let context = tauri::generate_context!();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args
        .first()
        .is_some_and(|arg| arg == "--signed-test-qualification")
    {
        #[cfg(feature = "signed-test-qualification")]
        {
            if let Err(error) = signed_qualification::run(&args[1..], context) {
                eprintln!("Signed test qualification refused: {error}");
                std::process::exit(1);
            }
            return;
        }
        #[cfg(not(feature = "signed-test-qualification"))]
        {
            eprintln!("Signed test qualification is not enabled in this build.");
            std::process::exit(1);
        }
    }
    // The same signed binary is the Windows installer when saved as a "-setup" EXE.
    #[cfg(windows)]
    if let Some(mode) = installer::mode() {
        return installer::run(mode, context);
    }
    #[cfg(windows)]
    let _instance = {
        let title = context
            .config()
            .app
            .windows
            .first()
            .map(|w| w.title.as_str())
            .unwrap_or("BraveModworks");
        let mutex_name = format!("Local\\{}.manager", context.config().identifier);
        match installer::win::SingleInstance::acquire_named(&mutex_name) {
            Some(guard) => guard,
            None => {
                if !signal::show_running(&context.config().identifier)
                    && !installer::win::focus_existing_window(title)
                {
                    installer::win::message(title, "BraveModworks Manager is already running.");
                }
                return;
            }
        }
    };
    #[cfg(target_os = "linux")]
    let listener = match linux::instance::claim(&context.config().identifier) {
        linux::instance::Claim::First(listener) => listener,
        linux::instance::Claim::Running => return,
    };
    #[cfg(windows)]
    if tauri::webview_version().is_err() {
        installer::win::message(
            "BraveModworks",
            "BraveModworks Manager needs the Microsoft Edge WebView2 Runtime, which Windows 11 includes.\n\n\
             Install it from https://developer.microsoft.com/microsoft-edge/webview2/ and open the manager again.",
        );
        return;
    }
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(startup::SignIn::new(&args))
        .setup(move |app| {
            #[cfg(target_os = "linux")]
            if let Some(listener) = listener {
                linux::instance::listen(app.handle().clone(), listener);
            }
            if let Some(window) = app.get_webview_window("main") {
                if let Ok(Some(monitor)) = window.current_monitor() {
                    let scale = monitor.scale_factor();
                    let work = monitor.work_area().size;
                    let max_w = ((work.width as f64 / scale) - 24.0).max(800.0);
                    let max_h = ((work.height as f64 / scale) - 24.0).max(480.0);
                    if max_w < 1280.0 || max_h < 820.0 {
                        let _ = window.set_size(tauri::LogicalSize::new(
                            1280.0_f64.min(max_w),
                            820.0_f64.min(max_h),
                        ));
                        let _ = window.center();
                    }
                }
            }
            #[cfg(target_os = "linux")]
            let data = linux::data_dir(app.handle());
            #[cfg(not(target_os = "linux"))]
            let data = app.path().app_data_dir().map_err(|e| e.to_string());
            app.manage(Prefs::new(data.clone()));
            app.manage(Projects::new(data.clone()));
            app.manage(prompt::Prompts::default());
            app.manage(Store::unopened(data.as_deref().ok()));
            open_in_background(app.handle().clone(), data)?;
            // Without an icon to bring the window back, closing it still quits.
            #[cfg(windows)]
            let _ = tray::create(app.handle());
            if let Some(window) = app.get_webview_window("main") {
                // The configured color is the dark one. Match a light theme before
                // the page draws, so the window opens without a flash.
                if opens_light(&app.state::<Prefs>(), window.theme().ok()) {
                    let _ = window.set_background_color(Some(LIGHT_BACKGROUND));
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::Moved(_)
            | tauri::WindowEvent::Resized(_)
            | tauri::WindowEvent::ScaleFactorChanged { .. } => prompt::follow(window),
            #[cfg(windows)]
            tauri::WindowEvent::CloseRequested { api, .. } => tray::close(window, api),
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            marketplace::marketplace_page,
            marketplace::marketplace_listing,
            marketplace::marketplace_status,
            marketplace::marketplace_icon,
            marketplace::marketplace_install,
            store_status,
            migrate_preview_store,
            diagnostics::export_diagnostics,
            import_preview,
            inspect_bundle,
            remove_preview,
            enable_preview,
            disable_preview,
            set_safe_mode,
            manager_updates::check_manager_update,
            manager_updates::install_manager_update,
            startup::get_startup,
            startup::set_startup,
            startup::launch_startup_brave,
            set_tray_labels,
            regular_runtime::commands::regular_status,
            regular_runtime::commands::check_runtime_update,
            regular_runtime::commands::set_crash_logging,
            regular_runtime::commands::plan_regular_previews,
            regular_runtime::commands::enable_regular_preview,
            regular_runtime::commands::disable_regular_preview,
            regular_runtime::commands::recover_regular_preview,
            preview_settings::preview_settings,
            preview_settings::set_preview_setting,
            image_picker::select_preview_image,
            storage_usage,
            open_store_folder,
            plan_cleanup,
            run_cleanup,
            mod_list::export_mod_list,
            mod_list::read_mod_list,
            detect_brave,
            form_schema_check,
            form_normalize,
            get_preferences,
            set_preferences,
            reset_preferences,
            projects::list_projects,
            projects::create_project,
            projects::import_project,
            projects::preview_project,
            projects::project_document,
            projects::save_project_document,
            projects::export_project,
            prompt::prompt_ready,
            prompt::prompt_answer,
        ])
        .build(context)
        .map(|app| {
            app.run(|_app, _event| {
                // Leave a normal Brave behind, not one waiting for a manager.
                #[cfg(all(native_runtime, target_os = "linux"))]
                if matches!(_event, tauri::RunEvent::Exit) {
                    if let Ok(mut runtime) = _app.state::<Store>().regular.lock() {
                        runtime.leave();
                    }
                }
            })
        });
    if let Err(error) = result {
        #[cfg(windows)]
        installer::win::message(
            "BraveModworks",
            &format!("BraveModworks Manager couldn't start.\n\n{error}"),
        );
        #[cfg(not(windows))]
        eprintln!("error while running the BraveModworks manager: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bms_sdk::{
        pack_directory,
        project::{create_project as sdk_create_project, ProjectKind, ProjectSpec},
    };

    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bms-app-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn commands_wait_for_stores_that_open_in_the_background() {
        let data = scratch("background-open");
        let store = std::sync::Arc::new(Store::unopened(Some(&data)));
        assert!(store.manager.lock().unwrap().is_err());
        let (send, locked) = std::sync::mpsc::channel();
        let opening = store.clone();
        let root = data.clone();
        let thread = std::thread::spawn(move || {
            opening.open(Ok(root), || {
                send.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(30));
            });
        });
        locked.recv().unwrap();
        // The lock is held already, so this sees the opened store only.
        assert_eq!(
            store.manager.lock().unwrap().as_ref().unwrap().revision(),
            1
        );
        assert!(store.regular.lock().is_ok());
        assert!(store.dir.join("state.json").is_file());
        thread.join().unwrap();

        let missing = Store::unopened(None);
        missing.open(Err("No data folder".into()), || {});
        let problem = missing.manager.lock().unwrap();
        assert_eq!(problem.as_ref().err().unwrap().message, "No data folder");
        drop(store);
        fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn preferences_initialize_once_then_reopen_with_saved_values() {
        let dir = scratch("prefs").join("preferences");
        let mut store = open_prefs(&dir).unwrap();
        let snap = store.snapshot().unwrap();
        let mut p = snap.preferences.clone();
        p.appearance.collapse_narrow_sidebar = false;
        let saved = store.replace(snap.revision, p.clone()).unwrap();
        assert!(
            store.replace(snap.revision, p.clone()).is_err(),
            "stale revision must be refused"
        );
        drop(store);
        let reopened = open_prefs(&dir).unwrap().snapshot().unwrap();
        assert_eq!(reopened.revision, saved.revision);
        assert!(!reopened.preferences.appearance.collapse_narrow_sidebar);
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn full_preference_reset_requires_confirmation_and_current_revision() {
        let root = scratch("reset-preferences");
        let mut store = open_prefs(&root.join("preferences")).unwrap();
        let snapshot = store.snapshot().unwrap();
        let mut updated = snapshot.preferences;
        updated.appearance.theme = bms_manager::preferences::Theme::Light;
        let saved = store.replace(snapshot.revision, updated).unwrap();
        for wrong in [None, Some("reset"), Some("RESET ")] {
            assert!(
                reset_preference_group(&mut store, saved.revision, ResetGroup::All, wrong).is_err()
            );
        }
        assert!(reset_preference_group(
            &mut store,
            snapshot.revision,
            ResetGroup::All,
            Some("RESET")
        )
        .is_err());
        assert_eq!(store.snapshot().unwrap(), saved);

        let reset =
            reset_preference_group(&mut store, saved.revision, ResetGroup::All, Some("RESET"))
                .unwrap();
        assert_eq!(reset.preferences, Preferences::default());
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_template_creates_a_project_that_imports_as_a_preview() {
        let root = scratch("projects");
        let mut manager = open_store(&root.join("store")).unwrap();
        for (index, kind) in ProjectKind::ALL.into_iter().enumerate() {
            let id = format!("github.repository.r{}", index + 1);
            let spec = ProjectSpec {
                kind,
                id: id.clone(),
                name: "Test Mod".into(),
                version: "0.1.0".into(),
                license: "MIT".into(),
            };
            let dir = root.join(kind.as_str());
            sdk_create_project(&dir, &spec).unwrap();
            assert!(bms_sdk::project_document::inspect_project(&dir).is_ok());
            manager
                .import_preview(&pack_directory(&dir).unwrap())
                .unwrap();
            assert!(sdk_create_project(&dir, &spec).is_err(), "never overwrites");
        }
        assert_eq!(manager.entries().len(), ProjectKind::ALL.len());
        drop(manager);
        fs::remove_dir_all(&root).unwrap();
    }

    /// The UI's placeholder mod schemas must be valid SDK grouped schemas.
    #[test]
    fn sample_settings_schemas_pass_the_sdk() {
        let all: serde_json::Map<String, Value> =
            serde_json::from_str(include_str!("../../src/lib/sample-settings.json")).unwrap();
        assert_eq!(all.len(), 8);
        for (id, schema) in &all {
            let bytes = serde_json::to_vec(schema).unwrap();
            form_settings::validate_form_schema(&bytes).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
        let qnt = serde_json::to_string(&all["org.example.quiet-new-tab"]).unwrap();
        let check = |key: &str, v: Value| {
            form_settings::validate_form_schema(qnt.as_bytes())
                .and_then(|s| s.normalize_preview_value(key, &v))
        };
        assert!(check("perRow", Value::from(9)).is_err());
        assert!(check("perRow", Value::from(6)).is_ok());
        assert!(check("links", serde_json::json!(["not a site"])).is_err());
        assert!(check("font", Value::from("Georgia")).is_err());
    }

    #[test]
    fn latest_build_picks_the_newest_four_part_version_directory() {
        let dir = std::env::temp_dir().join(format!("bms-brave-{}", std::process::id()));
        for d in [
            "158.1.100.59",
            "158.1.100.9",
            "157.1.99.80",
            "SetupMetrics",
            "1.2.3",
        ] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        fs::write(dir.join("159.1.0.0"), b"a file, not a version folder").unwrap();
        assert_eq!(latest_build(&dir).as_deref(), Some("158.1.100.59"));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(latest_build(&dir), None);
    }

    #[test]
    fn detect_brave_requires_brave_exe_and_falls_back_to_next_root() {
        let root = scratch("detect-brave");
        let ghost = root.join("program-files");
        let ghost_app = ghost
            .join("BraveSoftware")
            .join("Brave-Browser")
            .join("Application");
        fs::create_dir_all(ghost_app.join("159.1.101.0")).unwrap();
        // Leftover folder with no brave.exe must not shadow the real per-user install.
        let local = root.join("local-app-data");
        let real_app = local
            .join("BraveSoftware")
            .join("Brave-Browser")
            .join("Application");
        fs::create_dir_all(real_app.join("158.1.100.59")).unwrap();
        fs::write(real_app.join("brave.exe"), b"MZ").unwrap();

        let found = detect_brave_in(&[ghost, local]);
        let release = found.iter().find(|i| i.channel == "Release").unwrap();
        assert_eq!(release.build.as_deref(), Some("158.1.100.59"));
        assert_eq!(
            release.path.as_deref(),
            Some(real_app.display().to_string().as_str())
        );
        let beta = found.iter().find(|i| i.channel == "Beta").unwrap();
        assert!(beta.build.is_none() && beta.path.is_none());
        fs::remove_dir_all(&root).unwrap();
    }
}
