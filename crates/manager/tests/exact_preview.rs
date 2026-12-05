use bms_manager::PreviewManager;
use bms_sdk::pack_directory;
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("exact-preview-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn exact_disabled_bytes_are_revalidated_without_granting_activation() {
    let fixture = Fixture::new();
    let mut store = PreviewManager::initialize(&fixture.0).unwrap();
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sdk/examples/compact-layout");
    let bytes = pack_directory(&source).unwrap();
    let entry = store.import_preview(&bytes).unwrap();
    let read = |store: &PreviewManager| store.read_exact_disabled_preview(&entry.id, &entry.sha256);
    assert_eq!(read(&store).unwrap(), bytes);
    assert!(store
        .read_exact_disabled_preview(&entry.id, &"a".repeat(64))
        .is_err());
    assert!(store
        .read_exact_disabled_preview("org.example.missing", &entry.sha256)
        .is_err());
    assert!(!store.activation_authorized());
    store.enable_preview(&entry.id, &entry.sha256).unwrap();
    assert!(read(&store).is_err());
    store.disable_preview();
    store.set_safe_mode(true).unwrap();
    assert!(read(&store).is_err());
    store.set_safe_mode(false).unwrap();
    assert_eq!(read(&store).unwrap(), bytes);
    store.remove_preview(&entry.id).unwrap();
    assert!(read(&store).is_err());
    assert_eq!(store.preview_floor(&entry.id), Some(&entry));
    store.import_preview(&bytes).unwrap();
    let object = fixture
        .0
        .join("objects")
        .join(format!("{}.bmsdev", entry.sha256));
    fs::write(object, b"tampered").unwrap();
    assert!(read(&store).is_err());
    assert!(store.active_preview().is_none());
}
