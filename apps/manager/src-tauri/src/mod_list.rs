//! A saved list of installed mods, for reinstalling them on another PC. The file
//! names packages and carries none: reading one installs nothing, and each mod still
//! goes through the marketplace download, its checks and the user's confirmation.
use crate::{
    diagnostics::save_report,
    lock,
    marketplace::{plain_text, valid_id},
    status, Res, Store,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Read},
    path::Path,
};
use tauri::State;
use tauri_plugin_dialog::DialogExt;

const FORMAT: &str = "bravemodworks.mod-list";
const SCHEMA_VERSION: u32 = 1;
const MAX_FILE: u64 = 128 * 1024;
/// The preview store holds no more mods than this.
const MAX_MODS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListedMod {
    id: String,
    name: String,
    version: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModList {
    format: String,
    schema_version: u32,
    mods: Vec<ListedMod>,
}

/// Three plain numbers, the only versions the preview store accepts.
fn valid_version(version: &str) -> bool {
    version.len() <= 40
        && version.split('.').count() == 3
        && version.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part == "0" || !part.starts_with('0'))
        })
}

fn encode(mods: Vec<ListedMod>) -> Res<Vec<u8>> {
    serde_json::to_vec_pretty(&ModList {
        format: FORMAT.into(),
        schema_version: SCHEMA_VERSION,
        mods,
    })
    .map_err(|_| "modList.saveFailed".into())
}

fn decode(bytes: &[u8]) -> Res<Vec<ListedMod>> {
    let list: ModList = serde_json::from_slice(bytes).map_err(|_| "modList.invalid")?;
    let mut ids = HashSet::new();
    let valid = list.format == FORMAT
        && list.schema_version == SCHEMA_VERSION
        && list.mods.len() <= MAX_MODS
        && list.mods.iter().all(|item| {
            valid_id(&item.id)
                && plain_text(&item.name, 1, 128, false)
                && valid_version(&item.version)
                && ids.insert(&item.id)
        });
    if !valid {
        return Err("modList.invalid".into());
    }
    Ok(list.mods)
}

fn read_list(path: &Path) -> Res<Vec<ListedMod>> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE + 1).read_to_end(&mut bytes))
        .map_err(|_| "modList.readFailed")?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("modList.invalid".into());
    }
    decode(&bytes)
}

/// Saves the ID, name and version of each installed mod. Settings stay out of the
/// file because grouped settings can hold text and sites the user typed.
#[tauri::command]
pub(crate) async fn export_mod_list(app: tauri::AppHandle, s: State<'_, Store>) -> Res<bool> {
    // Reading the store is allowed while a mod is running, unlike changing it.
    let installed = {
        let store = lock(&s);
        status(store.as_ref().map_err(|error| error.message.clone())?)?
    };
    let mods = installed
        .previews
        .into_iter()
        .map(|b| ListedMod {
            id: b.id,
            name: b.name,
            version: b.version,
        })
        .collect();
    let bytes = encode(mods)?;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("JSON", &["json"])
        .set_file_name("bravemodworks-mods.json")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = file.into_path().map_err(|_| "modList.saveFailed")?;
    save_report(&path, &bytes).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            "modList.exists"
        } else {
            "modList.saveFailed"
        }
    })?;
    Ok(true)
}

/// Reads a list chosen in the native dialog, for display. Installs nothing.
#[tauri::command]
pub(crate) async fn read_mod_list(app: tauri::AppHandle) -> Res<Option<Vec<ListedMod>>> {
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("JSON", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|_| "modList.readFailed")?;
    read_list(&path).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn listed(id: &str, version: &str) -> ListedMod {
        ListedMod {
            id: id.into(),
            name: "Compact Layout".into(),
            version: version.into(),
        }
    }

    #[test]
    fn a_saved_list_reads_back_and_is_never_overwritten() {
        let root = crate::tests::scratch("mod-list");
        let path = root.join("mods.json");
        let mods = vec![
            listed("org.example.one", "1.0.0"),
            listed("org.example.two", "0.10.3"),
        ];
        let bytes = encode(mods.clone()).unwrap();
        save_report(&path, &bytes).unwrap();
        assert_eq!(read_list(&path).unwrap(), mods);
        assert_eq!(
            save_report(&path, b"{}").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(read_list(&path).unwrap(), mods);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_exported_store_lists_identities_without_settings() {
        let root = crate::tests::scratch("mod-list-store");
        let mut manager = crate::open_store(&root.join("store")).unwrap();
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../sdk/examples/compact-layout");
        let entry = manager
            .import_preview(&bms_sdk::pack_directory(&example).unwrap())
            .unwrap();
        let bundle = status(&manager).unwrap().previews.remove(0);
        let bytes = encode(vec![ListedMod {
            id: bundle.id,
            name: bundle.name.clone(),
            version: bundle.version,
        }])
        .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            json!({
                "format": "bravemodworks.mod-list", "schemaVersion": 1,
                "mods": [{"id": entry.id, "name": bundle.name, "version": entry.version}]
            })
        );
        // Whatever the store accepts must survive the round trip.
        assert_eq!(decode(&bytes).unwrap()[0].id, entry.id);
        drop(manager);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_lists_are_refused() {
        let list = |mods: serde_json::Value| {
            json!({"format": FORMAT, "schemaVersion": 1, "mods": mods}).to_string()
        };
        let one = json!({"id": "org.example.one", "name": "One", "version": "1.0.0"});
        assert_eq!(decode(list(json!([one])).as_bytes()).unwrap().len(), 1);
        assert!(decode(list(json!([])).as_bytes()).unwrap().is_empty());

        let with = |key: &str, value: serde_json::Value| {
            let mut item = one.clone();
            item[key] = value;
            list(json!([item]))
        };
        let refused = [
            "".to_owned(),
            "[]".to_owned(),
            json!({"format": "other", "schemaVersion": 1, "mods": []}).to_string(),
            json!({"format": FORMAT, "schemaVersion": 2, "mods": []}).to_string(),
            json!({"format": FORMAT, "schemaVersion": 1, "mods": [], "url": "x"}).to_string(),
            list(json!([one, one])),
            list(json!(vec![one.clone(); MAX_MODS + 1])),
            with("id", json!("../../escape")),
            with("id", json!("")),
            with("name", json!("line\nbreak")),
            with("name", json!("x".repeat(129))),
            with("version", json!("1.0")),
            with("version", json!("1.0.0-beta.1")),
            with("version", json!("01.0.0")),
            with("sha256", json!("extra")),
        ];
        for text in refused {
            assert_eq!(
                decode(text.as_bytes()),
                Err("modList.invalid".into()),
                "{text}"
            );
        }
    }

    #[test]
    fn oversized_and_missing_files_are_refused() {
        let root = crate::tests::scratch("mod-list-size");
        let path = root.join("big.json");
        fs::write(&path, vec![b' '; MAX_FILE as usize + 1]).unwrap();
        assert_eq!(read_list(&path), Err("modList.invalid".into()));
        assert_eq!(
            read_list(&root.join("missing.json")),
            Err("modList.readFailed".into())
        );
        fs::remove_dir_all(root).unwrap();
    }
}
