//! Windows setup and uninstall, built into the manager itself.
//!
//! The setup EXE is this same binary saved under a `-setup` file name, so the
//! installed manager is byte for byte the setup file.
//! Setup copies itself into a per-user folder, adds Start menu and desktop
//! shortcuts and a Settings › Apps entry, and rolls everything back if a step
//! fails. The Apps entry runs the installed manager with `--uninstall`.

mod ops;
pub(crate) mod running;
pub(crate) mod startup;
pub(crate) mod win;

use ops::{Entry, Failure, Product, System};
use serde::Serialize;
use std::{
    ffi::OsString,
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};
use tauri::{
    ipc::Channel, AppHandle, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};
use tauri_plugin_dialog::DialogExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Install,
    Uninstall,
}

const WINDOW: &str = "installer";
/// Keeps each step on screen long enough to read; the work itself is fast.
const PACE: Duration = Duration::from_millis(450);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const UNINSTALL_COPY: &str = "BraveModworks-uninstall-";

fn mode_for(args: &[OsString], exe: &Path) -> Option<Mode> {
    if args.iter().any(|a| a == "--uninstall") {
        return Some(Mode::Uninstall);
    }
    if args.iter().any(|a| a == "--install") {
        return Some(Mode::Install);
    }
    // The name must end in "-setup". Browsers save repeat downloads as "...-setup (1).exe".
    let name = exe.file_stem()?.to_string_lossy().to_lowercase();
    let name = match name.rsplit_once(" (") {
        Some((stem, n))
            if n.strip_suffix(')')
                .is_some_and(|n| n.parse::<u32>().is_ok()) =>
        {
            stem
        }
        _ => name.as_str(),
    };
    name.ends_with("-setup").then_some(Mode::Install)
}

/// The installer mode for this launch, or `None` to start the manager.
pub fn mode() -> Option<Mode> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    mode_for(&args, &std::env::current_exe().ok()?)
}

fn arg_after(flag: &str) -> Option<PathBuf> {
    let mut args = std::env::args_os().skip_while(|a| a != flag);
    args.next()?;
    args.next().map(PathBuf::from)
}

struct Session {
    mode: Mode,
    product: Product,
    source: PathBuf,
    /// For uninstall, the folder being removed.
    target: PathBuf,
    default_dir: PathBuf,
    data: Vec<PathBuf>,
    busy: AtomicBool,
    installed: Mutex<Option<PathBuf>>,
}

fn product(config: &tauri::Config) -> Product {
    let product = Product {
        name: config
            .product_name
            .clone()
            .unwrap_or_else(|| "BraveModworks Manager".into()),
        version: config.version.clone().unwrap_or_else(|| "0.0.0".into()),
        publisher: config
            .bundle
            .publisher
            .clone()
            .unwrap_or_else(|| "BraveModworks".into()),
        exe: String::new(),
    };
    let exe_stem = config
        .main_binary_name
        .clone()
        .unwrap_or_else(|| product.name.clone());
    Product {
        exe: format!("{exe_stem}.exe"),
        ..product
    }
}

