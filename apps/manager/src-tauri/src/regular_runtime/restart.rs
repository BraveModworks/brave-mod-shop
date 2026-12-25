//! Bounded, consented restart of the installed stock browser. No force-close
//! or native activation authority is added here.
use super::{assets::Pins, Progress, Step};
use crate::{installer::running, Res};
use bms_supervisor::RuntimeTabPreview;
use std::{thread, time::Duration};

// Each check is one process snapshot. Polling often keeps a normal restart
// from idling for most of a tick after Brave has already closed.
pub(super) const POLL: Duration = Duration::from_millis(50);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) const fn retries(timeout: Duration) -> usize {
    (timeout.as_millis() / POLL.as_millis()) as usize
}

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

pub(super) fn validate_build(pins: &Pins) -> Res<()> {
    RuntimeTabPreview::verify_regular_restart_build(
        &pins.version,
        executable_pin(pins)?,
        &pins.chrome_sha256,
    )
    .map_err(|_| "native.unsupportedBuild".into())
}

pub(super) fn wait_until(
    mut ready: impl FnMut() -> bool,
    retries: usize,
    mut wait: impl FnMut(),
) -> bool {
    for _ in 0..retries {
        if ready() {
            return true;
        }
        wait();
    }
    ready()
}

fn close_then_wait(
    was_running: bool,
    request: impl FnOnce() -> Res<()>,
    idle: impl FnOnce() -> bool,
) -> Res<bool> {
    if was_running {
        request()?;
    }
    if !idle() {
        return Err("native.closeBrave".into());
    }
    Ok(was_running)
}

/// Called only after explicit restart consent and while the preview-store
/// owner serializes the operation. A background process or another Brave
/// installation can block the restart; neither is forcibly terminated.
pub(super) fn close(pins: Option<&Pins>, progress: Progress<'_>) -> Res<bool> {
    let running = RuntimeTabPreview::regular_browser_running().map_err(|_| "native.closeBrave")?;
    close_then_wait(
        running,
        || {
            let pins = pins.ok_or("native.runtimeUnavailable")?;
            progress(Step::Closing);
            RuntimeTabPreview::with_regular_restart_target(
                executable_pin(pins)?,
                running::request_browser_close,
            )
            .map_err(|_| "native.closeBrave".into())
        },
        || {
            wait_until(
                || RuntimeTabPreview::require_regular_recovery_idle().is_ok(),
                retries(CLOSE_TIMEOUT),
                || thread::sleep(POLL),
            )
        },
    )
}

pub(super) fn require_idle(at_sign_in: bool) -> Res<()> {
    RuntimeTabPreview::require_regular_recovery_idle().map_err(|_| {
        if at_sign_in {
            "startup.alreadyRunning"
        } else {
            "native.closeBrave"
        }
        .into()
    })
}

pub(super) fn reopen(was_running: bool, pins: Option<&Pins>, progress: Progress<'_>) -> Res<()> {
    if was_running {
        let pins = pins.ok_or("native.runtimeUnavailable")?;
        progress(Step::Launching);
        RuntimeTabPreview::reopen_regular_stock(executable_pin(pins)?)
            .map_err(|_| "native.reopenFailed")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn already_closed_browser_is_not_closed_again() {
        assert_eq!(
            close_then_wait(false, || panic!("unexpected close"), || true),
            Ok(false)
        );
    }

    #[test]
    fn running_browser_is_closed_before_idle_is_checked() {
        let requested = Cell::new(false);
        assert_eq!(
            close_then_wait(
                true,
                || {
                    requested.set(true);
                    Ok(())
                },
                || requested.get(),
            ),
            Ok(true)
        );
    }

    #[test]
    fn failed_close_or_nonidle_browser_prevents_relaunch() {
        assert_eq!(
            close_then_wait(true, || Err("refused".into()), || panic!("unexpected wait")),
            Err("refused".into())
        );
        assert_eq!(
            close_then_wait(true, || Ok(()), || false),
            Err("native.closeBrave".into())
        );
    }

    #[test]
    fn wait_is_bounded_and_can_finish_early() {
        let ticks = Cell::new(0);
        assert!(!wait_until(|| false, 4, || ticks.set(ticks.get() + 1)));
        assert_eq!(ticks.get(), 4);
        ticks.set(0);
        assert!(wait_until(
            || ticks.get() == 2,
            4,
            || ticks.set(ticks.get() + 1)
        ));
        assert_eq!(ticks.get(), 2);
    }
}
