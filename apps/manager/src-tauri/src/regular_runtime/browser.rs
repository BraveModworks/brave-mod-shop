//! Asking the installed Brave to close and starting it again on Windows. The
//! supervisor verifies the exact executable; nothing is ever forced.
use super::assets::Pins;
use crate::{installer::running, Res};
use bms_supervisor::RuntimeTabPreview;
use std::io;

fn executable_pin(pins: &Pins) -> Res<[u8; 32]> {
    let text = pins.brave_sha256.as_bytes();
    if text.len() != 64 || !text.iter().all(u8::is_ascii_hexdigit) {
        return Err("native.runtimeUnavailable".into());
    }
    let mut digest = [0; 32];
    for (byte, pair) in digest.iter_mut().zip(text.as_chunks::<2>().0) {
        let digits = std::str::from_utf8(pair).map_err(|_| "native.runtimeUnavailable")?;
        *byte = u8::from_str_radix(digits, 16).map_err(|_| "native.runtimeUnavailable")?;
    }
    Ok(digest)
}

pub(super) fn running() -> io::Result<bool> {
    RuntimeTabPreview::regular_browser_running()
}

/// No Brave process, nor one of a previous session, is left.
pub(super) fn require_idle() -> io::Result<()> {
    RuntimeTabPreview::require_regular_recovery_idle()
}

pub(super) fn request_close(pins: Option<&Pins>) -> Res<()> {
    let pins = pins.ok_or("native.runtimeUnavailable")?;
    RuntimeTabPreview::with_regular_restart_target(
        executable_pin(pins)?,
        running::request_browser_close,
    )
    .map_err(|_| "native.closeBrave".into())
}

pub(super) fn reopen(pins: Option<&Pins>) -> Res<()> {
    let pins = pins.ok_or("native.runtimeUnavailable")?;
    RuntimeTabPreview::reopen_regular_stock(executable_pin(pins)?)
        .map_err(|_| "native.reopenFailed".into())
}
