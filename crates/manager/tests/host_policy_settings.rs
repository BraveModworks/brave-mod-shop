use bms_manager::PreviewManager;
use bms_sdk::{form_settings::FontInventory, pack_directory};
use serde_json::{json, Value};
use std::{fs, path::PathBuf};

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    store: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "manager-host-settings-{label}-{}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        let source = root.join("source");
        let store = root.join("store");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&store).unwrap();
        let mut manifest: Value = serde_json::from_slice(include_bytes!(
            "../../../sdk/examples/file-chooser/manifest.json"
        ))
        .unwrap();
        manifest["capabilities"] = json!(["ui.file-chooser", "settings.local"]);
        manifest["settingsSchema"] = json!("settings.schema.json");
        fs::write(
            source.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(
            source.join("file-chooser.json"),
            include_bytes!("../../../sdk/examples/file-chooser/file-chooser.json"),
        )
        .unwrap();
        let mut settings: Value = serde_json::from_slice(include_bytes!(
            "../../../sdk/docs/mod-settings/examples/file-chooser.settings.schema.json"
        ))
        .unwrap();
        settings["groups"][0]["fields"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "key": "css", "type": "textarea", "label": "Style",
                "code": "css", "max": 200, "default": ""
            }));
        settings["groups"][0]["fields"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "key": "font", "type": "select", "label": "Font",
                "source": "fonts", "default": "Inter"
            }));
        fs::write(
            source.join("settings.schema.json"),
            serde_json::to_vec(&settings).unwrap(),
        )
        .unwrap();
        Self {
            root,
            source,
            store,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // This test owns its unique, synthetic fixture and preview store.
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn host_policy_settings_survive_restart_without_granting_activation() {
    let f = Fixture::new("css");
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager
        .import_preview(&pack_directory(&f.source).unwrap())
        .unwrap();
    let (id, sha) = (&entry.id, &entry.sha256);
    let before = manager.configured_form_settings(id, sha).unwrap().unwrap();
    assert!(before.overrides.is_empty());
    manager
        .configure_form_setting(id, sha, before.revision, "theme", &json!("paper"))
        .unwrap();
    let css = json!("color: #123456; font-size: 14px;");
    let revision = manager.revision();
    manager
        .configure_form_setting(id, sha, revision, "css", &css)
        .unwrap();
    let revision = manager.revision();
    assert!(manager
        .configure_form_setting(id, sha, revision, "css", &json!("color: url(x)"))
        .is_err());
    assert!(manager
        .configure_form_setting(id, sha, revision, "theme", &json!("unknown"))
        .is_err());
    assert!(manager
        .configure_form_setting(id, sha, before.revision, "theme", &json!("neon"))
        .is_err());
    assert_eq!(manager.revision(), revision);
    assert!(!manager.activation_authorized());
    drop(manager);

    let mut manager = PreviewManager::open(&f.store).unwrap();
    let saved = manager.configured_form_settings(id, sha).unwrap().unwrap();
    assert_eq!(saved.overrides["theme"], json!("paper"));
    assert_eq!(saved.overrides["css"], css);
    assert_eq!(saved.revision, revision);
    assert!(manager
        .configured_form_settings(id, "other-digest")
        .is_err());
    manager
        .reset_configured_form_setting(id, sha, revision, "theme")
        .unwrap();
    let revision = manager.revision();
    manager
        .reset_configured_form_setting(id, sha, revision, "css")
        .unwrap();
    assert!(manager
        .configured_form_settings(id, sha)
        .unwrap()
        .unwrap()
        .overrides
        .is_empty());
    assert!(!manager.activation_authorized());
    assert_eq!(manager.active_preview(), None);
}

#[test]
fn host_font_selection_is_inventory_and_revision_bound() {
    let f = Fixture::new("font");
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager
        .import_preview(&pack_directory(&f.source).unwrap())
        .unwrap();
    let (id, sha) = (&entry.id, &entry.sha256);
    let fonts = FontInventory::from_host(["Example Sans".to_owned()]);
    let value = json!("Example Sans");
    let rev = manager.revision();
    assert!(manager
        .configure_form_setting(id, sha, rev, "font", &value)
        .is_err());
    assert!(manager
        .configure_form_font(id, sha, rev, "font", &json!("Unknown"), &fonts)
        .is_err());
    assert!(manager
        .configure_form_font(id, sha, rev, "theme", &json!("paper"), &fonts)
        .is_err());
    assert!(manager
        .configure_form_font(id, "other-digest", rev, "font", &value, &fonts)
        .is_err());
    manager
        .configure_form_font(id, sha, rev, "font", &value, &fonts)
        .unwrap();
    let current = manager.revision();
    assert!(manager
        .configure_form_font(id, sha, rev, "font", &json!("Inter"), &fonts)
        .is_err());
    assert!(!manager.activation_authorized());
    drop(manager);

    let mut reopened = PreviewManager::open(&f.store).unwrap();
    let saved = reopened.configured_form_settings(id, sha).unwrap().unwrap();
    assert_eq!(saved.overrides["font"], value);
    assert_eq!(saved.revision, current);
    assert!(!reopened.activation_authorized());
    reopened
        .reset_configured_form_setting(id, sha, current, "font")
        .unwrap();
    assert!(reopened
        .configured_form_settings(id, sha)
        .unwrap()
        .unwrap()
        .overrides
        .is_empty());
}

#[test]
fn profile_fonts_and_css_require_validation_and_do_not_cross_scopes() {
    use bms_manager::{ProfileContext, ProfileKey};

    let f = Fixture::new("profile-resources");
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager
        .import_preview(&pack_directory(&f.source).unwrap())
        .unwrap();
    let (id, sha) = (&entry.id, &entry.sha256);
    let a = ProfileContext::Regular(ProfileKey::new([1; 16]).unwrap());
    let b = ProfileContext::Regular(ProfileKey::new([2; 16]).unwrap());
    for context in [a, b] {
        manager
            .register_profile(context, manager.revision())
            .unwrap();
    }
    let fonts = FontInventory::from_host(["Example Sans".to_owned(), "Example Serif".to_owned()]);
    for (context, font, css) in [
        (a, json!("Example Sans"), json!("color: #123456;")),
        (b, json!("Example Serif"), json!("font-size: 18px;")),
    ] {
        let mut scoped = manager.profile_settings(context).unwrap();
        let rev = scoped.revision();
        assert!(scoped
            .configure_form_setting(id, sha, rev, "font", &font)
            .is_err());
        assert!(scoped
            .configure_form_font(id, sha, rev, "font", &json!("Missing"), &fonts)
            .is_err());
        assert!(scoped
            .configure_form_setting(id, sha, rev, "css", &json!("color: url(x)"))
            .is_err());
        scoped
            .configure_form_font(id, sha, rev, "font", &font, &fonts)
            .unwrap();
        scoped
            .configure_form_setting(id, sha, scoped.revision(), "css", &css)
            .unwrap();
    }
    assert!(manager
        .configured_form_settings(id, sha)
        .unwrap()
        .unwrap()
        .overrides
        .is_empty());
    drop(manager);
    let mut manager = PreviewManager::open(&f.store).unwrap();
    for (context, font, css) in [
        (a, json!("Example Sans"), json!("color: #123456;")),
        (b, json!("Example Serif"), json!("font-size: 18px;")),
    ] {
        let scoped = manager.profile_settings(context).unwrap();
        let form = scoped.configured_form_settings(id, sha).unwrap().unwrap();
        assert_eq!(form.overrides["font"], font);
        assert_eq!(form.overrides["css"], css);
    }
    let mut scoped = manager.profile_settings(a).unwrap();
    scoped.clear(scoped.revision()).unwrap();
    assert!(scoped
        .configured_form_settings(id, sha)
        .unwrap()
        .unwrap()
        .overrides
        .is_empty());
    let mut scoped = manager.profile_settings(b).unwrap();
    assert_eq!(
        scoped
            .configured_form_settings(id, sha)
            .unwrap()
            .unwrap()
            .overrides["font"],
        json!("Example Serif")
    );
    scoped
        .reset_configured_form_setting(id, sha, scoped.revision(), "font")
        .unwrap();
    assert_eq!(
        scoped
            .configured_form_settings(id, sha)
            .unwrap()
            .unwrap()
            .overrides["css"],
        json!("font-size: 18px;")
    );
    assert!(!manager.activation_authorized());
}
