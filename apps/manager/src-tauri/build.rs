// Each IPC command gets its own permission (allow-<command>), so the capability file
// grants exactly the commands the UI uses and nothing else.
const COMMANDS: &[&str] = &[
    "marketplace_page",
    "marketplace_listing",
    "marketplace_status",
    "marketplace_icon",
    "marketplace_install",
    "store_status",
    "migrate_preview_store",
    "export_diagnostics",
    "import_preview",
    "inspect_bundle",
    "remove_preview",
    "enable_preview",
    "disable_preview",
    "set_safe_mode",
    "check_manager_update",
    "install_manager_update",
    "get_startup",
    "set_startup",
    "launch_startup_brave",
    "set_tray_labels",
    "regular_status",
    "check_runtime_update",
    "set_crash_logging",
    "plan_regular_previews",
    "enable_regular_preview",
    "disable_regular_preview",
    "recover_regular_preview",
    "preview_settings",
    "set_preview_setting",
    "select_preview_image",
    "storage_usage",
    "open_store_folder",
    "plan_cleanup",
    "run_cleanup",
    "export_mod_list",
    "read_mod_list",
    "detect_brave",
    "form_schema_check",
    "form_normalize",
    "get_preferences",
    "set_preferences",
    "reset_preferences",
    "list_projects",
    "create_project",
    "import_project",
    "preview_project",
    "project_document",
    "save_project_document",
    "export_project",
    // Confirmation prompt window only (see capabilities/prompt.json).
    "prompt_ready",
    "prompt_answer",
    // Setup and uninstall window only (see capabilities/installer.json).
    "installer_info",
    "installer_validate",
    "installer_browse",
    "installer_install",
    "installer_uninstall",
    "installer_launch",
];

fn main() {
    regular_assets();
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}

// Internal first-party runtime, supplied only by the trusted manager build.
// No native payload or executable path is ever accepted from a mod bundle.
fn regular_assets() {
    use std::{env, fs, path::PathBuf};
    println!("cargo:rerun-if-env-changed=BMS_REGULAR_RUNTIME_ASSETS");
    println!("cargo:rerun-if-env-changed=BMS_REGULAR_RUNTIME_REVISION");
    println!("cargo:rustc-check-cfg=cfg(native_runtime)");
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("regular_assets.rs");
    let target = |name: &str| env::var(name).unwrap_or_default();
    let files: &[&str] = match (
        target("CARGO_CFG_TARGET_OS").as_str(),
        target("CARGO_CFG_TARGET_ARCH").as_str(),
    ) {
        ("windows", _) => &[
            "runtime.json",
            "bms-regular-host.exe",
            "Brave Stack Tabs Preview.exe",
            "native-module.dll",
        ],
        ("linux", "x86_64") => &["runtime-linux.json", "brave-modworks-adapter.so"],
        _ => &[],
    };
    let supported = env::var_os("CARGO_FEATURE_REGULAR_PROFILE_DEV").is_some() && !files.is_empty();
    if supported {
        // This build can apply mods to Brave, once it has a runtime.
        println!("cargo:rustc-cfg=native_runtime");
    }
    let source = env::var_os("BMS_REGULAR_RUNTIME_ASSETS")
        .filter(|_| supported)
        .map(|root| {
            let root = PathBuf::from(root).canonicalize().expect("runtime asset directory");
            let revision = env::var("BMS_REGULAR_RUNTIME_REVISION")
                .ok()
                .map(|raw| raw.trim().parse::<u32>().expect("invalid BMS_REGULAR_RUNTIME_REVISION"))
                .unwrap_or(0);
            let include = |name: &&str| {
                let path = root.join(name);
                assert!(path.is_file(), "missing first-party runtime asset");
                println!("cargo:rerun-if-changed={}", path.display());
                format!("include_bytes!({path:?})")
            };
            let manifest = include(&files[0]);
            let files: Vec<_> = files[1..].iter().map(include).collect();
            format!("static EMBEDDED: Option<Embedded> = Some(Embedded {{ revision: {revision}, manifest: {manifest}, files: [{}] }});", files.join(", "))
        })
        .unwrap_or_else(|| "static EMBEDDED: Option<Embedded> = None;".into());
    fs::write(output, source).expect("generate embedded runtime source");
}
