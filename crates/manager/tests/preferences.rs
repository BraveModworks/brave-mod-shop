use bms_manager::preferences::{
    CheckFrequency, Density, DiscoverSort, Locale, PreferenceStore, Preferences, ReducedMotion,
    ResetGroup, Theme, UpdateMode,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn fixture() -> tempfile::TempDir {
    // Keep test data on the build's selected volume, not the OS temp directory.
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(&root).unwrap();
    tempfile::Builder::new()
        .prefix(&format!(
            "preferences-{}-{}-",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ))
        .tempdir_in(root)
        .unwrap()
}

#[test]
fn persists_all_choices_and_reopens_without_preview_or_profile_state() {
    let dir = fixture();
    let mut store = PreferenceStore::initialize(dir.path()).unwrap();
    let initial = store.snapshot().unwrap();
    assert_eq!(initial.schema_version(), 1);
    assert_eq!(initial.revision, 1);
    assert_eq!(initial.preferences, Preferences::default());

    let mut next = initial.preferences;
    next.appearance.theme = Theme::System;
    next.appearance.density = Density::Comfortable;
    next.appearance.reduced_motion = ReducedMotion::Always;
    next.appearance.collapse_narrow_sidebar = false;
    next.appearance.locale = Locale::Portuguese;
    next.appearance.sidebar_collapsed = Some(true);
    next.appearance.discover_sort = Some(DiscoverSort::Name);
    next.updates.mode = UpdateMode::DownloadThenAsk;
    next.updates.frequency = CheckFrequency::SixHours;
    let saved = store.replace(1, next.clone()).unwrap();
    assert_eq!(saved.revision, 2);
    assert_eq!(saved.preferences, next);
    assert!(PreferenceStore::open(dir.path()).is_err());
    drop(store);
    let reopened = PreferenceStore::open(dir.path()).unwrap();
    assert_eq!(reopened.snapshot().unwrap(), saved);
    let mut files: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(files, ["preferences.json", "writer.lock"]);
}

#[test]
fn opens_existing_v1_checksums_and_adds_desktop_preferences() {
    use sha2::{Digest, Sha256};

    let dir = fixture();
    drop(PreferenceStore::initialize(dir.path()).unwrap());
    let state = concat!(
        r#"{"schemaVersion":1,"revision":4,"preferences":{"appearance":{"theme":"light","#,
        r#""density":"compact","reducedMotion":"system","collapseNarrowSidebar":true,"locale":"en-US"},"#,
        r#""updates":{"mode":"notifyOnly","frequency":"onOpen"}}}"#,
    );
    let checksum = format!("{:x}", Sha256::digest(state.as_bytes()));
    fs::write(
        dir.path().join("preferences.json"),
        format!(r#"{{"state":{state},"sha256":"{checksum}"}}"#),
    )
    .unwrap();

    let mut store = PreferenceStore::open(dir.path()).unwrap();
    let legacy = store.snapshot().unwrap();
    assert_eq!(legacy.revision, 4);
    assert_eq!(legacy.preferences.appearance.theme, Theme::Light);
    assert_eq!(legacy.preferences.appearance.sidebar_collapsed, None);
    assert_eq!(legacy.preferences.appearance.discover_sort, None);

    let mut preferences = legacy.preferences;
    preferences.appearance.sidebar_collapsed = Some(true);
    preferences.appearance.discover_sort = Some(DiscoverSort::Name);
    let saved = store.replace(4, preferences).unwrap();
    drop(store);
    let mut reopened = PreferenceStore::open(dir.path()).unwrap();
    assert_eq!(reopened.snapshot().unwrap(), saved);
    let reset = reopened.reset(saved.revision, ResetGroup::All).unwrap();
    assert_eq!(reset.preferences, Preferences::default());
}

#[test]
fn stale_edits_and_page_resets_never_overwrite_other_groups() {
    let dir = fixture();
    let mut store = PreferenceStore::initialize(dir.path()).unwrap();
    let mut prefs = Preferences::default();
    prefs.appearance.theme = Theme::Light;
    prefs.updates.mode = UpdateMode::Disabled;
    let saved = store.replace(1, prefs.clone()).unwrap();
    let bytes = fs::read(dir.path().join("preferences.json")).unwrap();
    assert_eq!(store.replace(2, prefs.clone()).unwrap(), saved);
    assert!(store.replace(1, Preferences::default()).is_err());
    assert!(store.reset(1, ResetGroup::All).is_err());
    assert_eq!(
        fs::read(dir.path().join("preferences.json")).unwrap(),
        bytes
    );

    let reset = store.reset(2, ResetGroup::Appearance).unwrap();
    assert_eq!(reset.revision, 3);
    assert_eq!(
        reset.preferences.appearance,
        Preferences::default().appearance
    );
    assert_eq!(reset.preferences.updates, prefs.updates);
    let reset = store.reset(3, ResetGroup::Updates).unwrap();
    assert_eq!(reset.revision, 4);
    assert_eq!(reset.preferences, Preferences::default());
    assert_eq!(store.reset(4, ResetGroup::All).unwrap(), reset);
}

#[test]
fn wire_contract_rejects_unknown_duplicate_missing_and_unsafe_preferences() {
    let value = serde_json::to_value(Preferences::default()).unwrap();
    assert_eq!(
        value,
        json!({
            "appearance": {
                "theme": "dark",
                "density": "compact",
                "reducedMotion": "system",
                "collapseNarrowSidebar": true,
                "locale": "en-US"
            },
            "updates": {"mode": "notifyOnly", "frequency": "onOpen"}
        })
    );
    for (key, input) in [
        ("allowUnsigned", json!(true)),
        ("allowUnknownBuild", json!(true)),
        ("disableSignatureChecks", json!(true)),
        ("profilePath", json!("C:/private")),
        ("catalogUrl", json!("https://example.test")),
    ] {
        let mut invalid = value.clone();
        invalid[key] = input;
        assert!(serde_json::from_value::<Preferences>(invalid).is_err());
    }
    let mut invalid = value.clone();
    invalid["updates"]["pauseOnIncompatible"] = json!(false);
    assert!(serde_json::from_value::<Preferences>(invalid).is_err());
    let mut invalid = value.clone();
    invalid["appearance"]["locale"] = json!("unknown");
    assert!(serde_json::from_value::<Preferences>(invalid).is_err());
    let mut invalid = value.clone();
    invalid["updates"]["frequency"] = json!("everySecond");
    assert!(serde_json::from_value::<Preferences>(invalid).is_err());
    let mut invalid = value.clone();
    invalid["appearance"]["discoverSort"] = json!("rated");
    assert!(serde_json::from_value::<Preferences>(invalid).is_err());
    let mut invalid = value.clone();
    invalid.as_object_mut().unwrap().remove("appearance");
    assert!(serde_json::from_value::<Preferences>(invalid).is_err());
    let duplicate = serde_json::to_string(&value).unwrap().replace(
        "\"theme\":\"dark\"",
        "\"theme\":\"dark\",\"theme\":\"light\"",
    );
    assert!(serde_json::from_str::<Preferences>(&duplicate).is_err());
}

#[test]
fn corrupt_or_missing_state_is_never_silently_reset() {
    let dir = fixture();
    let mut store = PreferenceStore::initialize(dir.path()).unwrap();
    let path = dir.path().join("preferences.json");
    let original = fs::read(&path).unwrap();
    let mut corrupt: Value = serde_json::from_slice(&original).unwrap();
    corrupt["state"]["preferences"]["appearance"]["theme"] = json!("light");
    let bytes = serde_json::to_vec(&corrupt).unwrap();
    fs::write(&path, &bytes).unwrap();
    assert!(store.snapshot().is_err());
    assert!(store.replace(1, Preferences::default()).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);

    // A failed mutation latches the writer; restoring bytes is not recovery.
    fs::write(&path, &original).unwrap();
    assert!(store.snapshot().is_err());
    drop(store);
    assert!(PreferenceStore::open(dir.path()).is_ok());
    fs::write(&path, &bytes).unwrap();
    assert!(PreferenceStore::open(dir.path()).is_err());
    assert!(PreferenceStore::initialize(dir.path()).is_err());
    fs::remove_file(&path).unwrap();
    assert!(PreferenceStore::open(dir.path()).is_err());
    assert!(PreferenceStore::initialize(dir.path()).is_err());
    assert!(!path.exists());
}

#[test]
fn refuses_nonempty_relative_traversing_and_oversized_store() {
    let dir = fixture();
    let child = dir.path().join("child");
    fs::create_dir(&child).unwrap();
    assert!(PreferenceStore::initialize(&child.join("..")).is_err());
    assert!(PreferenceStore::initialize(Path::new("relative")).is_err());
    assert!(PreferenceStore::initialize(dir.path()).is_err());
    let store = PreferenceStore::initialize(&child).unwrap();
    drop(store);
    let path = child.join("preferences.json");
    fs::write(&path, vec![b' '; 16 * 1024 + 1]).unwrap();
    assert!(PreferenceStore::open(&child).is_err());
    assert_eq!(fs::metadata(path).unwrap().len(), 16 * 1024 + 1);
}

#[cfg(unix)]
#[test]
fn refuses_symlink_snapshot_and_directory() {
    use std::os::unix::fs::symlink;

    let dir = fixture();
    let root = dir.path().join("store");
    fs::create_dir(&root).unwrap();
    let alias = dir.path().join("alias");
    symlink(&root, &alias).unwrap();
    assert!(PreferenceStore::initialize(&alias).is_err());
    let store = PreferenceStore::initialize(&root).unwrap();
    drop(store);
    let path = root.join("preferences.json");
    let outside = dir.path().join("outside.json");
    fs::rename(&path, &outside).unwrap();
    symlink(&outside, &path).unwrap();
    assert!(PreferenceStore::open(&root).is_err());
    assert!(outside.is_file());
}

#[cfg(windows)]
#[test]
fn temporary_reader_does_not_lose_preference_update() {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt, thread, time::Duration};

    let dir = fixture();
    let mut store = PreferenceStore::initialize(dir.path()).unwrap();
    let path = dir.path().join("preferences.json");
    let reader = OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(&path)
        .unwrap();
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        drop(reader);
    });
    let mut prefs = Preferences::default();
    prefs.appearance.theme = Theme::Light;
    let result = store.replace(1, prefs);
    release.join().unwrap();
    let saved = result.unwrap();
    assert_eq!(saved.revision, 2);
    drop(store);
    assert_eq!(
        PreferenceStore::open(dir.path())
            .unwrap()
            .snapshot()
            .unwrap(),
        saved
    );
}