pub fn run(mode: Mode, mut context: tauri::Context) {
    let config = context.config();
    let product = product(config);
    let title = match mode {
        Mode::Install => format!("{} Setup", product.name),
        Mode::Uninstall => format!("Uninstall {}", product.name),
    };
    let Ok(source) = std::env::current_exe() else {
        return;
    };

    let target = if mode == Mode::Uninstall {
        match arg_after("--target") {
            Some(target) => target,
            None => {
                // Windows can't delete a running EXE, so uninstall runs from a temporary copy.
                if let Err(e) = relaunch_from_temp(&source) {
                    win::message(&title, &format!("Uninstall couldn't start.\n\n{e}"));
                }
                return;
            }
        }
    } else {
        PathBuf::new()
    };

    let Some(_instance) = win::SingleInstance::acquire(&config.identifier) else {
        if !win::focus_existing_window(&title) {
            win::message(&title, "Setup is already running.");
        }
        return;
    };
    if tauri::webview_version().is_err() {
        win::message(
            &title,
            "Setup needs the Microsoft Edge WebView2 Runtime, which Windows 11 includes.\n\n\
             Install it from https://developer.microsoft.com/microsoft-edge/webview2/ and run setup again.",
        );
        return;
    }

    // Setup opens its own window, not the manager's.
    context.config_mut().app.windows.clear();
    let temp = std::env::temp_dir().join(format!("BraveModworks-setup-{}", std::process::id()));
    let cleanup = temp.clone();

    let window_title = title.clone();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let path = app.path();
            let local = path.local_data_dir()?;
            let data = vec![path.app_data_dir()?, path.app_local_data_dir()?];
            let existing = win::Windows.entry(&product.name).ok().flatten();
            let default_dir = existing
                .and_then(|e| e.location)
                .filter(|l| ops::check_location(l, &product.exe).is_ok())
                .unwrap_or_else(|| local.join(&product.name));
            app.manage(Session {
                mode,
                product,
                source,
                target,
                default_dir,
                data,
                busy: AtomicBool::new(false),
                installed: Mutex::new(None),
            });
            let script = format!(
                "window.__BMW_INSTALLER__ = {};",
                serde_json::to_string(&mode)?
            );
            let window =
                WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("index.html".into()))
                    .title(&window_title)
                    .inner_size(880.0, 640.0)
                    .resizable(false)
                    .maximizable(false)
                    .decorations(false)
                    .center()
                    .data_directory(temp.join("webview"))
                    .initialization_script(&script)
                    .build()?;
            // Fit inside smaller/high-DPI laptop work areas (e.g., 1366x768 @ 125-150%)
            // so footer action buttons are never pushed off-screen.
            if let Ok(Some(monitor)) = window.current_monitor() {
                let scale = monitor.scale_factor();
                let work = monitor.work_area().size;
                let max_w = ((work.width as f64 / scale) - 24.0).max(620.0);
                let max_h = ((work.height as f64 / scale) - 24.0).max(460.0);
                if max_w < 880.0 || max_h < 640.0 {
                    let _ = window.set_resizable(true);
                    let _ = window.set_size(tauri::LogicalSize::new(
                        880.0_f64.min(max_w),
                        640.0_f64.min(max_h),
                    ));
                    let _ = window.center();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing mid-run would skip the rollback, so wait for the run to end.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.state::<Session>().busy.load(Ordering::SeqCst) {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            installer_info,
            installer_validate,
            installer_browse,
            installer_install,
            installer_uninstall,
            installer_launch,
        ])
        .build(context);
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            win::message(
                &title,
                &format!("BraveModworks setup couldn't start.\n\n{e}"),
            );
            return;
        }
    };
    app.run(move |_, event| {
        if let RunEvent::Exit = event {
            remove_later(&cleanup);
        }
    });
}

