// Each IPC command gets its own permission (allow-<command>), so the capability file
// grants exactly the commands the UI uses and nothing else.
const COMMANDS: &[&str] = &[
    "marketplace_page",
    "marketplace_listing",
    "marketplace_status",
    "store_status",
    "migrate_preview_store",
    "export_diagnostics",
    "import_preview",
    "inspect_bundle",
    "remove_preview",
    "enable_preview",
    "disable_preview",
    "set_safe_mode",
    "preview_settings",
    "set_preview_setting",
    "select_preview_image",
    "storage_usage",
    "open_store_folder",
    "plan_cleanup",
    "run_cleanup",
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
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
