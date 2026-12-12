use super::*;
use crate::runtime_tab_adapter::{exchange, RuntimeTabAction};
use bms_broker::native_command_runtime::Scope;
use ring::digest::{digest, SHA256};
use std::{io::Cursor, path::Path};

#[derive(Default)]
struct Stream {
    incoming: Cursor<Vec<u8>>,
    outgoing: Vec<u8>,
    eof_error: Option<io::ErrorKind>,
}
impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.incoming.read(buf)?;
        match self.eof_error {
            Some(kind) if count == 0 && !buf.is_empty() => Err(io::Error::from(kind)),
            _ => Ok(count),
        }
    }
}
impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.outgoing.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn fixture() -> (Vec<u8>, TabPackageOffer) {
    let bytes = bms_sdk::pack_directory(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../broker/tests/fixtures/tab-groups"),
    )
    .unwrap();
    let hash = digest(&SHA256, &bytes).as_ref().try_into().unwrap();
    let scope = Scope {
        profile: 1,
        window: 2,
        target_generation: 19,
        private: false,
    };
    let offer = TabPackageOffer::new(&bytes, hash, scope, true).unwrap();
    (bytes, offer)
}

fn encoded(bytes: &[u8], offer: TabPackageOffer) -> Vec<u8> {
    let mut host = RuntimeTabChannel::host(Stream::default()).unwrap();
    host.send(Control::Ping).unwrap();
    host.send_package(offer, bytes).unwrap();
    host.send(Control::Activate).unwrap();
    host.stream.outgoing
}

fn adapter(wire: Vec<u8>) -> RuntimeTabChannel<Stream> {
    RuntimeTabChannel::adapter(Stream {
        incoming: Cursor::new(wire),
        ..Stream::default()
    })
    .unwrap()
}

#[test]
fn delivers_exact_package_scope_and_ordered_control() {
    let (bytes, offer) = fixture();
    let mut peer = adapter(encoded(&bytes, offer));
    peer.expect(Control::Ping).unwrap();
    let grant = peer.receive_package().unwrap();
    assert_eq!(grant.offer, offer);
    assert_eq!(grant.bytes, bytes);
    peer.expect(Control::Activate).unwrap();
}

#[test]
fn tampering_or_truncating_package_never_authorizes_activation() {
    let (bytes, offer) = fixture();
    let wire = encoded(&bytes, offer);
    let package_offset = 48 + FRAME_LEN + FRAME_LEN + OFFER_BYTES;
    for offset in [
        48 + FRAME_LEN + 32,
        package_offset,
        package_offset + bytes.len() - 1,
    ] {
        let mut changed = wire.clone();
        changed[offset] ^= 1;
        let mut peer = adapter(changed);
        peer.expect(Control::Ping).unwrap();
        assert!(peer.receive_package().is_err());
        assert!(peer.endpoint.is_closed());
        assert!(peer.expect(Control::Activate).is_err());
    }
    let mut peer = adapter(wire[..package_offset + bytes.len() - 1].to_vec());
    peer.expect(Control::Ping).unwrap();
    assert!(peer.receive_package().is_err());
    assert!(peer.endpoint.is_closed());
}

#[test]
fn refused_package_does_not_consume_a_grant_or_send_bytes() {
    let (bytes, offer) = fixture();
    let mut host = RuntimeTabChannel::host(Stream::default()).unwrap();
    assert!(host.send_package(offer, &bytes[..bytes.len() - 1]).is_err());
    assert_eq!(host.stream.outgoing.len(), 48);
    assert!(host.send(Control::Activate).is_err());
}

#[derive(Debug, PartialEq, Eq)]
enum Callback {
    Activate,
    Restore,
}

fn prepared_host(
    bytes: &[u8],
    offer: TabPackageOffer,
    activation: Control,
    stop: Option<Control>,
) -> RuntimeTabChannel<Stream> {
    let mut host = RuntimeTabChannel::host(Stream::default()).unwrap();
    host.send(Control::Ping).unwrap();
    host.send_package(offer, bytes).unwrap();
    host.send(activation).unwrap();
    if let Some(stop) = stop {
        host.send(stop).unwrap();
    }
    host
}

fn exercise_callbacks(
    host: &mut RuntimeTabChannel<Stream>,
    bytes: &[u8],
    offer: TabPackageOffer,
    startup_ok: bool,
    restore_ok: bool,
    eof_error: Option<io::ErrorKind>,
) -> (io::Result<()>, Vec<Callback>) {
    let mut peer = adapter(std::mem::take(&mut host.stream.outgoing));
    peer.stream.eof_error = eof_error;
    let mut callbacks = Vec::new();
    let result = exchange(&mut peer, |action| match action {
        RuntimeTabAction::Activate {
            offer: received,
            bytes: received_bytes,
        } => {
            assert_eq!(received, offer);
            assert_eq!(received_bytes, bytes);
            callbacks.push(Callback::Activate);
            startup_ok
        }
        RuntimeTabAction::Restore => {
            callbacks.push(Callback::Restore);
            restore_ok
        }
    });
    host.stream.incoming = Cursor::new(peer.stream.outgoing);
    (result, callbacks)
}