fn relaunch_from_temp(exe: &Path) -> std::io::Result<()> {
    let dir = exe
        .parent()
        .ok_or_else(|| std::io::Error::other("no install folder"))?;
    let temp = std::env::temp_dir().join(format!("{UNINSTALL_COPY}{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let copy = temp.join("uninstall.exe");
    fs::copy(exe, &copy)?;
    Command::new(copy)
        .arg("--uninstall")
        .arg("--target")
        .arg(dir)
        .spawn()
        .map(drop)
}

/// Builds the cmd.exe cleanup script using environment-variable expansion (`!_BMS_CLEAN_N!`)
/// so special characters in `%TEMP%` (e.g., `&`, `^`, `%`, `(`, `)`) are never interpreted as
/// shell metacharacters, and retries briefly while WebView2 child processes release locks.
fn cleanup_command(folders: &[PathBuf]) -> Command {
    let mut cmd = Command::new(win::system_exe(r"System32\cmd.exe"));
    let mut removes = String::new();
    let mut check = String::new();
    for (index, folder) in folders.iter().enumerate() {
        let var = format!("_BMS_CLEAN_{index}");
        cmd.env(&var, folder);
        removes.push_str(&format!(
            "if exist \"!{var}!\" rmdir /s /q \"!{var}!\" 2>nul & "
        ));
        check.push_str(&format!("if exist \"!{var}!\" set _BMS_LEFT=1 & "));
    }
    let script = format!(
        "for /L %i in (1,1,15) do (ping -n 2 127.0.0.1 >nul & {removes}set _BMS_LEFT= & {check}if not defined _BMS_LEFT exit /b 0)"
    );
    cmd.raw_arg(format!("/d /v:on /c \"{script}\""))
        .creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Deletes the webview profile, and a temporary uninstall copy, once this process exits.
fn remove_later(temp: &Path) {
    let mut folders = vec![temp.to_path_buf()];
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        let in_temp = dir
            .parent()
            .is_some_and(|p| ops::same_path(p, &std::env::temp_dir()));
        if in_temp
            && dir
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(UNINSTALL_COPY))
        {
            folders.push(dir);
        }
    }
    let _ = cleanup_command(&folders).spawn();
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Existing {
    version: Option<String>,
    location: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    mode: Mode,
    product: String,
    version: String,
    location: String,
    existing: Option<Existing>,
    bytes: u64,
    data: Vec<String>,
}

#[tauri::command]
fn installer_info(s: State<Session>) -> Info {
    let existing = win::Windows.entry(&s.product.name).ok().flatten().and_then(
        |Entry { location, version }| {
            Some(Existing {
                version,
                location: location?.display().to_string(),
            })
        },
    );
    let location = match s.mode {
        Mode::Install => &s.default_dir,
        Mode::Uninstall => &s.target,
    };
    Info {
        mode: s.mode,
        product: s.product.name.clone(),
        version: s.product.version.clone(),
        location: location.display().to_string(),
        existing,
        bytes: fs::metadata(&s.source).map(|m| m.len()).unwrap_or(0),
        data: s.data.iter().map(|d| d.display().to_string()).collect(),
    }
}

/// Returns a catalog message key when the folder can't be used.
#[tauri::command]
fn installer_validate(s: State<Session>, dir: String) -> Option<&'static str> {
    ops::check_location(Path::new(dir.trim()), &s.product.exe).err()
}

/// Lets the person pick a parent folder; the product folder goes inside it.
#[tauri::command]
async fn installer_browse(
    app: AppHandle,
    s: State<'_, Session>,
    current: String,
) -> Result<Option<String>, ()> {
    let mut dialog = app.dialog().file();
    if let Some(parent) = Path::new(&current).parent().filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(parent);
    }
    let Some(picked) = dialog
        .blocking_pick_folder()
        .and_then(|p| p.into_path().ok())
    else {
        return Ok(None);
    };
    let named = picked
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&s.product.name));
    let ours = picked.join(&s.product.exe).is_file();
    let dir = if named || ours {
        picked
    } else {
        picked.join(&s.product.name)
    };
    Ok(Some(dir.display().to_string()))
}

struct Busy<'a>(&'a AtomicBool);

