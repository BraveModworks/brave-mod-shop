use bms_broker::{
    native_command_runtime::{RuntimeError, Scope},
    tab_group_values::{Decision, Frame, Item, CAPTURE_BYTES, DISABLE, RESTORE},
};
use bms_native_layout::{
    row_policy::{PolicyMember, PolicyObservation},
    tab_session::TabSession,
    Response,
};
use bms_sdk::{
    pack_directory,
    rows::{ACTIVE, GROUP_HEADER, PRIMARY_ONLY},
};
use ring::digest::{digest, SHA256};
use std::path::Path;

const SCOPE: Scope = Scope {
    profile: 1,
    window: 2,
    target_generation: 3,
    private: false,
};

fn package(alternative: bool) -> (Vec<u8>, [u8; 32]) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = if alternative {
        root.join("tests/fixtures/alternative-tabs")
    } else {
        root.join("../broker/tests/fixtures/tab-groups")
    };
    let bytes = pack_directory(&path).unwrap();
    let hash = digest(&SHA256, &bytes).as_ref().try_into().unwrap();
    (bytes, hash)
}

fn session(alternative: bool, scope: Scope) -> TabSession {
    let (bytes, hash) = package(alternative);
    TabSession::admit(&bytes, Some(hash), scope, true).unwrap()
}

fn rows() -> PolicyObservation {
    let mut observation = PolicyObservation {
        version: 1,
        count: 4,
        width: 800,
        height: 32,
        gap: 2,
        row_gap: 4,
        ..PolicyObservation::default()
    };
    observation.items[..4].copy_from_slice(&[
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
    ]);
    observation
}

fn frame(scope: Scope) -> Frame {
    let mut tabs = [Item::default(); 128];
    let mut groups = [Item::default(); 128];
    for (index, group) in [0, 0, 10, 10, 20, 20].into_iter().enumerate() {
        tabs[index] = Item {
            id: index as u32 + 1,
            group,
            flags: 0,
        };
    }
    groups[0] = Item {
        id: 10,
        group: 0,
        flags: 0,
    };
    groups[1] = Item {
        id: 20,
        group: 0,
        flags: 1,
    };
    Frame {
        version: 1,
        event: 1,
        lifetime: scope.target_generation,
        revision: 1,
        at_ms: 0,
        flags: 3,
        count: 6,
        group_count: 2,
        active: 1,
        subject: 1,
        target: 0,
        hit: 0,
        remembered: 0,
        tabs,
        groups,
    }
}

#[test]
fn unchanged_package_and_digest_can_be_admitted_in_new_adapter_sessions() {
    let (bytes, hash) = package(false);
    let next = Scope {
        target_generation: 4,
        ..SCOPE
    };
    let mut original = TabSession::admit(&bytes, Some(hash), SCOPE, true).unwrap();
    let mut replacement = TabSession::admit(&bytes, Some(hash), next, true).unwrap();
    let plan = original.plan_rows(SCOPE, &rows());
    assert_eq!(plan.accepted, 1);
    assert_eq!(plan.rects[1].y, 36);
    assert_eq!(replacement.plan_rows(next, &rows()), plan);
    assert_eq!(replacement.plan_rows(SCOPE, &rows()), Response::default());
    assert!(replacement.plan_groups(&frame(SCOPE), 1).is_none());
    assert_eq!(
        original.plan_groups(&frame(SCOPE), 1),
        replacement.plan_groups(&frame(next), 1)
    );
    assert_eq!(original.retire().unwrap().kind, RESTORE);
    assert_eq!(original.plan_rows(SCOPE, &rows()), Response::default());
    assert_eq!(replacement.plan_rows(next, &rows()), plan);
}

#[test]
fn two_independent_packages_choose_different_rows_and_group_behavior() {
    let mut stacks = session(false, SCOPE);
    let mut alternative = session(true, SCOPE);
    let a = stacks.plan_rows(SCOPE, &rows());
    let b = alternative.plan_rows(SCOPE, &rows());
    assert_eq!((a.accepted, b.accepted), (1, 1));
    assert_eq!((a.rects[1].y, a.rects[3].y), (36, 0));
    assert_eq!((b.rects[1].y, b.rects[3].y), (0, 36));
    assert_eq!(stacks.drag_presentation_flags(), 3);
    assert_eq!(alternative.drag_presentation_flags(), 0);
    assert_eq!(stacks.plan_groups(&frame(SCOPE), 1).unwrap().kind, 15);
    assert_eq!(
        alternative.plan_groups(&frame(SCOPE), 1),
        Some(Decision::default())
    );
    let mut input = frame(SCOPE);
    input.event = 5;
    input.target = 2;
    input.hit = 1;
    assert_eq!(stacks.plan_groups(&input, 2).unwrap().kind, 2);
    assert_eq!(alternative.plan_groups(&input, 2).unwrap().kind, 2);
    input.event = 6;
    input.at_ms = 250;
    assert_eq!(stacks.plan_groups(&input, 3).unwrap().kind, 10);
    assert_eq!(
        alternative.plan_groups(&input, 3),
        Some(Decision::default())
    );
}

