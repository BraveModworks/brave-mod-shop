use bms_manager::{PreviewEntry, PreviewManager, ProfileContext, ProfileKey};
use bms_sdk::{load_directory, pack_directory, SettingValue};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../sdk/examples")
        .join(name)
}

fn profile(value: u8) -> ProfileContext {
    ProfileContext::Regular(ProfileKey::new([value; 16]).unwrap())
}

fn enroll(manager: &mut PreviewManager, contexts: &[ProfileContext]) {
    for context in contexts {
        manager
            .register_profile(*context, manager.revision())
            .unwrap();
    }
}

fn gap(manager: &mut PreviewManager, scope: ProfileContext, entry: &PreviewEntry) -> SettingValue {
    manager
        .profile_settings(scope)
        .unwrap()
        .resolved_mock(&entry.id, &entry.sha256)
        .unwrap()
        .setting(&entry.id, "gap")
        .unwrap()
}

fn set_gap(manager: &mut PreviewManager, scope: ProfileContext, entry: &PreviewEntry, value: i32) {
    let rev = manager.revision();
    manager
        .profile_settings(scope)
        .unwrap()
        .configure_setting(
            &entry.id,
            &entry.sha256,
            rev,
            "gap",
            SettingValue::Integer(value),
        )
        .unwrap();
}

fn set_palette(
    manager: &mut PreviewManager,
    scope: ProfileContext,
    entry: &PreviewEntry,
    value: &str,
) {
    let rev = manager.revision();
    manager
        .profile_settings(scope)
        .unwrap()
        .configure_form_setting(&entry.id, &entry.sha256, rev, "palette", &json!(value))
        .unwrap();
}

fn palette(
    manager: &mut PreviewManager,
    scope: ProfileContext,
    entry: &PreviewEntry,
) -> Option<bms_sdk::theme::ThemePolicy> {
    manager
        .profile_settings(scope)
        .unwrap()
        .resolved_mock(&entry.id, &entry.sha256)
        .unwrap()
        .theme(false, false)
}

#[test]
fn scalar_and_grouped_values_are_isolated_and_restore_across_reopen() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = PreviewManager::initialize(root.path()).unwrap();
    let scalar = manager
        .import_preview(&pack_directory(&example("compact-layout")).unwrap())
        .unwrap();
    let theme = manager
        .import_preview(&pack_directory(&example("theme-presets")).unwrap())
        .unwrap();
    let package = load_directory(&example("theme-presets")).unwrap();
    let palettes = package.theme_presets().unwrap();
    let (a, b, c) = (profile(10), profile(20), profile(30));
    enroll(&mut manager, &[a, b, c]);
    // The existing global namespace is preserved, never inherited.
    manager
        .configure_setting(
            &scalar.id,
            &scalar.sha256,
            manager.revision(),
            "gap",
            SettingValue::Integer(3),
        )
        .unwrap();
    manager
        .configure_form_setting(
            &theme.id,
            &theme.sha256,
            manager.revision(),
            "palette",
            &json!("Paper"),
        )
        .unwrap();
    assert_eq!(gap(&mut manager, a, &scalar), SettingValue::Integer(2));
    assert_eq!(
        palette(&mut manager, a, &theme),
        palettes.palette("Midnight")
    );
    set_gap(&mut manager, a, &scalar, 4);
    set_gap(&mut manager, b, &scalar, 6);
    set_palette(&mut manager, a, &theme, "Nord");
    set_palette(&mut manager, b, &theme, "Paper");
    assert!(manager.active_preview().is_none());
    assert!(!manager.activation_authorized());
    drop(manager);
    let mut manager = PreviewManager::open(root.path()).unwrap();
    for (id, expected) in [(a, 4), (b, 6), (c, 2)] {
        assert_eq!(
            gap(&mut manager, id, &scalar),
            SettingValue::Integer(expected)
        );
    }
    for (id, expected) in [(a, "Nord"), (b, "Paper"), (c, "Midnight")] {
        assert_eq!(
            palette(&mut manager, id, &theme),
            palettes.palette(expected)
        );
        let mock = manager
            .profile_settings(id)
            .unwrap()
            .resolved_mock(&theme.id, &theme.sha256)
            .unwrap();
        assert!(mock.theme(true, false).is_none());
        assert!(mock.theme(false, true).is_none());
    }
    assert_eq!(
        manager
            .configured_setting(&scalar.id, &scalar.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(3)
    );
    assert_eq!(
        manager.configured_theme(&theme.id, &theme.sha256).unwrap(),
        palettes.palette("Paper")
    );
    let rev = manager.revision();
    manager
        .profile_settings(a)
        .unwrap()
        .reset_configured_form_setting(&theme.id, &theme.sha256, rev, "palette")
        .unwrap();
    assert_eq!(
        palette(&mut manager, a, &theme),
        palettes.palette("Midnight")
    );
    assert_eq!(palette(&mut manager, b, &theme), palettes.palette("Paper"));
    let rev = manager.revision();
    manager.profile_settings(a).unwrap().clear(rev).unwrap();
    assert_eq!(gap(&mut manager, a, &scalar), SettingValue::Integer(2));
    assert_eq!(gap(&mut manager, b, &scalar), SettingValue::Integer(6));
    // A legacy reset is not a profile reset.
    manager
        .reset_configured_settings(&scalar.id, &scalar.sha256, manager.revision())
        .unwrap();
    assert_eq!(gap(&mut manager, b, &scalar), SettingValue::Integer(6));
    assert_eq!(
        manager
            .configured_setting(&scalar.id, &scalar.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(2)
    );
}

#[test]
fn generic_policy_presets_resolve_only_the_enrolled_profile_after_reopen() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = PreviewManager::initialize(root.path()).unwrap();
    let (a, b) = (profile(1), profile(2));
    enroll(&mut manager, &[a, b]);
    let mut entries = Vec::new();
    for (folder, choice) in [
        ("toolbar-presets", "Spacious"),
        ("sidebar-presets", "Navigation"),
        ("chooser-presets", "Clipboard images"),
        ("command-presets", "Zoom"),
    ] {
        let entry = manager
            .import_preview(&pack_directory(&example(folder)).unwrap())
            .unwrap();
        let default = manager
            .configured_host_policy(&entry.id, &entry.sha256)
            .unwrap();
        let revision = manager.revision();
        let mut scoped = manager.profile_settings(a).unwrap();
        scoped
            .configure_form_setting(&entry.id, &entry.sha256, revision, "mode", &json!(choice))
            .unwrap();
        let selected = scoped
            .resolved_mock(&entry.id, &entry.sha256)
            .unwrap()
            .preview_policy(false, false);
        assert_ne!(default, selected);
        assert!(selected.is_some());
        entries.push((entry, default, selected));
    }
    drop(manager);
    let mut manager = PreviewManager::open(root.path()).unwrap();
    for (entry, default, selected) in entries {
        for (scope, expected) in [(a, selected), (b, default.clone())] {
            let mock = manager
                .profile_settings(scope)
                .unwrap()
                .resolved_mock(&entry.id, &entry.sha256)
                .unwrap();
            assert_eq!(mock.preview_policy(false, false), expected);
            assert!(mock.preview_policy(true, false).is_none());
        }
        assert_eq!(
            manager
                .configured_host_policy(&entry.id, &entry.sha256)
                .unwrap(),
            default
        );
    }
    assert!(manager.active_preview().is_none());
    assert!(!manager.activation_authorized());
}

