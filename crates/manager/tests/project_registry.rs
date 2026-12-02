use bms_manager::{project_registry::ProjectRegistry, PreviewManager};
use bms_sdk::{
    pack_directory,
    project_document::{read_document, save_document, ProjectDocument},
    write_package,
};
use serde_json::json;
use std::fs;

#[test]
fn reopen_keeps_native_selections_and_reports_missing_folders() {
    let system = tempfile::tempdir().unwrap();
    let store_dir = system.path().join("registry");
    let project = system.path().join("project");
    fs::create_dir(&store_dir).unwrap();
    fs::create_dir(&project).unwrap();
    let mut registry = ProjectRegistry::initialize(&store_dir).unwrap();
    assert_eq!(registry.add(&project).unwrap(), 0);
    assert_eq!(registry.add(&project).unwrap(), 0);
    assert!(ProjectRegistry::open(&store_dir).is_err());
    drop(registry);

    let registry = ProjectRegistry::open(&store_dir).unwrap();
    assert_eq!(
        registry.folders().unwrap(),
        [fs::canonicalize(&project).unwrap()]
    );
    assert!(registry.folder(1).is_err());
    fs::remove_dir(&project).unwrap();
    assert_eq!(registry.folders().unwrap().len(), 1);
    assert!(registry.folder(0).is_err());
}

#[test]
fn registry_refuses_a_damaged_snapshot() {
    let system = tempfile::tempdir().unwrap();
    let store_dir = system.path().join("registry");
    fs::create_dir(&store_dir).unwrap();
    let registry = ProjectRegistry::initialize(&store_dir).unwrap();
    fs::write(store_dir.join("projects.json"), "{}").unwrap();
    assert!(registry.folders().is_err());
    drop(registry);
    assert!(ProjectRegistry::open(&store_dir).is_err());
}

#[test]
fn studio_edits_export_and_preview_the_same_grouped_settings() {
    let system = tempfile::tempdir().unwrap();
    let registry_dir = system.path().join("registry");
    let project_dir = system.path().join("project");
    let preview_dir = system.path().join("previews");
    fs::create_dir(&registry_dir).unwrap();
    let mut registry = ProjectRegistry::initialize(&registry_dir).unwrap();
    fs::create_dir(&project_dir).unwrap();
    for (name, bytes) in [
        (
            "manifest.json",
            include_bytes!("../../../sdk/examples/compact-layout/manifest.json").as_slice(),
        ),
        (
            "layout.json",
            include_bytes!("../../../sdk/examples/compact-layout/layout.json").as_slice(),
        ),
        (
            "settings.schema.json",
            include_bytes!("../../../sdk/examples/compact-layout/settings.schema.json").as_slice(),
        ),
    ] {
        fs::write(project_dir.join(name), bytes).unwrap();
    }
    let index = registry.add(&project_dir).unwrap();
    drop(registry);
    let registry = ProjectRegistry::open(&registry_dir).unwrap();
    let project = registry.folder(index).unwrap();

    let document = read_document(project, ProjectDocument::Settings).unwrap();
    let mut schema: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../sdk/docs/mod-settings/examples/quiet-new-tab.settings.schema.json"
    ))
    .unwrap();
    schema["schemaVersion"] = json!(2);
    save_document(
        project,
        ProjectDocument::Settings,
        &document.revision,
        &schema.to_string(),
    )
    .unwrap();

    let bundle = pack_directory(project).unwrap();
    let export = system.path().join("studio-preview.bmsdev");
    write_package(project, &export).unwrap();
    assert_eq!(fs::read(export).unwrap(), bundle);

    fs::create_dir(&preview_dir).unwrap();
    let mut manager = PreviewManager::initialize(&preview_dir).unwrap();
    let entry = manager.import_preview(&bundle).unwrap();
    manager
        .configure_form_setting(
            &entry.id,
            &entry.sha256,
            manager.revision(),
            "clockSize",
            &json!(88),
        )
        .unwrap();
    drop(manager);

    let manager = PreviewManager::open(&preview_dir).unwrap();
    let saved = manager
        .configured_form_settings(&entry.id, &entry.sha256)
        .unwrap()
        .unwrap();
    assert_eq!(saved.schema["schemaVersion"], 2);
    assert_eq!(saved.overrides["clockSize"], json!(88.0));
}
