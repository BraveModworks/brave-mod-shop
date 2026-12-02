use bms_manager::{PreviewManager, ProfileContext, ProfileKey};
use bms_sdk::{form_settings::image_reference_digest, pack_directory};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use serde_json::{json, Value};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

struct Fixture {
    _root: TempDir,
    store: PathBuf,
    bundle: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let source = root.path().join("source");
        let store = root.path().join("store");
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
        fs::write(source.join("settings.schema.json"), serde_json::to_vec(&json!({
            "schemaVersion": 2,
            "groups": [{"label":"Appearance","fields":[
                {"key":"enabled","type":"boolean","label":"Enabled","default":true},
                {"key":"hero","type":"image","label":"Image","default":null,"maxMb":1,"showIf":"enabled"},
                {"key":"icon","type":"image","label":"Icon","default":null},
                {"key":"note","type":"text","label":"Note","max":100,"default":""}
            ]}]
        })).unwrap()).unwrap();
        let bundle = pack_directory(&source).unwrap();
        Self {
            _root: root,
            store,
            bundle,
        }
    }

    fn images(&self) -> Vec<PathBuf> {
        fs::read_dir(self.store.join("images"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    }
}

fn raster(format: ImageFormat, width: u32, height: u32) -> Vec<u8> {
    let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb([12, 34, 56])));
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

fn assert_static_png(path: &Path) {
    let bytes = fs::read(path).unwrap();
    assert_eq!(image::guess_format(&bytes).unwrap(), ImageFormat::Png);
    let decoded = image::load_from_memory(&bytes).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (4, 3));
    assert!(!bytes.windows(15).any(|w| w == b"synthetic-extra"));
}

#[test]
fn import_restart_scope_reset_and_reviewed_cleanup() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle).unwrap();
    let (id, sha) = (&entry.id, &entry.sha256);
    let mut png = raster(ImageFormat::Png, 4, 3);
    png.extend_from_slice(b"synthetic-extra");
    let revision = manager.revision();
    assert_eq!(
        manager.form_image_limit(id, sha, revision, "hero").unwrap(),
        1024 * 1024
    );
    manager
        .configure_form_image(id, sha, revision, "hero", &png)
        .unwrap();
    let saved = manager.configured_form_settings(id, sha).unwrap().unwrap();
    let reference = saved.overrides["hero"].clone();
    assert!(image_reference_digest(&reference).is_some());
    assert!(manager
        .configure_form_setting(id, sha, saved.revision, "icon", &reference)
        .is_err());
    assert!(manager
        .configure_form_image(id, sha, revision, "icon", &png)
        .is_err());
    manager
        .configure_form_image(id, sha, saved.revision, "icon", &png)
        .unwrap();
    let files = f.images();
    assert_eq!(files.len(), 2);
    for path in &files {
        assert_static_png(path);
    }
    assert!(!manager.activation_authorized());
    drop(manager);

    let mut manager = PreviewManager::open(&f.store).unwrap();
    let saved = manager.configured_form_settings(id, sha).unwrap().unwrap();
    assert_eq!(saved.overrides["hero"], reference);
    assert_eq!(saved.overrides["icon"], reference);
    assert_eq!(manager.plan_cleanup().unwrap().unused_image_count(), 0);
    manager
        .reset_configured_form_setting(id, sha, saved.revision, "hero")
        .unwrap();
    let plan = manager.plan_cleanup().unwrap();
    assert_eq!(plan.unused_image_count(), 1);
    let revision = manager.revision();
    manager
        .configure_form_setting(id, sha, revision, "note", &json!("updated"))
        .unwrap();
    assert!(manager.cleanup(&plan).is_err());
    let plan = manager.plan_cleanup().unwrap();
    let report = manager.cleanup(&plan).unwrap();
    assert!(report.complete);
    assert_eq!(report.removed_images, 1);
    assert_eq!(f.images().len(), 1);
    manager.remove_preview(id).unwrap();
    let plan = manager.plan_cleanup().unwrap();
    assert_eq!(plan.unused_image_count(), 1);
    assert_eq!(plan.objects().len(), 1);
    let report = manager.cleanup(&plan).unwrap();
    assert_eq!(report.removed_images, 1);
    assert_eq!(report.removed_objects, 1);
    assert!(f.images().is_empty());
}