#[test]
fn edits_are_revision_digest_and_schema_bound_and_retire_active_preview() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = PreviewManager::initialize(root.path()).unwrap();
    let entry = manager
        .import_preview(&pack_directory(&example("theme-presets")).unwrap())
        .unwrap();
    let (a, b) = (profile(1), profile(2));
    enroll(&mut manager, &[a, b]);
    let old = manager.revision();
    manager.enable_preview(&entry.id, &entry.sha256).unwrap();
    let mut settings = manager.profile_settings(a).unwrap();
    assert!(settings
        .configure_form_setting(&entry.id, "wrong", old, "palette", &json!("Nord"))
        .is_err());
    assert!(settings
        .configure_form_setting(&entry.id, &entry.sha256, old, "palette", &json!("unknown"))
        .is_err());
    assert!(settings
        .configure_form_setting(&entry.id, &entry.sha256, old, "palette", &json!(false))
        .is_err());
    assert_eq!(manager.active_preview(), Some(entry.id.as_str()));
    set_palette(&mut manager, a, &entry, "Nord");
    assert!(manager.active_preview().is_none());
    let mut settings = manager.profile_settings(b).unwrap();
    assert!(settings
        .configure_form_setting(&entry.id, &entry.sha256, old, "palette", &json!("Paper"))
        .is_err());
    assert!(settings.clear(old).is_err());
    assert!(settings
        .configured_form_settings(&entry.id, &entry.sha256)
        .unwrap()
        .unwrap()
        .overrides
        .is_empty());
    let revision = manager.revision();
    set_palette(&mut manager, a, &entry, "Nord");
    assert_eq!(manager.revision(), revision);
    manager.set_safe_mode(true).unwrap();
    assert!(manager.enable_preview(&entry.id, &entry.sha256).is_err());
    assert!(!manager.activation_authorized());
}

#[test]
fn update_and_removal_discard_only_the_affected_bundle_across_scopes() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = PreviewManager::initialize(root.path()).unwrap();
    let old = manager
        .import_preview(&pack_directory(&example("compact-layout")).unwrap())
        .unwrap();
    let theme = manager
        .import_preview(&pack_directory(&example("theme-presets")).unwrap())
        .unwrap();
    let (a, b) = (profile(1), profile(2));
    enroll(&mut manager, &[a, b]);
    for id in [a, b] {
        set_gap(&mut manager, id, &old, 5);
        set_palette(&mut manager, id, &theme, "Nord");
    }
    let source = tempfile::tempdir().unwrap();
    for name in ["manifest.json", "layout.json", "settings.schema.json"] {
        fs::copy(
            example("compact-layout").join(name),
            source.path().join(name),
        )
        .unwrap();
    }
    let manifest = source.path().join("manifest.json");
    let mut document: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    document["version"] = json!("0.1.1");
    fs::write(manifest, serde_json::to_vec(&document).unwrap()).unwrap();
    let updated = manager
        .import_preview(&pack_directory(source.path()).unwrap())
        .unwrap();
    let palettes = load_directory(&example("theme-presets")).unwrap();
    for id in [a, b] {
        assert_eq!(gap(&mut manager, id, &updated), SettingValue::Integer(2));
        assert!(manager
            .profile_settings(id)
            .unwrap()
            .resolved_mock(&old.id, &old.sha256)
            .is_err());
        assert_eq!(
            palette(&mut manager, id, &theme),
            palettes.theme_presets().unwrap().palette("Nord")
        );
    }
    manager.remove_preview(&theme.id).unwrap();
    let theme = manager
        .import_preview(&pack_directory(&example("theme-presets")).unwrap())
        .unwrap();
    for id in [a, b] {
        assert_eq!(
            palette(&mut manager, id, &theme),
            palettes.theme_presets().unwrap().palette("Midnight")
        );
    }
}
