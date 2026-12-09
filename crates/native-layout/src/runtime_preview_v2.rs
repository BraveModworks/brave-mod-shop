//! Multi-window, UI-thread-local v2 session registry for the trusted adapter.
//! One authenticated package grant serves up to `MAX_RUNTIME_WINDOWS` regular
//! browser windows concurrently, each with an isolated `TabSession` and scope.
use crate::{
    tab_session::TabSession,
    v2::{PolicyObservationV2, ResponseV2},
};
use bms_broker::{
    native_command_runtime::Scope,
    tab_group_values::{Decision, FrameV2, AVAILABLE, READY, RESTORE},
};
use std::{cell::RefCell, collections::BTreeMap};

const MAX_PACKAGE_BYTES: u32 = 512 * 1024;
const MAX_RUNTIME_WINDOWS: usize = 64;

struct Grant {
    package: Vec<u8>,
    digest: [u8; 32],
    profile: u64,
    lifetime: u64,
    max_stack_members: u16,
}

struct WindowSession {
    scope: Scope,
    session: TabSession,
    sequence: u64,
}

#[derive(Default)]
enum MultiWindowSlot {
    #[default]
    Empty,
    Active {
        grant: Grant,
        windows: BTreeMap<u64, WindowSession>,
    },
    Sealed,
}

impl MultiWindowSlot {
    fn prepare(
        &mut self,
        bytes: &[u8],
        digest: [u8; 32],
        profile: u64,
        lifetime: u64,
        max_stack_members: u16,
    ) -> bool {
        if !matches!(self, Self::Empty) || profile == 0 || lifetime == 0 {
            self.retire_all();
            return false;
        }
        // Validate the approved bundle and setting override once before admitting any windows.
        let check_scope = Scope {
            profile,
            window: 1,
            target_generation: lifetime,
            private: false,
        };
        if TabSession::admit_with_max_stack_members(
            bytes,
            Some(digest),
            check_scope,
            true,
            max_stack_members,
        )
        .is_err()
        {
            *self = Self::Sealed;
            return false;
        }
        *self = Self::Active {
            grant: Grant {
                package: bytes.to_vec(),
                digest,
                profile,
                lifetime,
                max_stack_members,
            },
            windows: BTreeMap::new(),
        };
        true
    }

    fn groups(&mut self, window_id: u64, frame: &FrameV2) -> Decision {
        let Self::Active { grant, windows } = self else {
            return Decision::effect(RESTORE, 0, 0, 0);
        };
        if window_id == 0 || !frame.valid_header(grant.lifetime) {
            self.forget_window(window_id);
            return Decision::effect(RESTORE, 0, 0, 0);
        }
        if frame.event == READY {
            if !frame.valid_ready()
                || windows.contains_key(&window_id)
                || windows.len() >= MAX_RUNTIME_WINDOWS
            {
                self.forget_window(window_id);
                return Decision::effect(RESTORE, 0, 0, 0);
            }
            let scope = Scope {
                profile: grant.profile,
                window: window_id,
                target_generation: grant.lifetime,
                private: false,
            };
            let Ok(session) = TabSession::admit_with_max_stack_members(
                &grant.package,
                Some(grant.digest),
                scope,
                true,
                grant.max_stack_members,
            ) else {
                return Decision::effect(RESTORE, 0, 0, 0);
            };
            let flags = session.drag_presentation_flags();
            windows.insert(
                window_id,
                WindowSession {
                    scope,
                    session,
                    sequence: 0,
                },
            );
            return Decision::effect(AVAILABLE, 0, 0, flags);
        }
        let Some(win) = windows.get_mut(&window_id) else {
            return Decision::effect(RESTORE, 0, 0, 0);
        };
        let Some(sequence) = win.sequence.checked_add(1) else {
            self.forget_window(window_id);
            return Decision::effect(RESTORE, 0, 0, 0);
        };
        win.sequence = sequence;
        match win.session.plan_groups_v2(frame, sequence) {
            Some(decision) if decision.kind != RESTORE => decision,
            _ => {
                self.forget_window(window_id);
                Decision::effect(RESTORE, 0, 0, 0)
            }
        }
    }

