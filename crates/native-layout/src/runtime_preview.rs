//! One-shot, UI-thread-local session for the trusted development adapter.
//! The controller must attest the peer, validate the package grant and
//! own the isolated strip before calling prepare. No mod calls this ABI.
use crate::{row_policy::PolicyObservation, tab_session::TabSession, Response};
use bms_broker::{
    native_command_runtime::Scope,
    tab_group_values::{Decision, Frame, AVAILABLE, READY, RESTORE},
};
use std::cell::RefCell;
#[cfg(windows)]
mod supervised;

const MAX_PACKAGE_BYTES: u32 = 512 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Prepared,
    Active,
    Retired,
}

struct UiSession {
    scope: Scope,
    session: TabSession,
    sequence: u64,
    phase: Phase,
}

impl UiSession {
    fn new(package: &[u8], digest: [u8; 32], scope: Scope) -> Option<Self> {
        let session = TabSession::admit(package, Some(digest), scope, true).ok()?;
        Some(Self {
            scope,
            session,
            sequence: 0,
            phase: Phase::Prepared,
        })
    }

    fn retire(&mut self) -> Decision {
        let _ = self.session.retire();
        self.phase = Phase::Retired;
        Decision::effect(RESTORE, 0, 0, 0)
    }

    fn groups(&mut self, frame: &Frame) -> Decision {
        if !frame.valid_header(self.scope.target_generation) {
            return self.retire();
        }
        match self.phase {
            Phase::Prepared if frame.valid_ready() => {
                self.phase = Phase::Active;
                Decision::effect(AVAILABLE, 0, 0, self.session.drag_presentation_flags())
            }
            Phase::Active if frame.event != READY => {
                let Some(sequence) = self.sequence.checked_add(1) else {
                    return self.retire();
                };
                self.sequence = sequence;
                match self.session.plan_groups(frame, sequence) {
                    Some(decision) if decision.kind != RESTORE => decision,
                    _ => self.retire(),
                }
            }
            _ => self.retire(),
        }
    }

    fn rows(&mut self, lifetime: u64, observation: &PolicyObservation) -> Response {
        if lifetime != self.scope.target_generation {
            self.retire();
            return Response::default();
        }
        if self.phase != Phase::Active {
            return Response::default();
        }
        self.session.plan_rows(self.scope, observation)
    }
}

#[derive(Default)]
enum Slot {
    #[default]
    Empty,
    Bound(Box<UiSession>),
    Sealed,
}

impl Slot {
    fn prepare(&mut self, bytes: &[u8], digest: [u8; 32], scope: Scope) -> bool {
        if !matches!(self, Self::Empty) {
            self.retire();
            return false;
        }
        match UiSession::new(bytes, digest, scope) {
            Some(session) => {
                *self = Self::Bound(Box::new(session));
                true
            }
            None => {
                *self = Self::Sealed;
                false
            }
        }
    }

    fn retire(&mut self) {
        if let Self::Bound(session) = self {
            session.retire();
        }
        *self = Self::Sealed;
    }
}

thread_local! {
    static SLOT: RefCell<Slot> = const { RefCell::new(Slot::Empty) };
}

/// Prepare the single approved policy for this isolated UI thread. Scope
/// tokens are assigned by the trusted controller, not package content.
/// A successful return is NOT authorization to apply native effects.
///
/// # Safety
/// The trusted caller supplies readable, initialized package bytes and a
/// 32-byte approval digest for the entire call. Neither buffer is retained.
/// The caller must have already authenticated the grant and the peer and
/// verified exclusive regular-strip ownership; this is not a guest API.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bms_prepare_runtime_tab_v1(
    package: *const u8,
    length: u32,
    digest: *const [u8; 32],
    profile: u64,
    window: u64,
    lifetime: u64,
) -> u32 {
    SLOT.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return 0;
        };
        if package.is_null() || digest.is_null() || !(1..=MAX_PACKAGE_BYTES).contains(&length) {
            slot.retire();
            return 0;
        }
        // SAFETY: bounded readable buffers are required by the trusted ABI.
        let bytes = unsafe { std::slice::from_raw_parts(package, length as usize) };
        let digest = unsafe { *digest };
        let scope = Scope {
            profile,
            window,
            target_generation: lifetime,
            private: false,
        };
        u32::from(slot.prepare(bytes, digest, scope))
    })
}

/// No group decisions before canonical READY. Malformed or terminal
/// captures retire both geometry and group authority on this thread.
#[unsafe(no_mangle)]
pub extern "C" fn bms_runtime_tab_group_v1(frame: Frame) -> Decision {
    SLOT.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return Decision::effect(RESTORE, 0, 0, 0);
        };
        match &mut *slot {
            Slot::Bound(session) => session.groups(&frame),
            _ => Decision::effect(RESTORE, 0, 0, 0),
        }
    })
}

/// Value-only layout planning for the same package and admitted lifetime.
#[unsafe(no_mangle)]
pub extern "C" fn bms_runtime_tab_rows_v1(
    lifetime: u64,
    observation: PolicyObservation,
) -> Response {
    SLOT.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return Response::default();
        };
        match &mut *slot {
            Slot::Bound(session) => session.rows(lifetime, &observation),
            _ => Response::default(),
        }
    })
}

/// Terminal revocation. The native controller must independently restore
/// and verify stock, or stop its owned preview if restoration is uncertain.
#[unsafe(no_mangle)]
pub extern "C" fn bms_retire_runtime_tab_v1() {
    SLOT.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            slot.retire();
        }
    });
}
