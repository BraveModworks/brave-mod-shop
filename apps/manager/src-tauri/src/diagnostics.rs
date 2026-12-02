use crate::{lock, Res, Store};
use bms_manager::PreviewManager;
use serde::Serialize;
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

fn report_bytes(version: &str, manager: Option<&PreviewManager>) -> Res<Vec<u8>> {
    let preview_store = manager.map(|manager| PreviewStoreReport {
        revision: manager.revision(),
        safe_mode: manager.safe_mode(),
        active_preview: manager.active_preview(),
        previews: manager
            .entries()
            .iter()
            .map(|entry| PreviewIdentity {
                id: &entry.id,
                version: &entry.version,
            })
            .collect(),
    });
    serde_json::to_vec_pretty(&Report {
        schema_version: 1,
        app_version: version,
        preview_store,
    })
    .map_err(|_| "Couldn’t create the diagnostics report.".into())
}

fn save_report(path: &Path, bytes: &[u8]) -> io::Result<()> {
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
) -> Res<bool> {
    let bytes = report_bytes(
        &app.package_info().version.to_string(),
        lock(&store).as_ref().ok(),
    )?;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("JSON report", &["json"])
        .set_file_name("bravemodworks-diagnostics.json")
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
        let bytes = report_bytes("0.1.0", Some(&manager)).unwrap();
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
            serde_json::from_slice(&report_bytes("0.1.0", None).unwrap()).unwrap();
        assert_eq!(
            unavailable,
            json!({"schemaVersion": 1, "appVersion": "0.1.0", "previewStore": null})
        );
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