    fn rows(
        &mut self,
        lifetime: u64,
        window_id: u64,
        observation: &PolicyObservationV2,
    ) -> ResponseV2 {
        let Self::Active { grant, windows } = self else {
            return ResponseV2::default();
        };
        if lifetime != grant.lifetime || window_id == 0 {
            return ResponseV2::default();
        }
        let Some(win) = windows.get(&window_id) else {
            return ResponseV2::default();
        };
        win.session.plan_rows_v2(win.scope, observation)
    }

    fn forget_window(&mut self, window_id: u64) {
        if let Self::Active { windows, .. } = self {
            if let Some(mut win) = windows.remove(&window_id) {
                let _ = win.session.retire();
            }
        }
    }

    fn retire_all(&mut self) {
        if let Self::Active { windows, .. } = self {
            for win in windows.values_mut() {
                let _ = win.session.retire();
            }
            windows.clear();
        }
        *self = Self::Sealed;
    }
}

thread_local! {
    static SLOT_V2: RefCell<MultiWindowSlot> = const { RefCell::new(MultiWindowSlot::Empty) };
}

/// Prepare one authenticated package grant for all eligible regular windows on
/// this browser UI thread.
///
/// # Safety
/// `package` must reference `length` readable bytes and `digest` must reference
/// 32 readable bytes for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bms_prepare_runtime_tab_v2(
    package: *const u8,
    length: u32,
    digest: *const [u8; 32],
    profile: u64,
    lifetime: u64,
    max_stack_members: u32,
) -> u32 {
    SLOT_V2.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return 0;
        };
        let Ok(limit) = u16::try_from(max_stack_members) else {
            slot.retire_all();
            return 0;
        };
        if package.is_null() || digest.is_null() || !(1..=MAX_PACKAGE_BYTES).contains(&length) {
            slot.retire_all();
            return 0;
        }
        // SAFETY: bounded readable buffers are required by the trusted ABI.
        let bytes = unsafe { std::slice::from_raw_parts(package, length as usize) };
        let digest = unsafe { *digest };
        u32::from(slot.prepare(bytes, digest, profile, lifetime, limit))
    })
}

/// Evaluate a v2 tab-group frame for `window_id`. Passing `READY` admits a
/// dedicated session for that window; per-window failures retire only that window.
///
/// # Safety
/// `frame` must be null or point to a valid, initialized `FrameV2`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bms_runtime_tab_group_v2(
    window_id: u64,
    frame: *const FrameV2,
) -> Decision {
    SLOT_V2.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return Decision::effect(RESTORE, 0, 0, 0);
        };
        let Some(frame) = (unsafe { frame.as_ref() }) else {
            slot.forget_window(window_id);
            return Decision::effect(RESTORE, 0, 0, 0);
        };
        slot.groups(window_id, frame)
    })
}

/// Compute a v2 row-layout plan (up to 512 visible items, with compressed
/// overlap when crowded) for `window_id` and write it into `out`.
///
/// # Safety
/// `observation` and `out` must be valid pointers for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bms_runtime_tab_rows_v2(
    lifetime: u64,
    window_id: u64,
    observation: *const PolicyObservationV2,
    out: *mut ResponseV2,
) -> u32 {
    let Some(out_ref) = (unsafe { out.as_mut() }) else {
        return 0;
    };
    *out_ref = ResponseV2::default();
    let Some(obs_ref) = (unsafe { observation.as_ref() }) else {
        return 0;
    };
    SLOT_V2.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return 0;
        };
        *out_ref = slot.rows(lifetime, window_id, obs_ref);
        out_ref.accepted
    })
}

/// Release a single closed browser window without retiring other open windows.
#[unsafe(no_mangle)]
pub extern "C" fn bms_forget_runtime_window_v2(window_id: u64) {
    SLOT_V2.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            slot.forget_window(window_id);
        }
    });
}

/// Terminal revocation across all admitted windows.
#[unsafe(no_mangle)]
pub extern "C" fn bms_retire_runtime_tab_v2() {
    SLOT_V2.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            slot.retire_all();
        }
    });
}
