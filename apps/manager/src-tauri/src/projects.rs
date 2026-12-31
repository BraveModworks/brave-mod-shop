//! Native Studio commands. The webview refers to registered projects by index.
use super::{status, with, Res, Status, Store};
use bms_manager::project_registry::ProjectRegistry;
use bms_sdk::{
    pack_directory,
    project::{create_project as sdk_create_project, ProjectKind, ProjectSpec},
    project_document::{
        inspect_project, read_document, save_document, DocumentSnapshot, ProjectDocument,
    },
    write_package,
};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::State;
use tauri_plugin_dialog::DialogExt;

/// Opened on first use, so only Studio pays for reading it.
pub(super) struct Projects {
    data: Res<PathBuf>,
    registry: Mutex<Option<Res<ProjectRegistry>>>,
}

impl Projects {
    pub(super) fn new(data: Res<PathBuf>) -> Self {
        Self {
            data,
            registry: Mutex::new(None),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut ProjectRegistry) -> Res<T>) -> Res<T> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "Studio project registry must be reopened")?;
        let open = || open_registry(&self.data.clone()?.join("projects"));
        f(registry
            .get_or_insert_with(open)
            .as_mut()
            .map_err(|e| e.to_owned())?)
    }
}

fn open_registry(root: &Path) -> Res<ProjectRegistry> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let empty = fs::read_dir(root)
        .map_err(|e| e.to_string())?
        .next()
        .is_none();
    if empty {
        ProjectRegistry::initialize(root)
    } else {
        ProjectRegistry::open(root)
    }
    .map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProjectInfo {
    index: usize,
    path: String,
    id: Option<String>,
    name: Option<String>,
    version: Option<String>,
    capabilities: Vec<String>,
    has_settings: bool,
    error: Option<String>,
}

fn project_info(index: usize, path: &Path) -> ProjectInfo {
    let result = inspect_project(path);
    let project = result.as_ref().ok();
    ProjectInfo {
        index,
        path: display_path(path),
        id: project.map(|m| m.id().to_owned()),
        name: project.map(|m| m.name().to_owned()),
        version: project.map(|m| m.version().to_string()),
        capabilities: project
            .map(|m| m.capabilities().to_vec())
            .unwrap_or_default(),
        has_settings: read_document(path, ProjectDocument::Settings).is_ok(),
        error: result.err().map(|e| e.to_string()),
    }
}

fn display_path(path: &Path) -> String {
    let label = path.to_string_lossy();
    if let Some(name) = label.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{name}");
    }
    label.strip_prefix(r"\\?\").unwrap_or(&label).to_owned()
}

fn pick_folder(app: &tauri::AppHandle) -> Res<Option<PathBuf>> {
    app.dialog()
        .file()
        .blocking_pick_folder()
        .map(|path| path.into_path().map_err(|e| e.to_string()))
        .transpose()
}

#[tauri::command]
pub(super) async fn list_projects(p: State<'_, Projects>) -> Res<Vec<ProjectInfo>> {
    p.with(|registry| {
        let folders = registry.folders().map_err(|e| e.to_string())?;
        Ok(folders
            .iter()
            .enumerate()
            .map(|(index, path)| project_info(index, path))
            .collect())
    })
}

#[tauri::command]
pub(super) async fn create_project(
    app: tauri::AppHandle,
    p: State<'_, Projects>,
    kind: ProjectKind,
    repository: String,
    name: String,
    license: String,
) -> Res<Option<ProjectInfo>> {
    let resolved = tauri::async_runtime::spawn_blocking(move || {
        bms_sdk::github_repository::resolve(&repository)
    })
    .await
    .map_err(|_| "studio.repositoryLookupFailed".to_owned())?
    .map_err(|e| e.code().to_owned())?;
    let folder = resolved.folder_name();
    let id = resolved.package_id();
    let Some(parent) = pick_folder(&app)? else {
        return Ok(None);
    };
    let root = parent.join(folder);
    let spec = ProjectSpec {
        kind,
        id,
        name,
        version: "0.1.0".into(),
        license,
    };
    p.with(|registry| {
        sdk_create_project(&root, &spec).map_err(|e| e.to_string())?;
        register(registry, &root).map(Some)
    })
}

fn register(registry: &mut ProjectRegistry, root: &Path) -> Res<ProjectInfo> {
    let index = registry.add(root).map_err(|e| e.to_string())?;
    let path = registry.folder(index).map_err(|e| e.to_string())?;
    Ok(project_info(index, path))
}

#[tauri::command]
pub(super) async fn import_project(
    app: tauri::AppHandle,
    p: State<'_, Projects>,
) -> Res<Option<ProjectInfo>> {
    let Some(root) = pick_folder(&app)? else {
        return Ok(None);
    };
    p.with(|registry| register(registry, &root).map(Some))
}

#[tauri::command]
pub(super) async fn project_document(
    p: State<'_, Projects>,
    index: usize,
    kind: ProjectDocument,
) -> Res<DocumentSnapshot> {
    p.with(|registry| {
        let root = registry.folder(index).map_err(|e| e.to_string())?;
        read_document(root, kind).map_err(|e| e.to_string())
    })
}

#[tauri::command]
pub(super) async fn save_project_document(
    p: State<'_, Projects>,
    index: usize,
    kind: ProjectDocument,
    expected_revision: String,
    text: String,
) -> Res<DocumentSnapshot> {
    p.with(|registry| {
        let root = registry.folder(index).map_err(|e| e.to_string())?;
        save_document(root, kind, &expected_revision, &text).map_err(|e| e.to_string())?;
        read_document(root, kind).map_err(|e| e.to_string())
    })
}

#[tauri::command]
pub(super) async fn export_project(
    app: tauri::AppHandle,
    p: State<'_, Projects>,
    index: usize,
) -> Res<bool> {
    let Some(output) = app
        .dialog()
        .file()
        .add_filter("BraveModworks developer bundle", &["bmsdev"])
        .set_file_name("mod.bmsdev")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let output = output.into_path().map_err(|e| e.to_string())?;
    if !output
        .extension()
        .and_then(|part| part.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bmsdev"))
    {
        return Err("Choose a .bmsdev filename".into());
    }
    p.with(|registry| {
        let root = registry.folder(index).map_err(|e| e.to_string())?;
        write_package(root, &output).map_err(|e| e.to_string())?;
        Ok(true)
    })
}

#[tauri::command]
pub(super) async fn preview_project(
    s: State<'_, Store>,
    p: State<'_, Projects>,
    index: usize,
) -> Res<Status> {
    let bytes = p.with(|registry| {
        let root = registry.folder(index).map_err(|e| e.to_string())?;
        pack_directory(root).map_err(|e| e.to_string())
    })?;
    with(&s, |m| {
        m.import_preview(&bytes).map_err(|e| e.to_string())?;
        status(m)
    })
}
