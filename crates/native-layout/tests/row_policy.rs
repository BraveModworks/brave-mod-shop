use bms_native_layout::{
    row_policy::{plan_policy_rows, PolicyMember, PolicyObservation},
    Response,
};
use bms_sdk::{
    rows::{ACTIVE, COLLAPSED_HEADER, GROUP_HEADER, PRIMARY_ONLY},
    validate, ValidatedMod,
};

fn package(rules: &str) -> ValidatedMod {
    let manifest = br#"{"schemaVersion":1,"id":"org.example.row-policy","name":"Row policy","version":"0.1.0","sdk":">=0.1.0 <0.2.0","entry":{"kind":"declarative","path":"layout.json"},"capabilities":["ui.layout.tabs","ui.layout.rows"],"slots":[{"id":"tab-strip","mode":"exclusive"}],"license":"MIT"}"#;
    let payload =
        format!(r#"{{"tabHeightPx":32,"tabGapPx":2,"rowPolicy":{{"version":1,"rules":{rules}}}}}"#);
    validate(manifest, payload.as_bytes(), None).unwrap()
}

fn model() -> PolicyObservation {
    let mut input = PolicyObservation {
        version: 1,
        count: 5,
        width: 600,
        height: 32,
        gap: 2,
        row_gap: 4,
        ..PolicyObservation::default()
    };
    input.items[..5].copy_from_slice(&[
        PolicyMember {
            preferred: 56,
            minimum: 56,
            flags: PRIMARY_ONLY | GROUP_HEADER,
            group: 1,
            reserved: 0,
        },
        PolicyMember {
            preferred: 140,
            minimum: 64,
            flags: ACTIVE,
            group: 1,
            reserved: 0,
        },
        PolicyMember {
            preferred: 140,
            minimum: 64,
            flags: 0,
            group: 1,
            reserved: 0,
        },
        PolicyMember {
            preferred: 140,
            minimum: 64,
            flags: 0,
            group: 0,
            reserved: 0,
        },
        PolicyMember {
            preferred: 56,
            minimum: 56,
            flags: PRIMARY_ONLY | GROUP_HEADER | COLLAPSED_HEADER,
            group: 2,
            reserved: 0,
        },
    ]);
    input
}

#[test]
fn policy_not_native_adapter_selects_rows() {
    let input = model();
    let a = package(r#"[{"group":"activeGroup","minMembers":2,"row":1}]"#);
    let b = package(r#"[{"group":"ungrouped","minMembers":1,"row":1}]"#);
    let first = plan_policy_rows(&a, &input);
    let second = plan_policy_rows(&b, &input);
    assert_eq!(first.accepted, 1);
    assert_eq!(second.accepted, 1);
    assert_eq!(first.rects[1].y, 36);
    assert_eq!(first.rects[3].y, 0);
    assert_eq!(second.rects[1].y, 0);
    assert_eq!(second.rects[3].y, 36);
    assert_eq!(first.rects[4].y, 0);
}

#[test]
fn invalid_and_unavailable_models_are_stock() {
    let policy = package(r#"[{"group":"activeGroup","minMembers":2,"row":1}]"#);
    let mut input = model();
    input.items[1].flags = 0;
    input.items[3].flags = ACTIVE;
    assert_eq!(plan_policy_rows(&policy, &input), Response::default());
    input = model();
    input.width = 120;
    assert_eq!(plan_policy_rows(&policy, &input), Response::default());
    input = model();
    input.items[31].reserved = 1;
    assert_eq!(plan_policy_rows(&policy, &input), Response::default());
    input = model();
    input.items[1].group = 33;
    assert_eq!(plan_policy_rows(&policy, &input), Response::default());
    input = model();
    input.items[1].reserved = 1;
    assert_eq!(plan_policy_rows(&policy, &input), Response::default());
    input = model();
    input.count = 33;
    assert_eq!(plan_policy_rows(&policy, &input), Response::default());
}

#[test]
fn fixed_member_and_inactive_group_never_leak_old_plan() {
    let policy = package(r#"[{"group":"activeGroup","minMembers":2,"row":1}]"#);
    let fitting = model();
    let mut refusal = fitting;
    refusal.items[2].flags = PRIMARY_ONLY;
    refusal.items[2].minimum = refusal.items[2].preferred;
    for _ in 0..100 {
        assert_eq!(plan_policy_rows(&policy, &fitting).accepted, 1);
        assert_eq!(plan_policy_rows(&policy, &refusal), Response::default());
    }
}
