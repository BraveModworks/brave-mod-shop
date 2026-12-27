#[cfg(native_runtime)]
use crate::regular_runtime::diagnostic::{build_number, Entry};
use crate::{lock, Res, Store};
use bms_manager::PreviewManager;
use serde::Serialize;
#[cfg(native_runtime)]
use std::collections::BTreeMap;
use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::Path,
};
use tauri::State;
use tauri_plugin_dialog::DialogExt;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    schema_version: u32,
    app_version: &'a str,
    preview_store: Option<PreviewStoreReport<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_runtime: Option<NativeReport>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewStoreReport<'a> {
    revision: u64,
    safe_mode: bool,
    active_preview: Option<&'a str>,
    previews: Vec<PreviewIdentity<'a>>,
}

#[derive(Serialize)]
struct PreviewIdentity<'a> {
    id: &'a str,
    version: &'a str,
}

#[cfg(not(native_runtime))]
type NativeReport = ();

#[cfg(native_runtime)]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NativeReport {
    architecture: &'static str,
    #[cfg(windows)]
    windows_build: Option<u32>,
    /// Distribution and version, such as `ubuntu 24.04`.
    #[cfg(target_os = "linux")]
    system: Option<String>,
    brave_build: Option<[u32; 4]>,
    recovery_pending: bool,
    log_readable: bool,
    general: Vec<Entry>,
    mods: BTreeMap<String, Vec<Entry>>,
}

#[cfg(native_runtime)]
pub(crate) fn group_events(
    history: Vec<Entry>,
    mod_id: Option<&str>,
) -> (Vec<Entry>, BTreeMap<String, Vec<Entry>>) {
    let mut general = Vec::new();
    let mut mods: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for entry in history {
        match &entry.package {
            None => general.push(entry),
            Some(package) if mod_id.is_none_or(|id| id == package.id) => {
                mods.entry(package.id.clone()).or_default().push(entry);
            }
            Some(_) => {}
        }
    }
    (general, mods)
}

#[cfg(all(native_runtime, windows))]
fn windows_build() -> Option<u32> {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .ok()?
        .get_value::<String, _>("CurrentBuildNumber")
        .ok()?
        .parse()
        .ok()
}

/// `ID` and `VERSION_ID` of os-release. A rolling distribution has no version.
#[cfg(all(native_runtime, target_os = "linux"))]
fn distribution(release: &str) -> Option<String> {
    let field = |name: &str| {
        release
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            .map(|value| value.trim_matches(['"', '\'']))
            .filter(|value| {
                (1..=32).contains(&value.len())
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
    };
    let id = field("ID")?;
    Some(field("VERSION_ID").map_or_else(|| id.to_owned(), |version| format!("{id} {version}")))
}

#[cfg(native_runtime)]
async fn runtime_report(store: &State<'_, Store>, mod_id: Option<&str>) -> Option<NativeReport> {
    let (history, recovery_pending, log_readable) = {
        let owner = lock(store);
        let mut runtime = store.regular.lock().ok()?;
        if owner.is_ok() {
            runtime.status();
        }
        runtime.crash_diagnostics()?
    };
    let (general, mods) = group_events(history, mod_id);
    #[cfg(windows)]
    let installs = crate::detect_brave_in(&crate::brave_search_roots());
    #[cfg(target_os = "linux")]
    let installs = crate::linux::brave::detect(None);
    let brave_build = installs
        .into_iter()
        .find(|install| install.channel == "Release")
        .and_then(|install| build_number(install.build.as_deref()?));
    Some(NativeReport {
        architecture: std::env::consts::ARCH,
        #[cfg(windows)]
        windows_build: windows_build(),
        #[cfg(target_os = "linux")]
        system: std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|release| distribution(&release)),
        brave_build,
        recovery_pending,
        log_readable,
        general,
        mods,
    })
}

fn report_bytes(
    version: &str,
    manager: Option<&PreviewManager>,
    mod_id: Option<&str>,
    native_runtime: Option<NativeReport>,
) -> Res<Vec<u8>> {
    if let Some(id) = mod_id {
        if !manager.is_some_and(|manager| manager.entries().iter().any(|entry| entry.id == id)) {
            return Err("diagnostics.modUnavailable".into());
        }
    }
    let preview_store = manager.map(|manager| PreviewStoreReport {
        revision: manager.revision(),
        safe_mode: manager.safe_mode(),
        active_preview: manager
            .active_preview()
            .filter(|id| mod_id.is_none_or(|selected| selected == *id)),
        previews: manager
            .entries()
            .iter()
            .filter(|entry| mod_id.is_none_or(|id| entry.id == id))
            .map(|entry| PreviewIdentity {
                id: &entry.id,
                version: &entry.version,
            })
            .collect(),
    });
    serde_json::to_vec_pretty(&Report {
        schema_version: if native_runtime.is_some() { 2 } else { 1 },
        app_version: version,
        preview_store,
        native_runtime,
    })
    .map_err(|_| "Couldn’t create the diagnostics report.".into())
}

/// Writes a new file and never replaces an existing one.
pub(crate) fn save_report(path: &Path, bytes: &[u8]) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(bytes)
}