impl<'a> Busy<'a> {
    fn take(flag: &'a AtomicBool) -> Result<Self, Failure> {
        if flag.swap(true, Ordering::SeqCst) {
            return Err(Failure::new("check", "installer.busy", ""));
        }
        Ok(Busy(flag))
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
async fn installer_install(
    s: State<'_, Session>,
    dir: String,
    desktop: bool,
    close_running: bool,
    force_close: bool,
    on_event: Channel<ops::Event>,
) -> Result<String, Failure> {
    let _busy = Busy::take(&s.busy)?;
    let folders = win::start_menu()
        .and_then(|start| Ok((start, if desktop { Some(win::desktop()?) } else { None })));
    let (start, desk) =
        folders.map_err(|e| Failure::new("shortcuts", "installer.folderMissing", e))?;
    let (product, source, dir) = (
        s.product.clone(),
        s.source.clone(),
        PathBuf::from(dir.trim()),
    );
    let exe = tauri::async_runtime::spawn_blocking(move || {
        ops::check_location(&dir, &product.exe).map_err(|key| Failure::new("check", key, ""))?;
        let target = dir.join(&product.exe);
        if force_close {
            let registered = win::Windows
                .entry(&product.name)
                .map_err(|e| Failure::new("check", "installer.closeCheckFailed", e))?
                .and_then(|entry| entry.location);
            running::verify_end_target(
                &target,
                &source,
                &product.exe,
                registered.as_deref(),
                close_running,
            )?;
        }
        running::prepare_update(&target, close_running, force_close)?;
        let req = ops::InstallRequest {
            product: &product,
            source: &source,
            dir: &dir,
            start_menu: &start,
            desktop: desk.as_deref(),
            pace: PACE,
        };
        ops::install(&win::Windows, &req, &mut |e| {
            let _ = on_event.send(e);
        })
    })
    .await
    .map_err(|e| Failure::new("check", "installer.busy", e))??;
    let shown = exe.display().to_string();
    *s.installed.lock().unwrap_or_else(|e| e.into_inner()) = Some(exe);
    Ok(shown)
}

#[tauri::command]
async fn installer_uninstall(
    s: State<'_, Session>,
    remove_data: bool,
    on_event: Channel<ops::Event>,
) -> Result<usize, Failure> {
    let _busy = Busy::take(&s.busy)?;
    let start =
        win::start_menu().map_err(|e| Failure::new("shortcuts", "installer.folderMissing", e))?;
    // Desktop may be redirected or unavailable; never block uninstall if Start menu is valid.
    let desk = win::desktop().ok();
    let (product, dir) = (s.product.clone(), s.target.clone());
    let data = if remove_data {
        s.data.clone()
    } else {
        Vec::new()
    };
    tauri::async_runtime::spawn_blocking(move || {
        // A closed window doesn't mean the manager has quit. Say so, and leave
        // quitting it to the person.
        running::prepare_update(&dir.join(&product.exe), false, false)?;
        let req = ops::UninstallRequest {
            product: &product,
            dir: &dir,
            start_menu: &start,
            desktop: desk.as_deref(),
            data: &data,
            pace: PACE,
        };
        ops::uninstall(&win::Windows, &req, &mut |e| {
            let _ = on_event.send(e);
        })
    })
    .await
    .map_err(|e| Failure::new("check", "installer.busy", e))?
}

/// Opens the manager this window just installed, then closes setup.
#[tauri::command]
fn installer_launch(app: AppHandle, s: State<Session>) -> Result<(), String> {
    let exe = s
        .installed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let exe = exe.ok_or("Nothing was installed.")?;
    let mut command = Command::new(&exe);
    if let Some(dir) = exe.parent() {
        command.current_dir(dir);
    }
    command.spawn().map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(args: &[&str], exe: &str) -> Option<Mode> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        mode_for(&args, Path::new(exe))
    }

    #[test]
    fn cleanup_command_passes_special_paths_via_env_without_shell_interpolation() {
        let tricky = PathBuf::from(r"C:\Users\A & B^%OS%\AppData\Local\Temp\BraveModworks-setup-1");
        let cmd = cleanup_command(std::slice::from_ref(&tricky));
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(envs
            .iter()
            .any(|(k, v)| *k == "_BMS_CLEAN_0" && *v == Some(tricky.as_os_str())));
        let args: String = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(args.contains("!_BMS_CLEAN_0!"));
        assert!(!args.contains("A & B"));
    }

    #[test]
    fn the_file_name_or_a_flag_selects_the_installer() {
        let setup = r"C:\Downloads\BraveModworks Manager_0.1.0_x64-setup.exe";
        assert_eq!(mode(&[], setup), Some(Mode::Install));
        assert_eq!(
            mode(
                &[],
                r"C:\Downloads\BraveModworks Manager_0.1.0_x64-SETUP (1).exe"
            ),
            Some(Mode::Install)
        );
        let installed =
            r"C:\Users\Example User\AppData\Local\BraveModworks Manager\BraveModworks Manager.exe";
        assert_eq!(mode(&[], installed), None);
        assert_eq!(mode(&["--uninstall"], installed), Some(Mode::Uninstall));
        assert_eq!(mode(&["--install"], installed), Some(Mode::Install));
        assert_eq!(mode(&["--uninstall"], setup), Some(Mode::Uninstall));
        // A program merely containing "-setup" in its name is still the manager.
        assert_eq!(mode(&[], r"C:\Appsms-setup-test.exe"), None);
        assert_eq!(mode(&[], r"C:\Downloadspp-setup (copy).exe"), None);
    }
}
