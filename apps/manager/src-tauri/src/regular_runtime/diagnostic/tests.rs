use super::*;
use serde_json::json;

fn package(id: &str) -> Package {
    Package {
        id: id.into(),
        version: "1.0.0".into(),
    }
}

#[test]
fn logging_is_opt_in_bounded_and_can_be_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    record(root, None, Event::LoggingEnabled).unwrap();
    assert!(!root.join(FILE).exists());

    set_enabled(root, true).unwrap();
    for revision in 0..70 {
        record(
            root,
            Some(&package("org.example.tabs")),
            Event::RuntimeSelected {
                brave_build: Some([158, 1, 100, 62]),
                runtime_revision: revision,
            },
        )
        .unwrap();
    }
    set_enabled(root, true).unwrap();
    let events = entries(root).unwrap();
    assert_eq!(events.len(), MAX_EVENTS);
    assert!(matches!(
        events[0].detail,
        Event::RuntimeSelected {
            runtime_revision: 6,
            ..
        }
    ));
    assert!(matches!(
        events[63].detail,
        Event::RuntimeSelected {
            runtime_revision: 69,
            ..
        }
    ));
    assert!(fs::metadata(root.join(FILE)).unwrap().len() <= MAX_BYTES);

    set_enabled(root, false).unwrap();
    assert!(!enabled(root));
    assert!(!root.join(FILE).exists());
}

#[test]
fn export_groups_mods_and_keeps_raw_values_out_of_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    set_enabled(root, true).unwrap();
    record(
        root,
        None,
        Event::ManagerStarted {
            recovery_pending: true,
        },
    )
    .unwrap();
    let tabs = package("org.example.tabs");
    let other = package("org.example.other");
    record(
        root,
        Some(&tabs),
        Event::ControllerExited {
            exit_code: Some(0xc0000005),
            scope_observed: true,
            stop_requested: false,
            restoration_confirmed: false,
            recovery_required: true,
        },
    )
    .unwrap();
    record(
        root,
        Some(&other),
        Event::failed(Operation::Enable, "https://example.invalid/private-page"),
    )
    .unwrap();
    let history = entries(root).unwrap();
    let (general, by_mod) = crate::diagnostics::group_events(history, None);
    assert_eq!(general.len(), 1);
    assert_eq!(by_mod.len(), 2);
    let other_json = serde_json::to_value(&by_mod[&other.id][0]).unwrap();
    assert_eq!(other_json["detail"]["reason"], json!("other"));
    assert!(!other_json.to_string().contains("private-page"));

    let (general, by_mod) =
        crate::diagnostics::group_events(entries(root).unwrap(), Some(&tabs.id));
    assert_eq!(general.len(), 1);
    assert_eq!(by_mod.len(), 1);
    let tabs_json = serde_json::to_value(&by_mod[&tabs.id][0]).unwrap();
    assert_eq!(tabs_json["detail"]["exitCode"], json!(0xc0000005_u32));
    assert_eq!(tabs_json["package"]["version"], json!("1.0.0"));
}

#[test]
fn edited_or_oversized_logs_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    set_enabled(root, true).unwrap();
    let raw = json!([{
        "unixSeconds": 10,
        "package": {"id": "org.example.tabs", "version": "1.0.0"},
        "detail": {"event": "runtimeSelected", "braveBuild": [158, 1, 100, 62], "runtimeRevision": 1, "url": "https://example.invalid/private"}
    }]);
    fs::write(root.join(FILE), raw.to_string()).unwrap();
    assert!(entries(root).is_err());
    let mut raw = raw;
    raw[0]["detail"].as_object_mut().unwrap().remove("url");
    raw[0]["package"]["id"] = json!("https://example.invalid/private");
    fs::write(root.join(FILE), raw.to_string()).unwrap();
    assert!(entries(root).is_err());
    fs::write(root.join(FILE), vec![b' '; MAX_BYTES as usize + 1]).unwrap();
    assert!(entries(root).is_err());
}
