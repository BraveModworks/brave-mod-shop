//! Adapter side of the isolated, bounded, authenticated preview lifecycle.
#[cfg(all(windows, feature = "isolated-tab-preview"))]
use crate::{activation_pipe::ActivationPipe, stock_process::peer_attestation::PeerProcess};
use crate::{runtime_tab_channel::RuntimeTabChannel, Control, TabPackageOffer};
use std::io;
#[cfg(all(windows, feature = "isolated-tab-preview"))]
use std::time::{Duration, Instant};

pub enum RuntimeTabAction<'a> {
    Activate {
        offer: TabPackageOffer,
        bytes: &'a [u8],
    },
    Restore,
}

/// Run on the trusted adapter's blocking worker. The caller must pin the
/// independently reviewed supervisor image and dispatch the callback to its
/// actual owning UI thread. Report true only after successful native startup
/// or verified restoration. This function never launches or injects code.
#[cfg(all(windows, feature = "isolated-tab-preview"))]
pub fn run_runtime_tab_adapter(
    token: &[u8; 32],
    expected_pid: u32,
    trusted_supervisor_sha256: [u8; 32],
    apply: impl FnMut(RuntimeTabAction<'_>) -> bool,
) -> io::Result<()> {
    run_bounded_adapter(
        token,
        expected_pid,
        trusted_supervisor_sha256,
        apply,
        Duration::from_secs(300),
    )
}

/// Separate first-party regular-profile worker. Same authenticated transport
/// and exact supervisor identity, for as long as an ordinary browser stays open.
#[cfg(all(windows, feature = "regular-profile-preview"))]
pub fn run_regular_runtime_tab_adapter(
    token: &[u8; 32],
    expected_pid: u32,
    trusted_supervisor_sha256: [u8; 32],
    apply: impl FnMut(RuntimeTabAction<'_>) -> bool,
) -> io::Result<()> {
    run_bounded_adapter(
        token,
        expected_pid,
        trusted_supervisor_sha256,
        apply,
        crate::REGULAR_PROFILE_LIMIT + Duration::from_secs(60),
    )
}

#[cfg(all(windows, feature = "isolated-tab-preview"))]
fn run_bounded_adapter(
    token: &[u8; 32],
    expected_pid: u32,
    trusted_supervisor_sha256: [u8; 32],
    apply: impl FnMut(RuntimeTabAction<'_>) -> bool,
    timeout: Duration,
) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    let pipe = ActivationPipe::connect(token, deadline)?;
    if pipe.peer_pid()? != expected_pid || expected_pid == 0 {
        return Err(io::Error::other("supervisor pipe peer PID differs"));
    }
    let peer = PeerProcess::open(expected_pid)?;
    let _program = peer.verify_pinned_program(trusted_supervisor_sha256, deadline)?;
    if !peer.live() || pipe.peer_pid()? != expected_pid {
        return Err(io::Error::other("attested supervisor peer changed"));
    }
    let mut channel = RuntimeTabChannel::adapter(pipe)?;
    exchange(&mut channel, apply)
}

pub(crate) fn exchange<T: io::Read + io::Write>(
    channel: &mut RuntimeTabChannel<T>,
    mut apply: impl FnMut(RuntimeTabAction<'_>) -> bool,
) -> io::Result<()> {
    channel.send(Control::Ready)?;
    channel.expect(Control::Ping)?;
    channel.send(Control::Pong)?;
    let grant = channel.receive_package()?;
    channel.expect(Control::Activate)?;
    if !apply(RuntimeTabAction::Activate {
        offer: grant.offer,
        bytes: &grant.bytes,
    }) {
        let _ = apply(RuntimeTabAction::Restore);
        return Err(io::Error::other("native runtime startup refused"));
    }
    let stop = channel
        .send(Control::Ready)
        .and_then(|()| channel.expect(Control::Stop));
    // Disconnect, timeout, malformed control and explicit stop all revoke.
    let restored = apply(RuntimeTabAction::Restore);
    stop?;
    if !restored {
        return Err(io::Error::other(
            "native stock restoration was not verified",
        ));
    }
    channel.send(Control::Stopped)
}