fn assert_replies(host: &mut RuntimeTabChannel<Stream>, expected: &[Control]) {
    for &control in expected {
        host.expect(control).unwrap();
    }
    assert_eq!(
        host.stream.incoming.position(),
        host.stream.incoming.get_ref().len() as u64,
        "unexpected extra lifecycle acknowledgment"
    );
}

#[test]
fn successful_exchange_acknowledges_start_and_verified_restore() {
    let (bytes, offer) = fixture();
    let mut host = prepared_host(&bytes, offer, Control::Activate, Some(Control::Stop));
    let (result, callbacks) = exercise_callbacks(&mut host, &bytes, offer, true, true, None);
    result.unwrap();
    assert_eq!(callbacks, [Callback::Activate, Callback::Restore]);
    assert_replies(
        &mut host,
        &[
            Control::Ready,
            Control::Pong,
            Control::Ready,
            Control::Stopped,
        ],
    );
}

#[test]
fn failed_startup_attempts_restore_without_acknowledging_start_or_stop() {
    let (bytes, offer) = fixture();
    for restore_ok in [true, false] {
        let mut host = prepared_host(&bytes, offer, Control::Activate, Some(Control::Stop));
        let (result, callbacks) =
            exercise_callbacks(&mut host, &bytes, offer, false, restore_ok, None);
        assert!(result.is_err());
        assert_eq!(callbacks, [Callback::Activate, Callback::Restore]);
        assert_replies(&mut host, &[Control::Ready, Control::Pong]);
    }
}

#[test]
fn wrong_stop_disconnect_and_timeout_restore_without_acknowledging_stop() {
    let (bytes, offer) = fixture();
    for (stop, eof_error) in [
        (Some(Control::Ping), None),
        (None, None),
        (None, Some(io::ErrorKind::TimedOut)),
    ] {
        let mut host = prepared_host(&bytes, offer, Control::Activate, stop);
        let (result, callbacks) =
            exercise_callbacks(&mut host, &bytes, offer, true, true, eof_error);
        let expected_error = eof_error.unwrap_or(if stop.is_some() {
            io::ErrorKind::Other
        } else {
            io::ErrorKind::UnexpectedEof
        });
        assert_eq!(result.unwrap_err().kind(), expected_error);
        assert_eq!(callbacks, [Callback::Activate, Callback::Restore]);
        assert_replies(&mut host, &[Control::Ready, Control::Pong, Control::Ready]);
    }
}

#[test]
fn failed_restore_never_acknowledges_stop() {
    let (bytes, offer) = fixture();
    let mut host = prepared_host(&bytes, offer, Control::Activate, Some(Control::Stop));
    let (result, callbacks) = exercise_callbacks(&mut host, &bytes, offer, true, false, None);
    assert!(result.is_err());
    assert_eq!(callbacks, [Callback::Activate, Callback::Restore]);
    assert_replies(&mut host, &[Control::Ready, Control::Pong, Control::Ready]);
}

#[cfg(all(windows, feature = "isolated-tab-preview"))]
#[test]
fn stalled_authenticated_stop_expires_before_session_lease() -> io::Result<()> {
    use crate::activation_pipe::{ActivationPipe, LeaseClock};
    use std::{
        rc::Rc,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    let (random, mut unused) = crate::generate_material().unwrap();
    unused.fill(0);
    let token: [u8; 32] = format!("{:032x}", u128::from_be_bytes(random))
        .into_bytes()
        .try_into()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let server = ActivationPipe::create(&token, deadline)?
        .with_lease_clock(Rc::new(LeaseClock::new(now, now + 30)?))?;
    let peer = ActivationPipe::connect(&token, deadline)?;
    server.accept()?;
    let mut host = RuntimeTabChannel::host(server)?;
    let mut peer = RuntimeTabChannel::adapter(peer)?;

    // The peer remains connected but does not send its restoration acknowledgment.
    let stop_deadline = Instant::now() + Duration::from_millis(250);
    let error = host.stop_by(stop_deadline).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(Instant::now() < deadline);
    assert!(host.endpoint.is_closed());
    peer.expect(Control::Stop)?;
    Ok(())
}

#[test]
fn invalid_grant_or_activation_never_invokes_native_callbacks() {
    let (bytes, offer) = fixture();
    for tamper in [false, true] {
        let mut host = prepared_host(
            &bytes,
            offer,
            if tamper {
                Control::Activate
            } else {
                Control::Stop
            },
            None,
        );
        if tamper {
            let package_offset = 48 + FRAME_LEN + FRAME_LEN + OFFER_BYTES;
            host.stream.outgoing[package_offset] ^= 1;
        }
        let (result, callbacks) = exercise_callbacks(&mut host, &bytes, offer, true, true, None);
        assert!(result.is_err());
        assert!(callbacks.is_empty());
        assert_replies(&mut host, &[Control::Ready, Control::Pong]);
    }
}