#[test]
fn invalid_source_dependency_and_wrong_target_are_refused() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle).unwrap();
    let (id, sha) = (&entry.id, &entry.sha256);
    let rev = manager.revision();
    let png = raster(ImageFormat::Png, 4, 3);
    for source in [
        b"<svg/>".to_vec(),
        b"\x89PNG\r\n\x1a\n".to_vec(),
        vec![0; 1024 * 1024 + 1],
        raster(ImageFormat::Png, 4097, 1),
    ] {
        assert!(manager
            .configure_form_image(id, sha, rev, "hero", &source)
            .is_err());
        assert_eq!(manager.revision(), rev);
    }
    assert!(manager
        .configure_form_image(id, sha, rev, "note", &png)
        .is_err());
    assert!(manager
        .configure_form_image(id, "other-digest", rev, "hero", &png)
        .is_err());
    manager
        .configure_form_setting(id, sha, rev, "enabled", &json!(false))
        .unwrap();
    let rev = manager.revision();
    assert!(manager
        .configure_form_image(id, sha, rev, "hero", &png)
        .is_err());
    assert!(!f.store.join("images").exists());
}

#[test]
fn jpeg_webp_and_corruption_detection() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle).unwrap();
    let (id, sha) = (&entry.id, &entry.sha256);
    for format in [ImageFormat::Jpeg, ImageFormat::WebP] {
        let rev = manager.revision();
        manager
            .configure_form_image(id, sha, rev, "hero", &raster(format, 4, 3))
            .unwrap();
    }
    let plan = manager.plan_cleanup().unwrap();
    manager.cleanup(&plan).unwrap();
    let files = f.images();
    assert_eq!(files.len(), 1);
    assert_static_png(&files[0]);
    drop(manager);
    fs::write(&files[0], b"corrupt").unwrap();
    assert!(PreviewManager::open(&f.store).is_err());
}

#[test]
fn webp_validates_still_frames_before_normalization() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle).unwrap();
    let (id, sha) = (&entry.id, &entry.sha256);
    let revision = manager.revision();
    for source in [
        include_bytes!("fixtures/wide-lossy.webp").as_slice(),
        include_bytes!("fixtures/animated.webp").as_slice(),
    ] {
        assert!(manager
            .configure_form_image(id, sha, revision, "hero", source)
            .is_err());
        assert_eq!(manager.revision(), revision);
    }
    assert!(!f.store.join("images").exists());
    manager
        .configure_form_image(
            id,
            sha,
            revision,
            "hero",
            include_bytes!("fixtures/still-lossy.webp"),
        )
        .unwrap();
    let image = fs::read(&f.images()[0]).unwrap();
    let pixels = image::load_from_memory(&image).unwrap().to_rgba8();
    assert_eq!(pixels.dimensions(), (4, 3));
    assert_eq!(pixels.get_pixel(0, 0).0[3], 100);
}

#[test]
fn local_image_and_profile_values_stay_isolated() {
    let f = Fixture::new();
    let mut manager = PreviewManager::initialize(&f.store).unwrap();
    let entry = manager.import_preview(&f.bundle).unwrap();
    let (id, sha) = (&entry.id, &entry.sha256);
    let profile = ProfileContext::Regular(ProfileKey::new([1; 16]).unwrap());
    manager
        .register_profile(profile, manager.revision())
        .unwrap();
    manager
        .configure_form_image(
            id,
            sha,
            manager.revision(),
            "hero",
            &raster(ImageFormat::Png, 4, 3),
        )
        .unwrap();
    let unscoped = manager.configured_form_settings(id, sha).unwrap().unwrap();
    let reference = &unscoped.overrides["hero"];
    let mut scoped = manager.profile_settings(profile).unwrap();
    assert!(scoped
        .configure_form_setting(id, sha, scoped.revision(), "hero", reference)
        .is_err());
    scoped
        .configure_form_setting(id, sha, scoped.revision(), "note", &json!("profile"))
        .unwrap();
    drop(manager);

    let mut manager = PreviewManager::open(&f.store).unwrap();
    let scoped = manager
        .profile_settings(profile)
        .unwrap()
        .configured_form_settings(id, sha)
        .unwrap()
        .unwrap();
    assert_eq!(scoped.overrides.len(), 1);
    assert_eq!(scoped.overrides["note"], "profile");
    let unscoped = manager.configured_form_settings(id, sha).unwrap().unwrap();
    assert_eq!(unscoped.overrides.len(), 1);
    assert_eq!(&unscoped.overrides["hero"], reference);
    assert_eq!(manager.plan_cleanup().unwrap().unused_image_count(), 0);
}
