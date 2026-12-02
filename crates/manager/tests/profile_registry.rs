use bms_manager::{PreviewManager, ProfileContext, ProfileKey};
use bms_sdk::{pack_directory, SettingValue};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

fn profile(value: u8) -> ProfileContext {
    ProfileContext::Regular(ProfileKey::new([value; 16]).unwrap())
}

fn bundle(name: &str) -> Vec<u8> {
    pack_directory(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../sdk/examples")
            .join(name),
    )
    .unwrap()
}

#[test]
fn explicit_enrollment_and_retirement_survive_restart_without_reusing_namespaces() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = PreviewManager::initialize(root.path()).unwrap();
    let entry = manager.import_preview(&bundle("compact-layout")).unwrap();
    let a = profile(1);
    let b = profile(2);
    let initial = manager.revision();
    assert!(ProfileKey::new([0; 16]).is_err());
    for context in [ProfileContext::Private, ProfileContext::Unverified] {
        assert!(manager.register_profile(context, initial).is_err());
        assert!(manager.profile_settings(context).is_err());
        assert!(manager.retire_profile(context, initial).is_err());
    }
    assert!(manager.profile_settings(a).is_err());
    manager.register_profile(a, initial).unwrap();
    let revision = manager.revision();
    manager.register_profile(a, revision).unwrap();
    assert_eq!(manager.revision(), revision);
    assert!(manager.register_profile(b, initial).is_err());
    manager.register_profile(b, revision).unwrap();

    for (context, value) in [(a, 5), (b, 7)] {
        let revision = manager.revision();
        manager
            .profile_settings(context)
            .unwrap()
            .configure_setting(
                &entry.id,
                &entry.sha256,
                revision,
                "gap",
                SettingValue::Integer(value),
            )
            .unwrap();
    }
    let rev = manager.revision();
    manager.retire_profile(a, rev).unwrap();
    assert!(manager.profile_settings(a).is_err());
    assert!(manager.register_profile(a, manager.revision()).is_err());
    drop(manager);

    let mut manager = PreviewManager::open(root.path()).unwrap();
    assert!(manager.profile_settings(a).is_err());
    assert!(manager.register_profile(a, manager.revision()).is_err());
    let c = profile(3);
    manager.register_profile(c, manager.revision()).unwrap();
    for (context, expected) in [(b, 7), (c, 2)] {
        let mock = manager
            .profile_settings(context)
            .unwrap()
            .resolved_mock(&entry.id, &entry.sha256)
            .unwrap();
        assert_eq!(
            mock.setting(&entry.id, "gap").unwrap(),
            SettingValue::Integer(expected)
        );
    }
    assert!(manager.active_preview().is_none());
    assert!(!manager.activation_authorized());
}

fn write_snapshot(root: &Path, payload: &str) -> Vec<u8> {
    let sha = format!("{:x}", Sha256::digest(payload.as_bytes()));
    let bytes = format!(r#"{{"state":{payload},"sha256":"{sha}"}}"#).into_bytes();
    fs::write(root.join("state.json"), &bytes).unwrap();
    bytes
}

#[test]
fn legacy_snapshot_is_preserved_and_invalid_namespaces_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let (scalar, theme) = {
        let mut manager = PreviewManager::initialize(root.path()).unwrap();
        let scalar = manager.import_preview(&bundle("compact-layout")).unwrap();
        let theme = manager.import_preview(&bundle("theme-presets")).unwrap();
        (scalar, theme)
    };
    let entries = serde_json::to_string(&[&scalar, &theme]).unwrap();
    let scalar_setting = |prefix: &str, value: &str| {
        format!(
            r#"{{{prefix}"id":"{}","sha256":"{}","key":"gap","value":{value}}}"#,
            scalar.id, scalar.sha256
        )
    };
    let grouped_setting = |prefix: &str, value: &str| {
        format!(
            r#"{{{prefix}"id":"{}","sha256":"{}","key":"palette","value":{value}}}"#,
            theme.id, theme.sha256
        )
    };
    let snapshot = |scalar: &str, grouped: &str, profiles: &str| {
        format!(
            r#"{{"schema_version":3,"revision":7,"safe_mode":false,"entries":{entries},"floors":{entries},"overrides":[{scalar}],"grouped_overrides":[{grouped}]{profiles}}}"#
        )
    };
    let legacy = snapshot(
        &scalar_setting("", "5"),
        &grouped_setting("", r#""Paper""#),
        "",
    );
    let bytes = write_snapshot(root.path(), &legacy);
    let mut manager = PreviewManager::open(root.path()).unwrap();
    assert!(manager.profile_settings(profile(1)).is_err());
    assert_eq!(
        manager
            .configured_setting(&scalar.id, &scalar.sha256, "gap")
            .unwrap(),
        SettingValue::Integer(5)
    );
    drop(manager);
    assert_eq!(fs::read(root.path().join("state.json")).unwrap(), bytes);
    let bindings =
        json!([{"key":vec![1u8;16],"retired":false},{"key":vec![2u8;16],"retired":false}]);
    let profiles = format!(",\"profiles\":{bindings}");
    let good = scalar_setting(r#""profile":1,"#, "6");
    let good_form = grouped_setting(r#""profile":2,"#, r#""Nord""#);
    write_snapshot(root.path(), &snapshot(&good, &good_form, &profiles));
    assert!(PreviewManager::open(root.path()).is_ok());
    for (scalar, grouped) in [
        (scalar_setting(r#""profile":0,"#, "6"), good_form.clone()),
        (
            scalar_setting(r#""profile":"../../outside","#, "6"),
            good_form.clone(),
        ),
        (scalar_setting(r#""profile":3,"#, "6"), good_form.clone()),
        (scalar_setting(r#""profile":1,"#, "99"), good_form.clone()),
        (format!("{good},{good}"), good_form.clone()),
        (
            good.clone(),
            grouped_setting(r#""profile":2,"#, r#""unknown""#),
        ),
        (good.clone(), format!("{good_form},{good_form}")),
    ] {
        let bytes = write_snapshot(root.path(), &snapshot(&scalar, &grouped, &profiles));
        assert!(PreviewManager::open(root.path()).is_err());
        assert_eq!(fs::read(root.path().join("state.json")).unwrap(), bytes);
    }
    for invalid in [
        json!([]),
        json!([{"key":vec![1u8;16],"retired":true},{"key":vec![2u8;16],"retired":false}]),
        json!([{"key":vec![1u8;16],"retired":false},{"key":vec![1u8;16],"retired":false}]),
        json!([{"key":vec![0u8;16],"retired":false},{"key":vec![2u8;16],"retired":false}]),
        json!((1..=129)
            .map(|n| json!({"key":vec![n as u8;16],"retired":false}))
            .collect::<Vec<_>>()),
    ] {
        let bytes = write_snapshot(
            root.path(),
            &snapshot(&good, &good_form, &format!(",\"profiles\":{invalid}")),
        );
        assert!(PreviewManager::open(root.path()).is_err());
        assert_eq!(fs::read(root.path().join("state.json")).unwrap(), bytes);
    }
}
