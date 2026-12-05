#![cfg(feature = "runtime-tab-preview")]

use bms_broker::tab_group_values::{
    Decision, Frame, Item, AVAILABLE, CAPTURE_BYTES, DISABLE, READY, RESTORE,
};
use bms_native_layout::{
    row_policy::{PolicyMember, PolicyObservation},
    runtime_preview::*,
    Response,
};
use bms_sdk::{
    pack_directory,
    rows::{ACTIVE, GROUP_HEADER, PRIMARY_ONLY},
};
use ring::digest::{digest, SHA256};
use std::path::Path;

const LIFETIME: u64 = 42;

fn package(alternative: bool) -> (Vec<u8>, [u8; 32]) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source = if alternative {
        root.join("tests/fixtures/alternative-tabs")
    } else {
        root.join("../broker/tests/fixtures/tab-groups")
    };
    let bytes = pack_directory(&source).unwrap();
    let hash = digest(&SHA256, &bytes).as_ref().try_into().unwrap();
    (bytes, hash)
}

fn prepare(bytes: &[u8], hash: &[u8; 32]) -> u32 {
    // SAFETY: both owned buffers stay live throughout the trusted ABI call.
    unsafe { bms_prepare_runtime_tab_v1(bytes.as_ptr(), bytes.len() as u32, hash, 1, 2, LIFETIME) }
}

fn control(event: u32) -> Frame {
    let mut frame = Frame::from_wire(&[0; CAPTURE_BYTES]);
    frame.version = 1;
    frame.event = event;
    frame.lifetime = LIFETIME;
    frame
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

fn model() -> Frame {
    let mut frame = control(3);
    frame.revision = 1;
    frame.flags = 3;
    frame.count = 3;
    frame.group_count = 1;
    frame.active = 1;
    frame.subject = 1;
    frame.tabs[0] = Item {
        id: 1,
        group: 1,
        flags: 0,
    };
    frame.tabs[1] = Item {
        id: 2,
        group: 1,
        flags: 0,
    };
    frame.tabs[2] = Item {
        id: 3,
        group: 0,
        flags: 0,
    };
    frame.groups[0] = Item {
        id: 1,
        group: 0,
        flags: 0,
    };
    frame
}

#[test]
fn selects_each_policy_at_runtime_in_same_linked_library() {
    for alternative in [false, true] {
        let (bytes, hash) = package(alternative);
        std::thread::spawn(move || {
            assert_eq!(prepare(&bytes, &hash), 1);
            assert_eq!(
                bms_runtime_tab_rows_v1(LIFETIME, rows()),
                Response::default()
            );
            assert_eq!(
                bms_runtime_tab_group_v1(control(READY)),
                Decision::effect(AVAILABLE, 0, 0, if alternative { 0 } else { 3 })
            );
            let plan = bms_runtime_tab_rows_v1(LIFETIME, rows());
            assert_eq!(plan.accepted, 1);
            assert_eq!(
                (plan.rects[1].y, plan.rects[3].y),
                if alternative { (0, 36) } else { (36, 0) }
            );
            let appearance = bms_runtime_tab_group_v1(model());
            if alternative {
                assert_eq!(appearance, Decision::default());
            } else {
                assert_eq!(appearance.kind, 17);
                assert_eq!(appearance.flags, 2);
            }
            assert_eq!(bms_runtime_tab_group_v1(control(DISABLE)).kind, RESTORE);
            assert_eq!(
                bms_runtime_tab_rows_v1(LIFETIME, rows()),
                Response::default()
            );
            assert_eq!(prepare(&bytes, &hash), 0);
        })
        .join()
        .unwrap();
    }
}

#[test]
fn wrong_digest_seals_admission() {
    let (bytes, hash) = package(false);
    assert_eq!(prepare(&bytes, &[0; 32]), 0);
    assert_eq!(prepare(&bytes, &hash), 0);
    assert_eq!(bms_runtime_tab_group_v1(control(READY)).kind, RESTORE);
}

#[test]
fn invalid_ready_or_scope_revokes_both_policies() {
    for bad_ready in [true, false] {
        let (bytes, hash) = package(false);
        std::thread::spawn(move || {
            assert_eq!(prepare(&bytes, &hash), 1);
            if bad_ready {
                let mut frame = control(READY);
                frame.count = 1;
                assert_eq!(bms_runtime_tab_group_v1(frame).kind, RESTORE);
            } else {
                assert_eq!(bms_runtime_tab_group_v1(control(READY)).kind, AVAILABLE);
                assert_eq!(
                    bms_runtime_tab_rows_v1(LIFETIME + 1, rows()),
                    Response::default()
                );
            }
            assert_eq!(
                bms_runtime_tab_rows_v1(LIFETIME, rows()),
                Response::default()
            );
            assert_eq!(bms_runtime_tab_group_v1(model()).kind, RESTORE);
        })
        .join()
        .unwrap();
    }
}

#[test]
fn malformed_model_and_duplicate_admission_are_terminal() {
    let (bytes, hash) = package(false);
    assert_eq!(prepare(&bytes, &hash), 1);
    assert_eq!(bms_runtime_tab_group_v1(control(READY)).kind, AVAILABLE);
    let mut malformed = model();
    malformed.tabs[0].id = 0;
    assert_eq!(bms_runtime_tab_group_v1(malformed).kind, RESTORE);
    assert_eq!(
        bms_runtime_tab_rows_v1(LIFETIME, rows()),
        Response::default()
    );
    assert_eq!(prepare(&bytes, &hash), 0);
    bms_retire_runtime_tab_v1();
    assert_eq!(bms_runtime_tab_group_v1(control(READY)).kind, RESTORE);
}
