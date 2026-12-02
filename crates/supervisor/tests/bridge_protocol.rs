use bms_supervisor::{generate_material, BridgeEndpoint, Control, ProtocolError, Role, FRAME_LEN};
use ring::hmac;

const SESSION: [u8; 16] = [17; 16];
const KEY: [u8; 32] = [23; 32];
fn pair() -> (BridgeEndpoint, BridgeEndpoint) {
    (
        BridgeEndpoint::new(Role::Host, SESSION, &KEY),
        BridgeEndpoint::new(Role::Adapter, SESSION, &KEY),
    )
}
fn resign(frame: &mut [u8; FRAME_LEN]) {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &KEY);
    let tag = hmac::sign(&key, &frame[..32]);
    frame[32..].copy_from_slice(tag.as_ref());
}
#[test]
fn exchanges_ordered_fixed_control_messages() {
    let (mut host, mut adapter) = pair();
    for message in [
        Control::Ready,
        Control::Pong,
        Control::Fault,
        Control::Stopped,
    ] {
        assert_eq!(host.decode(&adapter.encode(message).unwrap()), Ok(message));
    }
    for message in [Control::Ping, Control::Stop] {
        assert_eq!(adapter.decode(&host.encode(message).unwrap()), Ok(message));
    }
    assert!(!host.is_closed());
    assert!(!adapter.is_closed());
}
#[test]
fn generated_material_is_fresh_and_interoperable() {
    let (session, key) = generate_material().unwrap();
    let (other_session, other_key) = generate_material().unwrap();
    assert_ne!(session, other_session);
    assert_ne!(key, other_key);
    let mut host = BridgeEndpoint::new(Role::Host, session, &key);
    let mut adapter = BridgeEndpoint::new(Role::Adapter, session, &key);
    assert_eq!(
        host.decode(&adapter.encode(Control::Ready).unwrap()),
        Ok(Control::Ready)
    );
}
#[test]
fn bit_flip_in_every_header_or_tag_byte_is_rejected() {
    let (_, mut adapter) = pair();
    let original = adapter.encode(Control::Ready).unwrap();
    for i in 0..FRAME_LEN {
        let (mut host, _) = pair();
        let mut frame = original;
        frame[i] ^= 1;
        assert_eq!(host.decode(&frame), Err(ProtocolError::BadAuthentication));
        assert!(host.is_closed());
        assert_eq!(host.decode(&original), Err(ProtocolError::Closed));
    }
}
#[test]
fn rejects_wrong_key_and_old_session() {
    let (_, mut adapter) = pair();
    let frame = adapter.encode(Control::Ready).unwrap();
    let mut host = BridgeEndpoint::new(Role::Host, SESSION, &[24; 32]);
    assert_eq!(host.decode(&frame), Err(ProtocolError::BadAuthentication));
    let mut host = BridgeEndpoint::new(Role::Host, [18; 16], &KEY);
    assert_eq!(host.decode(&frame), Err(ProtocolError::WrongSession));
}
#[test]
fn rejects_replay_gap_and_reflection() {
    let (mut host, mut adapter) = pair();
    let first = adapter.encode(Control::Ready).unwrap();
    let second = adapter.encode(Control::Pong).unwrap();
    assert_eq!(host.decode(&first), Ok(Control::Ready));
    assert_eq!(host.decode(&first), Err(ProtocolError::WrongSequence));
    assert_eq!(host.decode(&second), Err(ProtocolError::Closed));
    let (mut host, _) = pair();
    assert_eq!(host.decode(&second), Err(ProtocolError::WrongSequence));
    let (mut host, _) = pair();
    let frame = host.encode(Control::Ping).unwrap();
    assert_eq!(host.decode(&frame), Err(ProtocolError::WrongDirection));
}
#[test]
fn rejects_authenticated_invalid_headers_and_control_direction() {
    let (_, mut adapter) = pair();
    let original = adapter.encode(Control::Ready).unwrap();
    for (index, value, error) in [
        (0, 0, ProtocolError::BadHeader),
        (4, 2, ProtocolError::BadHeader),
        (7, 1, ProtocolError::BadHeader),
        (6, 99, ProtocolError::UnknownControl),
        (6, Control::Ping as u8, ProtocolError::WrongDirection),
    ] {
        let (mut host, _) = pair();
        let mut frame = original;
        frame[index] = value;
        resign(&mut frame);
        assert_eq!(host.decode(&frame), Err(error));
    }
}
#[test]
fn invalid_lengths_close_endpoint() {
    let (_, mut adapter) = pair();
    let frame = adapter.encode(Control::Ready).unwrap();
    for len in 0..FRAME_LEN {
        let (mut host, _) = pair();
        assert_eq!(host.decode(&frame[..len]), Err(ProtocolError::BadLength));
        assert!(host.is_closed());
    }
    let (mut host, _) = pair();
    assert_eq!(
        host.decode(&[0; FRAME_LEN + 1]),
        Err(ProtocolError::BadLength)
    );
}
#[test]
fn wrong_send_direction_and_explicit_close_are_terminal() {
    let (mut host, mut adapter) = pair();
    assert_eq!(
        host.encode(Control::Ready),
        Err(ProtocolError::WrongDirection)
    );
    assert_eq!(host.encode(Control::Ping), Err(ProtocolError::Closed));
    adapter.close();
    assert_eq!(adapter.encode(Control::Ready), Err(ProtocolError::Closed));
}
