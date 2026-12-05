//! Test-only bridge for independently generated Python TUF fixtures.
use bms_catalog_trust::{
    InstallRequest, InstalledCatalogMod, OfflineInstallStore, OfflineVerifier, PackageRequest,
    RemoveRequest,
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    env,
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
};

const MAX_INPUT: u64 = 68 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    root_hex: String,
    files: BTreeMap<String, String>,
    #[serde(default)]
    selection: Option<PackageRequest>,
    #[serde(default)]
    store_operation: Option<StoreOperation>,
    #[serde(default)]
    complete_catalog: bool,
    #[serde(default)]
    catalog_operation: Option<CatalogOperation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CatalogOperation {
    refresh: bool,
    installed: Vec<InstalledCatalogMod>,
    brave_build: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase", deny_unknown_fields)]
enum StoreOperation {
    Status,
    Install {
        selection: InstallRequest,
    },
    Remove {
        id: String,
    },
    RemoveExact {
        selection: RemoveRequest,
    },
    Catalog {
        refresh: bool,
        #[serde(rename = "braveBuild")]
        brave_build: Option<String>,
    },
}

fn store(
    mode: &std::ffi::OsStr,
    directory: &std::path::Path,
    pin: Vec<u8>,
    files: BTreeMap<String, Vec<u8>>,
    operation: StoreOperation,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut store = if mode == "store-init" {
        if !matches!(&operation, StoreOperation::Status) || !files.is_empty() {
            return Err("initialize the empty install store explicitly".into());
        }
        OfflineInstallStore::initialize(directory, pin)?
    } else if mode == "store-open" {
        OfflineInstallStore::open(directory, pin)?
    } else if mode == "store-migrate" {
        if !matches!(&operation, StoreOperation::Status) || !files.is_empty() {
            return Err("migrate the install store explicitly".into());
        }
        OfflineInstallStore::migrate_legacy(directory, pin)?
    } else if mode == "store-recover" {
        if !matches!(&operation, StoreOperation::Status) || !files.is_empty() {
            return Err("recover the unchanged trust cache explicitly".into());
        }
        OfflineInstallStore::recover_unchanged(directory, pin)?
    } else {
        return Err("expected explicit install store init, open, migration or recovery".into());
    };
    match operation {
        StoreOperation::Status => {
            if !files.is_empty() {
                return Err("status is cached inventory only".into());
            }
        }
        StoreOperation::Install { selection } => {
            tokio::runtime::Builder::new_current_thread()
                .build()?
                .block_on(store.install(files, selection))?;
        }
        StoreOperation::Remove { id } => {
            if !files.is_empty() {
                return Err("removal does not refresh trust".into());
            }
            store.remove(&id)?;
        }
        StoreOperation::RemoveExact { selection } => {
            if !files.is_empty() {
                return Err("removal does not refresh trust".into());
            }
            store.remove_exact(selection)?;
        }
        StoreOperation::Catalog {
            refresh,
            brave_build,
        } => {
            if !refresh && !files.is_empty() {
                return Err("cached catalog does not refresh trust".into());
            }
            let view = if refresh {
                tokio::runtime::Builder::new_current_thread()
                    .build()?
                    .block_on(store.refresh_catalog(files))?
            } else {
                store.catalog_view()
            };
            let updates = store.catalog_updates(brave_build.as_deref()).ok();
            println!(
                "{}",
                json!({"view": view, "updates": updates, "activationAuthorized": false})
            );
            return Ok(());
        }
    }
    println!("{}", serde_json::to_string(&store.status()?)?);
    Ok(())
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [mode, path] = args.as_slice() else {
        return Err("expected init/open and fixture cache path".into());
    };
    let mut input = Vec::new();
    io::stdin().take(MAX_INPUT + 1).read_to_end(&mut input)?;
    if input.len() as u64 > MAX_INPUT {
        return Err("fixture input too large".into());
    }
    let fixture: Fixture = serde_json::from_slice(&input)?;
    let pin = hex::decode(fixture.root_hex)?;
    let files = fixture
        .files
        .into_iter()
        .map(|(path, bytes)| hex::decode(bytes).map(|bytes| (path, bytes)))
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let directory = PathBuf::from(path);
    if let Some(operation) = fixture.store_operation {
        if fixture.selection.is_some()
            || fixture.catalog_operation.is_some()
            || fixture.complete_catalog
        {
            return Err("ambiguous fixture operation".into());
        }
        return store(mode, &directory, pin, files, operation);
    }
    let mut verifier = if mode == "init" {
        OfflineVerifier::initialize(&directory, pin)?
    } else if mode == "open" {
        OfflineVerifier::open(&directory, pin)?
    } else {
        return Err("expected explicit init or open".into());
    };
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    if fixture.complete_catalog {
        if fixture.selection.is_some() || fixture.catalog_operation.is_some() {
            return Err("ambiguous complete catalogue fixture operation".into());
        }
        let before = verifier.cache_binding()?;
        let refresh = runtime.block_on(verifier.verify_complete_test_catalog(files))?;
        let (policy, catalog) = refresh.into_parts();
        let data = match catalog {
            Ok(catalog) => {
                let entries: Vec<_> = catalog
                    .entries()
                    .iter()
                    .map(|entry| {
                        json!({
                            "id": entry.listing().id,
                            "target": entry.target_path(),
                            "sha256": sha2_hex(entry.bytes()),
                            "assetId": entry.provenance().asset_id,
                            "compatibility": entry.listing().review.compatibility,
                        })
                    })
                    .collect();
                json!({
                    "indexSha256": catalog.index_sha256(),
                    "cacheInstanceId": catalog.cache_instance_id(),
                    "checkpointRevision": catalog.checkpoint_revision(),
                    "verifiedAt": catalog.verified_at().to_string(),
                    "expiresAt": catalog.expires_at().to_string(),
                    "entries": entries,
                })
            }
            Err(error) => json!({ "error": error.to_string() }),
        };
        println!(
            "{}",
            json!({
                "revision": policy.revision(),
                "rootVersion": policy.root_version(),
                "rootSha256": policy.root_sha256(),
                "cacheInstanceId": policy.cache_instance_id(),
                "checkpointRevision": policy.checkpoint_revision(),
                "previousCacheInstanceId": before.cache_instance_id(),
                "previousCheckpointRevision": before.checkpoint_revision(),
                "revokedSha256": policy.sha256(),
                "catalog": data,
            })
        );
        return Ok(());
    }
    if let Some(operation) = fixture.catalog_operation {
        if fixture.selection.is_some() || (!operation.refresh && !files.is_empty()) {
            return Err("ambiguous catalog fixture operation".into());
        }
        let view = if operation.refresh {
            runtime.block_on(verifier.refresh_catalog(files))?
        } else {
            verifier.catalog_view()
        };
        let updates = verifier
            .catalog_updates(&operation.installed, operation.brave_build.as_deref())
            .ok();
        println!("{}", json!({ "view": view, "updates": updates }));
        return Ok(());
    }
    if let Some(selection) = fixture.selection {
        let package = runtime.block_on(verifier.verify_selected_package(files, &selection))?;
        println!(
            "{}",
            json!({
                "id": package.id(),
                "version": package.version(),
                "sha256": package.sha256(),
                "bytes": package.bytes().len(),
                "activationAuthorized": false
            })
        );
        return Ok(());
    }
    let index = runtime.block_on(verifier.refresh(files))?;
    println!(
        "{}",
        json!({
            "sha256": index.sha256(),
            "bytes": index.bytes().len(),
            "revision": index.revision(),
            "rootVersion": index.root_version(),
            "cacheRevision": index.cache_revision(),
            "revokedSha256": index.revoked_sha256(),
            "activationAuthorized": false
        })
    );
    Ok(())
}

fn sha2_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Offline verifier refused: {error}");
            ExitCode::FAILURE
        }
    }
}
