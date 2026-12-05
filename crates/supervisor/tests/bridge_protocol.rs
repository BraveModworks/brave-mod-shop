use bms_broker::tab_group_values::{Decision, Frame, Item, CAPTURE_BYTES, DECISION_BYTES};
use bms_supervisor::{
    generate_material, BridgeEndpoint, BridgeMessage, Control, ProtocolError, Role, FRAME_LEN,
};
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

#[test]
fn tab_group_frame_authenticates_the_whole_model_and_shares_control_sequence() {
    let (mut host, mut adapter) = pair();
    let capture = Frame {
        version: 1,
        event: 5,
        lifetime: 8,
        revision: 1,
        at_ms: 37,
        flags: 3,
        count: 2,
        group_count: 0,
        active: 1,
        subject: 1,
        target: 2,
        hit: 1,
        remembered: 0,
        tabs: [Item::default(); 128],
        groups: [Item::default(); 128],
    };
    let ready = adapter.encode(Control::Ready).unwrap();
    let packet = adapter
        .encode_message(BridgeMessage::Capture(Box::new(capture)))
        .unwrap();
    assert_eq!(packet.len(), FRAME_LEN + CAPTURE_BYTES);
    assert_eq!(host.decode(&ready), Ok(Control::Ready));
    assert!(
        matches!(host.decode_message(&packet), Ok(BridgeMessage::Capture(frame)) if *frame == capture)
    );
    let expected = Decision::effect(3, 0, 0, 0);
    let reply = host
        .encode_message(BridgeMessage::Decision(expected))
        .unwrap();
    assert_eq!(reply.len(), FRAME_LEN + DECISION_BYTES);
    assert!(
        matches!(adapter.decode_message(&reply), Ok(BridgeMessage::Decision(value)) if value == expected)
    );
    assert!(matches!(
        host.decode_message(&packet),
        Err(ProtocolError::WrongSequence)
    ));
    assert!(host.is_closed());

    for offset in [32, 63, FRAME_LEN + CAPTURE_BYTES - 1] {
        let (mut host, _) = pair();
        host.decode(&ready).unwrap();
        let mut modified = packet.clone();
        modified[offset] ^= 1;
        assert!(matches!(
            host.decode_message(&modified),
            Err(ProtocolError::BadAuthentication)
        ));
        assert!(host.is_closed());
    }

    let (mut host, _) = pair();
    assert!(matches!(
        host.encode_message(BridgeMessage::Capture(Box::new(capture))),
        Err(ProtocolError::WrongDirection)
    ));
}
