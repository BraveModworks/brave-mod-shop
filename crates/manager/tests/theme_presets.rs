use bms_manager::PreviewManager;
use bms_sdk::{load_directory, pack_directory};
use serde_json::json;
use std::{fs, path::PathBuf};

#[test]
fn saved_palette_is_scoped_to_exact_bundle_and_applies_to_synthetic_preview() {
    let example =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sdk/examples/theme-presets");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("manager-theme-presets-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let package = load_directory(&example).unwrap();
    let presets = package.theme_presets().unwrap();

    let mut manager = PreviewManager::initialize(&root).unwrap();
    let entry = manager
        .import_preview(&pack_directory(&example).unwrap())
        .unwrap();
    let (id, sha) = (&entry.id, &entry.sha256);
    assert_eq!(
        manager.configured_theme(id, sha).unwrap(),
        presets.palette("Midnight")
    );
    let revision = manager.revision();
    manager
        .configure_form_setting(id, sha, revision, "palette", &json!("Nord"))
        .unwrap();
    assert_eq!(
        manager.configured_theme(id, sha).unwrap(),
        presets.palette("Nord")
    );
    assert!(manager.configured_theme(id, "wrong-digest").is_err());
    assert!(manager
        .configure_form_setting(id, sha, revision, "palette", &json!("Paper"))
        .is_err());
    assert!(manager
        .configure_form_setting(id, sha, manager.revision(), "palette", &json!("unknown"))
        .is_err());
    assert_eq!(
        manager.configured_theme(id, sha).unwrap(),
        presets.palette("Nord")
    );
    assert!(manager.preview_theme(false, false).is_none());
    assert!(!manager.activation_authorized());
    drop(manager);

    let mut manager = PreviewManager::open(&root).unwrap();
    assert_eq!(
        manager.configured_theme(id, sha).unwrap(),
        presets.palette("Nord")
    );
    assert!(manager.preview_theme(false, false).is_none());
    manager.enable_preview(id, sha).unwrap();
    assert_eq!(manager.preview_theme(false, false), presets.palette("Nord"));
    assert!(manager.preview_theme(true, false).is_none());
    assert!(manager.preview_theme(false, true).is_none());
    manager
        .reset_configured_form_setting(id, sha, manager.revision(), "palette")
        .unwrap();
    assert!(manager.preview_theme(false, false).is_none());
    assert_eq!(
        manager.configured_theme(id, sha).unwrap(),
        presets.palette("Midnight")
    );
    assert!(!manager.activation_authorized());
    drop(manager);
    fs::remove_dir_all(&root).unwrap();
}
