use super::*;
use bms_sdk::pack_directory;
use std::path::Path;

fn import(manager: &mut PreviewManager, path: &Path) -> Member {
    let entry = manager
        .import_preview(&pack_directory(path).unwrap())
        .unwrap();
    Member {
        id: entry.id,
        sha256: entry.sha256,
    }
}

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.."))
}

fn theme(manager: &mut PreviewManager, part: &str, invert: bool) -> Member {
    let folder = tempfile::tempdir().unwrap();
    let mut manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(root().join("sdk/examples/chrome-theme/manifest.json")).unwrap(),
    )
    .unwrap();
    manifest["id"] = format!("org.example.{part}").into();
    manifest["slots"][0] =
        serde_json::json!({"id": format!("chrome-theme.{part}"), "mode": "shared-v1"});
    std::fs::write(folder.path().join("manifest.json"), manifest.to_string()).unwrap();
    let policy = if invert {
        serde_json::json!({"schemaVersion":1, "surface":"#ffffff", "foreground":"#101010",
            "accent":"#20242a","accentForeground":"#ffffff"})
    } else {
        serde_json::json!({"schemaVersion":1,"surface":"#101010","foreground":"#ffffff",
            "accent":"#66ff99","accentForeground":"#101010"})
    };
    std::fs::write(folder.path().join("theme.json"), policy.to_string()).unwrap();
    import(manager, folder.path())
}

fn eligible() -> RegularStatus {
    let dir = tempfile::tempdir().unwrap();
    let mut status = super::super::RegularRuntime::new(dir.path().into()).status();
    status.compatibility = "compatible";
    status.capabilities = [
        "ui.layout.tabs",
        "ui.layout.rows",
        "ui.tab-groups",
        "ui.theme",
    ]
    .map(String::from)
    .to_vec();
    status
}

#[test]
fn exact_installed_packages_are_resolved_as_one_set() {
    let dir = tempfile::tempdir().unwrap();
    let mut manager = PreviewManager::initialize(dir.path()).unwrap();
    let layout = import(
        &mut manager,
        &root().join("crates/broker/tests/fixtures/tab-groups"),
    );
    let other = import(
        &mut manager,
        &root().join("crates/native-layout/tests/fixtures/alternative-tabs"),
    );
    let whole = import(&mut manager, &root().join("sdk/examples/chrome-theme"));
    let surface = import(&mut manager, &root().join("apps/manager/examples/midnight"));
    let accent = import(&mut manager, &root().join("apps/manager/examples/marigold"));
    let unsupported = import(&mut manager, &root().join("sdk/examples/theme-presets"));
    let status = eligible();
    let revision = manager.revision();
    let plan = |items: &[Member]| review(&manager, items, revision, &status).unwrap();
    let set = [layout.clone(), surface.clone(), accent.clone()];
    let mut reversed = set.clone();
    reversed.reverse();
    let result = plan(&set);
    assert_eq!(result, plan(&reversed));
    assert_eq!(result.effective.len(), 3);
    let colors = result.theme.unwrap();
    assert_eq!(colors.surface.channels(), [25, 35, 54]);
    assert_eq!(colors.accent.channels(), [255, 181, 71]);
    assert!(result.approved(&layout.id).unwrap().theme.is_some());
    assert_eq!(plan(&[whole.clone(), layout.clone()]).effective.len(), 2);
    assert_eq!(
        plan(&[layout.clone(), other]).conflicts[0].slot,
        Claim::Layout
    );
    let conflict = plan(&[whole, layout.clone(), surface.clone(), accent.clone()]);
    assert_eq!(conflict.conflicts.len(), 2);
    assert!(conflict.approved(&layout.id).is_err());
    assert_eq!(plan(&[surface]).blocked[0].reason, "layoutRequired");
    assert_eq!(plan(&[unsupported]).blocked[0].reason, "unsupported");
    assert!(plan(&[]).effective.is_empty());
    assert_eq!(plan(std::slice::from_ref(&layout)).effective[0], layout);
    let mut old = status.clone();
    old.capabilities.retain(|c| c != "ui.theme");
    let refused = review(&manager, &set, revision, &old).unwrap();
    assert!(refused.effective.is_empty());
    assert_eq!(refused.blocked.len(), 2);
    assert!(review(&manager, &set, revision - 1, &status).is_err());
    assert!(review(&manager, &[accent.clone(), accent], revision, &status).is_err());
    let mut changed = set;
    changed[1].sha256 = "00".repeat(32);
    assert!(review(&manager, &changed, revision, &status).is_err());
    assert!(manager.active_preview().is_none());
}

#[test]
fn two_valid_packages_cannot_form_an_unreadable_composite() {
    let dir = tempfile::tempdir().unwrap();
    let mut manager = PreviewManager::initialize(dir.path()).unwrap();
    let layout = import(
        &mut manager,
        &root().join("crates/broker/tests/fixtures/tab-groups"),
    );
    let surface = theme(&mut manager, "surface", false);
    let accent = theme(&mut manager, "accent", true);
    let result = review(
        &manager,
        &[layout, surface, accent],
        manager.revision(),
        &eligible(),
    )
    .unwrap();
    assert_eq!(result.blocked.len(), 2);
    assert!(result.blocked.iter().all(|item| item.reason == "contrast"));
    assert!(result.effective.is_empty());
}
