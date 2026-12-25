//! Trusted callback bridge for separately admitted first-party preview modes.
use bms_supervisor::{run_runtime_tab_adapter, RuntimeTabAction};
use std::ffi::c_void;

type Notify =
    unsafe extern "C" fn(*mut c_void, u32, *const u8, u32, *const u8, u64, u64, u64) -> i32;
#[cfg(feature = "regular-profile-preview")]
type NotifyV2 =
    unsafe extern "C" fn(*mut c_void, u32, *const u8, u32, *const u8, u64, u64, u64, u32) -> i32;

/// # Safety
/// Both array pointers must reference initialized 32-byte arrays. The native
/// caller keeps the opaque context and callback valid until this blocking
/// call returns. The callback borrows package buffers only for the call;
/// copy them before scheduling work beyond its lifetime.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bms_supervised_runtime_tab_v1(
    token: *const [u8; 32],
    pid: u32,
    sha256: *const [u8; 32],
    context: *mut c_void,
    notify: Option<Notify>,
) -> i32 {
    // SAFETY: the exported ABI's caller supplies the bounded readable inputs.
    unsafe { run_supervised(token, pid, sha256, context, notify, false) }
}

/// Separate regular-profile developer worker. The caller must enforce the
/// regular-profile admission, exact pins and owning UI thread.
///
/// # Safety
/// The pointers and callback have the same lifetime and validity requirements
/// as bms_supervised_runtime_tab_v1.
#[cfg(feature = "regular-profile-preview")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bms_supervised_regular_tab_v1(
    token: *const [u8; 32],
    pid: u32,
    sha256: *const [u8; 32],
    context: *mut c_void,
    notify: Option<Notify>,
) -> i32 {
    // SAFETY: the exported ABI's caller supplies the bounded readable inputs.
    unsafe { run_supervised(token, pid, sha256, context, notify, true) }
}

/// Expanded v2 regular-profile worker that forwards the authenticated
/// `max_stack_members` setting override alongside the exact package grant.
///
/// # Safety
/// Same pointer, lifetime, and owning-UI-thread requirements as
/// `bms_supervised_regular_tab_v1`.
#[cfg(feature = "regular-profile-preview")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bms_supervised_regular_tab_v2(
    token: *const [u8; 32],
    pid: u32,
    sha256: *const [u8; 32],
    context: *mut c_void,
    notify: Option<NotifyV2>,
) -> i32 {
    let (Some(token), Some(sha256), Some(notify)) = (
        unsafe { token.as_ref() },
        unsafe { sha256.as_ref() },
        notify,
    ) else {
        return 0;
    };
    let apply = |action: RuntimeTabAction<'_>| match action {
        RuntimeTabAction::Activate { offer, bytes } => {
            let digest = offer.digest();
            let scope = offer.scope();
            // SAFETY: the trusted callback and its context remain live;
            // digest and bytes are valid throughout the synchronous call.
            unsafe {
                notify(
                    context,
                    1,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                    digest.as_ptr(),
                    scope.profile,
                    scope.window,
                    scope.target_generation,
                    u32::from(offer.max_stack_members()),
                ) == 1
            }
        }
        RuntimeTabAction::Restore => unsafe {
            notify(
                context,
                2,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                0,
                0,
                0,
            ) == 1
        },
    };
    i32::from(bms_supervisor::run_regular_runtime_tab_adapter(token, pid, *sha256, apply).is_ok())
}

unsafe fn run_supervised(
    token: *const [u8; 32],
    pid: u32,
    sha256: *const [u8; 32],
    context: *mut c_void,
    notify: Option<Notify>,
    regular: bool,
) -> i32 {
    let (Some(token), Some(sha256), Some(notify)) = (
        unsafe { token.as_ref() },
        unsafe { sha256.as_ref() },
        notify,
    ) else {
        return 0;
    };
    let apply = |action: RuntimeTabAction<'_>| {
        match action {
            RuntimeTabAction::Activate { offer, bytes } => {
                let digest = offer.digest();
                let scope = offer.scope();
                // SAFETY: the trusted callback and its context remain live;
                // digest and bytes are valid throughout the synchronous call.
                unsafe {
                    notify(
                        context,
                        1,
                        bytes.as_ptr(),
                        bytes.len() as u32,
                        digest.as_ptr(),
                        scope.profile,
                        scope.window,
                        scope.target_generation,
                    ) == 1
                }
            }
            RuntimeTabAction::Restore => unsafe {
                notify(context, 2, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 1
            },
        }
    };
    if regular {
        #[cfg(feature = "regular-profile-preview")]
        return i32::from(
            bms_supervisor::run_regular_runtime_tab_adapter(token, pid, *sha256, apply).is_ok(),
        );
        #[cfg(not(feature = "regular-profile-preview"))]
        return 0;
    }
    i32::from(run_runtime_tab_adapter(token, pid, *sha256, apply).is_ok())
}
