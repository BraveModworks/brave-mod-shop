#![cfg(feature = "runtime-tab-preview")]

use bms_broker::tab_group_values::{Decision, FrameV2, Item, AVAILABLE, DISABLE, READY, RESTORE};
use bms_native_layout::{
    row_policy::PolicyMember,
    runtime_preview_v2::*,
    v2::{PolicyObservationV2, ResponseV2},
};
use bms_sdk::{
    pack_directory,
    rows::{ACTIVE, GROUP_HEADER, PRIMARY_ONLY},
};
use ring::digest::{digest, SHA256};
use std::path::Path;

const LIFETIME: u64 = 77;

fn package() -> (Vec<u8>, [u8; 32]) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../broker/tests/fixtures/tab-groups");
    let bytes = pack_directory(&source).unwrap();
    let hash = digest(&SHA256, &bytes).as_ref().try_into().unwrap();
    (bytes, hash)
}

fn control_v2(event: u32) -> FrameV2 {
    FrameV2 {
        version: 2,
        event,
        lifetime: LIFETIME,
        ..FrameV2::default()
    }
}

fn appearance_frame_v2(revision: u64, group_tabs: u32, ungrouped_tabs: u32) -> FrameV2 {
    let mut frame = control_v2(3);
    frame.revision = revision;
    frame.flags = 3;
    frame.count = group_tabs + ungrouped_tabs;
    frame.group_count = 1;
    frame.active = 1;
    frame.subject = 1;
    for i in 0..group_tabs {
        frame.tabs[i as usize] = Item {
            id: i + 1,
            group: 1,
            flags: 0,
        };
    }
    for i in 0..ungrouped_tabs {
        frame.tabs[(group_tabs + i) as usize] = Item {
            id: group_tabs + i + 1,
            group: 0,
            flags: 0,
        };
    }
    frame.groups[0] = Item {
        id: 1,
        group: 0,
        flags: 0,
    };
    frame
}

fn crowded_observation(group_tabs: u32, ungrouped_tabs: u32, width: u16) -> PolicyObservationV2 {
    let total = 1 + group_tabs + ungrouped_tabs;
    let mut obs = PolicyObservationV2 {
        version: 2,
        count: total,
        width,
        height: 34,
        gap: 0,
        row_gap: 0,
        reserved: 0,
        ..PolicyObservationV2::default()
    };
    obs.items[0] = PolicyMember {
        preferred: 88,
        minimum: 88,
        flags: PRIMARY_ONLY | GROUP_HEADER,
        group: 1,
        reserved: 0,
    };
    for i in 0..group_tabs {
        obs.items[(1 + i) as usize] = PolicyMember {
            preferred: 200,
            minimum: 32,
            flags: if i == 0 { ACTIVE } else { 0 },
            group: 1,
            reserved: 0,
        };
    }
    for i in 0..ungrouped_tabs {
        obs.items[(1 + group_tabs + i) as usize] = PolicyMember {
            preferred: 200,
            minimum: 32,
            flags: 0,
            group: 0,
            reserved: 0,
        };
    }
    obs
}

