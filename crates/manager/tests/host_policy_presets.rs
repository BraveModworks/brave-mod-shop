use bms_manager::PreviewManager;
use bms_sdk::{load_directory, pack_directory, MockHost};
use serde_json::json;
use std::path::Path;

#[test]
fn saved_author_choices_remain_isolated_across_mods_and_restart() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = PreviewManager::initialize(root.path()).unwrap();
    let mut entries = Vec::new();
    for (folder, choice) in [
        ("toolbar-presets", "Spacious"),
        ("sidebar-presets", "Navigation"),
        ("chooser-presets", "Clipboard images"),
        ("command-presets", "Zoom"),
    ] {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../sdk/examples")
            .join(folder);
        let entry = manager
            .import_preview(&pack_directory(&source).unwrap())
            .unwrap();
        manager
            .configure_form_setting(
                &entry.id,
                &entry.sha256,
                manager.revision(),
                "mode",
                &json!(choice),
            )
            .unwrap();
        let package = load_directory(&source).unwrap();
        let mut expected = MockHost::default();
        expected.enable(package.clone()).unwrap();
        let default = expected.preview_policy(false, false).unwrap();
        expected
            .edit_form_setting(package.id(), "mode", Some(&json!(choice)))
            .unwrap();
        let selected = expected.preview_policy(false, false).unwrap();
        assert_ne!(default, selected);
        assert_eq!(
            manager
                .configured_host_policy(&entry.id, &entry.sha256)
                .unwrap(),
            Some(selected.clone())
        );
        entries.push((entry, choice, default, selected));
    }
    drop(manager);
    let mut manager = PreviewManager::open(root.path()).unwrap();
    for (entry, choice, _, selected) in &entries {
        let saved = manager
            .configured_form_settings(&entry.id, &entry.sha256)
            .unwrap()
            .unwrap();
        assert_eq!(saved.overrides.get("mode"), Some(&json!(choice)));
        assert_eq!(
            manager
                .configured_host_policy(&entry.id, &entry.sha256)
                .unwrap()
                .as_ref(),
            Some(selected)
        );
        assert!(manager.preview_host_policy(false, false).is_none());
        assert!(manager
            .configured_host_policy(&entry.id, "wrong-digest")
            .is_err());
        manager.enable_preview(&entry.id, &entry.sha256).unwrap();
        assert_eq!(
            manager.preview_host_policy(false, false).as_ref(),
            Some(selected)
        );
        assert!(manager.preview_host_policy(true, false).is_none());
        assert!(!manager.activation_authorized());
        manager.disable_preview();
    }
    let (entry, _, default, _) = &entries[0];
    manager
        .reset_configured_form_setting(&entry.id, &entry.sha256, manager.revision(), "mode")
        .unwrap();
    assert!(manager
        .configured_form_settings(&entry.id, &entry.sha256)
        .unwrap()
        .unwrap()
        .overrides
        .is_empty());
    assert_eq!(
        manager
            .configured_host_policy(&entry.id, &entry.sha256)
            .unwrap()
            .as_ref(),
        Some(default)
    );
    for (entry, choice, _, selected) in entries.iter().skip(1) {
        assert_eq!(
            manager
                .configured_host_policy(&entry.id, &entry.sha256)
                .unwrap()
                .as_ref(),
            Some(selected)
        );
        let saved = manager
            .configured_form_settings(&entry.id, &entry.sha256)
            .unwrap()
            .unwrap();
        assert_eq!(saved.overrides.get("mode"), Some(&json!(choice)));
    }
}
