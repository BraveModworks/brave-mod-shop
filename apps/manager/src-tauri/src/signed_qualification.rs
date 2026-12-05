//! Explicitly opted-in native QA entry point; no production webview, launch,
//! normal app-data store, or permission grants.
mod provision;

use bms_catalog_trust::{InstallStoreStatus, OfflineInstallStore, PackageReview};
use std::{ffi::OsString, path::PathBuf};
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

type Res<T> = Result<T, String>;
const TITLE: &str = "Signed test qualification - NOT FOR PRODUCTION";

enum Operation {
    Initialize,
    Status,
    Install {
        id: String,
        index: String,
        digest: String,
    },
    Remove {
        id: String,
        digest: String,
    },
}

struct Launch {
    store: PathBuf,
    root: PathBuf,
    root_sha256: String,
    mirror: PathBuf,
    operation: Operation,
}

impl Launch {
    fn parse(args: &[OsString]) -> Res<Self> {
        let [mode, store, root, root_sha256, mirror, rest @ ..] = args else {
            return Err("Expected operation, store directory, independent root file, root SHA-256 and mirror directory.".into());
        };
        let text = |s: &OsString| {
            s.clone()
                .into_string()
                .map_err(|_| "Invalid UTF-8 qualification argument.".to_owned())
        };
        let operation = match (mode.to_str(), rest) {
            (Some("init"), []) => Operation::Initialize,
            (Some("status"), []) => Operation::Status,
            (Some("install"), [id, index, digest]) => Operation::Install {
                id: text(id)?, index: text(index)?, digest: text(digest)?,
            },
            (Some("remove"), [id, digest]) => Operation::Remove {
                id: text(id)?, digest: text(digest)?,
            },
            _ => return Err("Expected init, status, install <id> <index SHA-256> <package SHA-256>, or remove <id> <package SHA-256>.".into()),
        };
        Ok(Self {
            store: store.into(),
            root: root.into(),
            root_sha256: text(root_sha256)?,
            mirror: mirror.into(),
            operation,
        })
    }
}

struct Qualification {
    store: OfflineInstallStore,
    mirror: PathBuf,
}

impl Qualification {
    fn open(launch: &Launch) -> Res<Self> {
        provision::check_locations(&launch.store, &launch.root, &launch.mirror)?;
        let pin = provision::root_pin(&launch.root, &launch.root_sha256)?;
        let store = if matches!(launch.operation, Operation::Initialize) {
            OfflineInstallStore::initialize(&launch.store, pin)
        } else {
            OfflineInstallStore::open(&launch.store, pin)
        }
        .map_err(|e| e.to_string())?;
        Ok(Self {
            store,
            mirror: launch.mirror.clone(),
        })
    }
}

fn confirm(app: &AppHandle, action: &str, package: &PackageReview, binding: &str) -> bool {
    let capabilities = if package.capabilities.is_empty() {
        "None".to_owned()
    } else {
        package.capabilities.join("\n")
    };
    app.dialog()
        .message(format!(
            "{action} this exact signed TEST package?\n\nID: {}\nVersion: {}\nSHA-256: {}\n{binding}\n\nRequested capabilities (no permissions granted):\n{capabilities}\n\nInstalled packages remain disabled. This does not activate Brave.",
            package.id, package.version, package.package_sha256,
        ))
        .title(TITLE)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show()
}

fn qualification_status(state: &Qualification) -> Res<InstallStoreStatus> {
    state.store.status().map_err(|e| e.to_string())
}

async fn qualification_install(
    app: &AppHandle,
    state: &mut Qualification,
    id: String,
    index: String,
    digest: String,
) -> Res<InstallStoreStatus> {
    let store = &mut state.store;
    let review = store
        .review_install(provision::mirror_files(&state.mirror)?, index, id, digest)
        .await
        .map_err(|e| e.to_string())?;
    let binding = format!("Catalog index SHA-256: {}", review.index_sha256());
    if !confirm(app, "Install", review.package(), &binding) {
        return Err("Native installation consent declined.".into());
    }
    store
        .install_reviewed(provision::mirror_files(&state.mirror)?, review, true)
        .await
        .map_err(|e| e.to_string())?;
    store.status().map_err(|e| e.to_string())
}

fn qualification_remove(
    app: &AppHandle,
    state: &mut Qualification,
    id: String,
    digest: String,
) -> Res<InstallStoreStatus> {
    let store = &mut state.store;
    let review = store
        .review_removal(&id, &digest)
        .map_err(|e| e.to_string())?;
    let binding = format!(
        "Installed index revision: {}",
        review.package_store_revision()
    );
    if !confirm(app, "Remove", review.package(), &binding) {
        return Err("Native removal consent declined.".into());
    }
    store
        .remove_reviewed(review, true)
        .map_err(|e| e.to_string())?;
    store.status().map_err(|e| e.to_string())
}

async fn execute(
    app: &AppHandle,
    state: &mut Qualification,
    operation: Operation,
) -> Res<InstallStoreStatus> {
    match operation {
        Operation::Initialize | Operation::Status => qualification_status(state),
        Operation::Install { id, index, digest } => {
            qualification_install(app, state, id, index, digest).await
        }
        Operation::Remove { id, digest } => qualification_remove(app, state, id, digest),
    }
}

/// The host launches one native operation. No webview exists and the normal
/// manager's commands and app-data stores are never initialized.
pub(super) fn run(args: &[OsString], mut context: tauri::Context<tauri::Wry>) -> Res<()> {
    let launch = Launch::parse(args)?;
    let mut qualification = Qualification::open(&launch)?;
    context.config_mut().app.windows.clear();
    let operation = launch.operation;
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let result = execute(&handle, &mut qualification, operation)
                    .await
                    .and_then(|status| {
                        serde_json::to_string_pretty(&status).map_err(|e| e.to_string())
                    });
                drop(qualification);
                let (message, code) = match result {
                    Ok(status) => {
                        println!("{status}");
                        (
                            format!("Installed test packages (all disabled):\n{status}"),
                            0,
                        )
                    }
                    Err(error) => {
                        eprintln!("{error}");
                        (format!("Qualification operation refused:\n{error}"), 1)
                    }
                };
                handle
                    .dialog()
                    .message(message)
                    .title(TITLE)
                    .blocking_show();
                handle.exit(code);
            });
            Ok(())
        })
        .run(context)
        .map_err(|e| e.to_string())
}