#[test]
fn multi_window_sessions_are_independent_and_isolated() {
    let (bytes, hash) = package();
    std::thread::spawn(move || {
        let ok = unsafe {
            bms_prepare_runtime_tab_v2(bytes.as_ptr(), bytes.len() as u32, &hash, 1, LIFETIME)
        };
        assert_eq!(ok, 1);

        let ready = control_v2(READY);
        assert_eq!(
            unsafe { bms_runtime_tab_group_v2(1, &ready) },
            Decision::effect(AVAILABLE, 0, 0, 3)
        );
        assert_eq!(
            unsafe { bms_runtime_tab_group_v2(2, &ready) },
            Decision::effect(AVAILABLE, 0, 0, 3)
        );

        // Both windows evaluate independently.
        let f1 = appearance_frame_v2(1, 3, 2);
        let f2 = appearance_frame_v2(1, 5, 4);
        assert_eq!(unsafe { bms_runtime_tab_group_v2(1, &f1) }.flags, 3);
        assert_eq!(unsafe { bms_runtime_tab_group_v2(2, &f2) }.flags, 5);

        // Closing window 2 leaves window 1 completely active.
        bms_forget_runtime_window_v2(2);
        let f2_after = appearance_frame_v2(2, 5, 4);
        assert_eq!(
            unsafe { bms_runtime_tab_group_v2(2, &f2_after) }.kind,
            RESTORE
        );
        let f1_next = appearance_frame_v2(2, 4, 2);
        assert_eq!(unsafe { bms_runtime_tab_group_v2(1, &f1_next) }.flags, 4);

        // Opening window 3 mid-session works, and a malformed frame in window 3
        // retires only window 3 without disturbing window 1.
        assert_eq!(
            unsafe { bms_runtime_tab_group_v2(3, &ready) }.kind,
            AVAILABLE
        );
        let mut bad = appearance_frame_v2(1, 2, 1);
        bad.tabs[0].id = 0;
        assert_eq!(unsafe { bms_runtime_tab_group_v2(3, &bad) }.kind, RESTORE);
        let f1_third = appearance_frame_v2(3, 6, 2);
        assert_eq!(unsafe { bms_runtime_tab_group_v2(1, &f1_third) }.flags, 6);

        // Disabling window 1 retires only window 1; global retire seals everything.
        let disable = control_v2(DISABLE);
        assert_eq!(
            unsafe { bms_runtime_tab_group_v2(1, &disable) }.kind,
            RESTORE
        );
        bms_retire_runtime_tab_v2();
        assert_eq!(unsafe { bms_runtime_tab_group_v2(4, &ready) }.kind, RESTORE);
    })
    .join()
    .unwrap();
}

#[test]
fn crowded_500_tab_window_plans_compressed_rows_and_group_frames() {
    let (bytes, hash) = package();
    std::thread::spawn(move || {
        let ok = unsafe {
            bms_prepare_runtime_tab_v2(bytes.as_ptr(), bytes.len() as u32, &hash, 1, LIFETIME)
        };
        assert_eq!(ok, 1);
        let ready = control_v2(READY);
        assert_eq!(
            unsafe { bms_runtime_tab_group_v2(1, &ready) }.kind,
            AVAILABLE
        );

        // 250 active-group tabs + 250 ungrouped tabs = 500 tabs (501 row items with header).
        let frame = appearance_frame_v2(1, 250, 250);
        let decision = unsafe { bms_runtime_tab_group_v2(1, &frame) };
        assert_eq!(decision.kind, 17);
        assert_eq!(decision.flags, 250);

        let obs = crowded_observation(250, 250, 1280);
        let mut resp = ResponseV2::default();
        let accepted = unsafe { bms_runtime_tab_rows_v2(LIFETIME, 1, &obs, &mut resp) };
        assert_eq!(accepted, 1);
        assert_eq!(resp.count, 501);
        assert_eq!(resp.height, 68);
        assert!(resp.primary_right <= 1280);
        assert_eq!(resp.rects[0].y, 0);
        for i in 1..=250usize {
            assert_eq!(resp.rects[i].y, 34);
            assert!(u32::from(resp.rects[i].x) + u32::from(resp.rects[i].width) <= 1280);
            if i > 1 {
                assert!(resp.rects[i].x >= resp.rects[i - 1].x);
            }
        }
        for i in 251..501usize {
            assert_eq!(resp.rects[i].y, 0);
            assert!(u32::from(resp.rects[i].x) + u32::from(resp.rects[i].width) <= 1280);
            if i > 251 {
                assert!(resp.rects[i].x >= resp.rects[i - 1].x);
            }
        }
    })
    .join()
    .unwrap();
}