#[test]
fn runtime_selected_policy_covers_group_actions_and_motion_preferences() {
    let mut host = session(false, SCOPE);
    let mut input = frame(SCOPE);
    let mut sequence = 0;
    let mut send = |input: &Frame| {
        sequence += 1;
        host.plan_groups(input, sequence).unwrap()
    };
    assert_eq!(send(&input), Decision::effect(15, 10, 0, 1));
    input.event = 2;
    input.subject = 10;
    input.remembered = 4;
    assert_eq!(send(&input), Decision::effect(16, 10, 4, 0));
    input.event = 3;
    assert_eq!(send(&input), Decision::effect(17, 10, 4, 2));
    input.event = 4;
    assert_eq!(send(&input), Decision::effect(14, 10, 0, 0));

    input.active = 3;
    input.revision += 1;
    input.event = 6;
    input.subject = 3;
    input.target = 4;
    input.hit = 8;
    assert_eq!(send(&input), Decision::effect(12, 3, 4, 1));
    input.target = 2;
    input.hit = 3;
    assert_eq!(send(&input), Decision::effect(13, 3, 2, 4));

    input.event = 5;
    input.target = 20;
    input.hit = 2;
    assert_eq!(send(&input).kind, 2);
    input.event = 6;
    input.at_ms = 250;
    assert_eq!(send(&input), Decision::effect(11, 3, 20, 1));
    input.event = DISABLE;
    assert_eq!(send(&input).kind, RESTORE);
    assert_eq!(host.drag_presentation_flags(), 0);
    assert_eq!(host.plan_rows(SCOPE, &rows()), Response::default());
}

#[test]
fn invalid_scope_replay_and_malformed_capture_do_not_keep_native_authority() {
    let (bytes, hash) = package(false);
    assert!(matches!(
        TabSession::admit(&bytes, None, SCOPE, true),
        Err(RuntimeError::ConsentRequired)
    ));
    assert!(matches!(
        TabSession::admit(&bytes, Some(hash), SCOPE, false),
        Err(RuntimeError::Refused)
    ));
    assert!(matches!(
        TabSession::admit(
            &bytes,
            Some(hash),
            Scope {
                private: true,
                ..SCOPE
            },
            true
        ),
        Err(RuntimeError::Refused)
    ));
    let mut host = session(false, SCOPE);
    let mut input = frame(SCOPE);
    assert_eq!(host.plan_groups(&input, 1).unwrap().kind, 15);
    assert!(host.plan_groups(&input, 1).is_none());
    input.tabs[0].id = 0;
    assert_eq!(host.plan_groups(&input, 2).unwrap().kind, RESTORE);
    assert_eq!(host.plan_rows(SCOPE, &rows()), Response::default());
    assert_eq!(host.drag_presentation_flags(), 0);
}

#[test]
fn wire_round_trip_preserves_bounded_capture_and_decision() {
    let input = frame(SCOPE);
    assert_eq!(Frame::from_wire(&input.to_wire()), input);
    let decision = Decision::effect(17, 10, 4, 2);
    assert_eq!(Decision::from_wire(&decision.to_wire()), decision);
}

#[test]
fn malformed_drag_cannot_hide_an_invalid_model_or_preserve_row_authority() {
    for event in [5, 6] {
        for (hit, target, subject, bad_model) in [
            (99, 2, 1, true),
            (99, 2, 1, false),
            (0, 0, 1, true),
            (0, 0, 0, false),
            (0, 0, 99, false),
            (1, 0, 1, false),
            (1, 2, 0, false),
        ] {
            let mut host = session(false, SCOPE);
            assert_eq!(host.plan_rows(SCOPE, &rows()).accepted, 1);
            let mut input = frame(SCOPE);
            input.event = event;
            input.hit = hit;
            input.target = target;
            input.subject = subject;
            if bad_model {
                input.count = 129;
            }
            assert_eq!(host.plan_groups(&input, 1).unwrap().kind, RESTORE);
            assert_eq!(host.plan_rows(SCOPE, &rows()), Response::default());
        }
    }
}

#[test]
fn no_hit_and_explicit_cancel_clear_dwell_without_retiring_valid_session() {
    for explicit in [false, true] {
        let mut host = session(false, SCOPE);
        let mut input = frame(SCOPE);
        input.event = 5;
        input.hit = 1;
        input.target = 2;
        assert_eq!(host.plan_groups(&input, 1).unwrap().kind, 2);
        let cancel = if explicit {
            let mut cancel = Frame::from_wire(&[0; CAPTURE_BYTES]);
            cancel.version = 1;
            cancel.lifetime = SCOPE.target_generation;
            cancel.revision = input.revision;
            cancel
        } else {
            Frame {
                hit: 0,
                target: 0,
                ..input
            }
        };
        assert_eq!(host.plan_groups(&cancel, 2), Some(Decision::default()));
        input.event = 6;
        input.at_ms = 500;
        assert_eq!(host.plan_groups(&input, 3), Some(Decision::default()));
        assert_eq!(host.plan_rows(SCOPE, &rows()).accepted, 1);
    }
}

#[test]
fn cancel_with_nonempty_payload_retires_instead_of_skipping_validation() {
    let mut host = session(false, SCOPE);
    let mut input = frame(SCOPE);
    input.event = 0;
    assert_eq!(host.plan_groups(&input, 1).unwrap().kind, RESTORE);
    assert_eq!(host.plan_rows(SCOPE, &rows()), Response::default());
}