#[tauri::command]
pub(crate) async fn export_diagnostics(
    app: tauri::AppHandle,
    store: State<'_, Store>,
    mod_id: Option<String>,
) -> Res<bool> {
    #[cfg(native_runtime)]
    let native_runtime = runtime_report(&store, mod_id.as_deref()).await;
    #[cfg(not(native_runtime))]
    let native_runtime = None;
    let bytes = report_bytes(
        &app.package_info().version.to_string(),
        lock(&store).as_ref().ok(),
        mod_id.as_deref(),
        native_runtime,
    )?;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("JSON report", &["json"])
        .set_file_name(if mod_id.is_some() {
            "bravemodworks-mod-diagnostics.json"
        } else {
            "bravemodworks-diagnostics.json"
        })
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = file
        .into_path()
        .map_err(|_| "Choose a file on this computer.")?;
    save_report(&path, &bytes).map_err(|err| {
        if err.kind() == io::ErrorKind::AlreadyExists {
            "Choose a new file name for the diagnostics report."
        } else {
            "Couldn’t save the diagnostics report."
        }
    })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[cfg(all(native_runtime, target_os = "linux"))]
    #[test]
    fn the_distribution_is_named_without_free_text() {
        let named = |release: &str| distribution(release);
        assert_eq!(
            named("NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nID=ubuntu\n").as_deref(),
            Some("ubuntu 24.04")
        );
        assert_eq!(
            named("ID=arch\nBUILD_ID=rolling\n").as_deref(),
            Some("arch")
        );
        assert_eq!(named("ID=\"my computer\"\n"), None);
        assert_eq!(named(""), None);
    }

    #[test]
    fn report_discloses_only_preview_identity_and_status() {
        let root = crate::tests::scratch("diagnostics");
        let store = root.join("store");
        fs::create_dir(&store).unwrap();
        let mut manager = PreviewManager::initialize(&store).unwrap();
        let package = bms_sdk::pack_directory(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../sdk/examples/compact-layout"),
        )
        .unwrap();
        manager.import_preview(&package).unwrap();
        let entry = &manager.entries()[0];
        let bytes = report_bytes("0.1.0", Some(&manager), None, None).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            report,
            json!({
                "schemaVersion": 1, "appVersion": "0.1.0",
                "previewStore": {
                    "revision": manager.revision(), "safeMode": false, "activePreview": null,
                    "previews": [{"id": entry.id, "version": entry.version}]
                }
            })
        );
        let unavailable: serde_json::Value =
            serde_json::from_slice(&report_bytes("0.1.0", None, None, None).unwrap()).unwrap();
        assert_eq!(
            unavailable,
            json!({"schemaVersion": 1, "appVersion": "0.1.0", "previewStore": null})
        );
        drop(manager);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mod_report_omits_other_installed_preview_identities() {
        let root = crate::tests::scratch("mod-diagnostics");
        let store = root.join("store");
        fs::create_dir(&store).unwrap();
        let mut manager = PreviewManager::initialize(&store).unwrap();
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../sdk/examples");
        for name in ["compact-layout", "toolbar-spacing"] {
            manager
                .import_preview(&bms_sdk::pack_directory(&examples.join(name)).unwrap())
                .unwrap();
        }
        let visible = &manager.entries()[0].id;
        let excluded = &manager.entries()[1].id;
        let bytes = report_bytes("0.1.0", Some(&manager), Some(visible), None).unwrap();
        let report = String::from_utf8(bytes).unwrap();
        assert!(report.contains(visible));
        assert!(!report.contains(excluded));
        assert!(report_bytes("0.1.0", Some(&manager), Some("org.example.missing"), None).is_err());
        drop(manager);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn save_refuses_to_overwrite_a_diagnostics_file() {
        let root = crate::tests::scratch("diagnostic-file");
        let path = root.join("test.json");
        save_report(&path, b"original").unwrap();
        let err = save_report(&path, b"replacement").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(path).unwrap(), b"original");
        fs::remove_dir_all(root).unwrap();
    }
}
