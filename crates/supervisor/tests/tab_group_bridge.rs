use bms_broker::{
    native_command_runtime::{RuntimeError, Scope},
    tab_group_values::{Decision, Frame, Item, AVAILABLE, CAPTURE_BYTES, DISABLE, READY, RESTORE},
};
use bms_sdk::pack_directory;
use bms_supervisor::{
    BridgeEndpoint, BridgeMessage, ProtocolError, Role, TabGroupBridge, TabGroupBridgeError,
};
use ring::digest::{digest, SHA256};
use std::path::Path;

const SCOPE: Scope = Scope {
    profile: 1,
    window: 2,
    target_generation: 3,
    private: false,
};
const SESSION: [u8; 16] = [17; 16];
const KEY: [u8; 32] = [23; 32];

fn bundle() -> (Vec<u8>, [u8; 32]) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../broker/tests/fixtures/tab-groups");
    let bytes = pack_directory(&path).unwrap();
    let hash = digest(&SHA256, &bytes).as_ref().try_into().unwrap();
    (bytes, hash)
}

fn pair() -> (TabGroupBridge, BridgeEndpoint) {
    let (bytes, hash) = bundle();
    (
        TabGroupBridge::admit(&bytes, Some(hash), SCOPE, true, SESSION, &KEY).unwrap(),
        BridgeEndpoint::new(Role::Adapter, SESSION, &KEY),
    )
}

fn capture() -> Frame {
    let mut tabs = [Item::default(); 128];
    tabs[0] = Item {
        id: 1,
        group: 0,
        flags: 0,
    };
    tabs[1] = Item {
        id: 2,
        group: 0,
        flags: 0,
    };
    Frame {
        version: 1,
        event: 5,
        lifetime: SCOPE.target_generation,
        revision: 1,
        at_ms: 0,
        flags: 3,
        count: 2,
        group_count: 0,
        active: 1,
        subject: 1,
        target: 2,
        hit: 1,
        remembered: 0,
        tabs,
        groups: [Item::default(); 128],
    }
}

fn send(host: &mut TabGroupBridge, adapter: &mut BridgeEndpoint, frame: Frame) -> Decision {
    let packet = adapter
        .encode_message(BridgeMessage::Capture(Box::new(frame)))
        .unwrap();
    let reply = host.receive(&packet).unwrap();
    match adapter.decode_message(&reply).unwrap() {
        BridgeMessage::Decision(decision) => decision,
        _ => panic!("expected authenticated policy decision"),
    }
}

fn ready_frame() -> Frame {
    let mut frame = Frame::from_wire(&[0; CAPTURE_BYTES]);
    frame.version = 1;
    frame.lifetime = SCOPE.target_generation;
    frame.event = READY;
    frame
}

fn ready(host: &mut TabGroupBridge, adapter: &mut BridgeEndpoint) {
    assert_eq!(
        send(host, adapter, ready_frame()),
        Decision::effect(AVAILABLE, 0, 0, 3)
    );
}

#[test]
fn runtime_selected_bundle_decides_authenticated_gesture_and_terminal_disable() {
    let (mut host, mut adapter) = pair();
    ready(&mut host, &mut adapter);
    let mut frame = capture();
    assert_eq!(send(&mut host, &mut adapter, frame).kind, 2);
    frame.at_ms = 250;
    frame.event = 6;
    assert_eq!(
        send(&mut host, &mut adapter, frame),
        Decision::effect(10, 1, 2, 0)
    );
    frame.event = DISABLE;
    assert_eq!(send(&mut host, &mut adapter, frame).kind, RESTORE);
    assert!(host.is_retired());
    assert_eq!(host.receive(&[]), Err(TabGroupBridgeError::Retired));
}

#[test]
fn replay_authentication_and_scope_fail_closed() {
    for case in 0..3 {
        let (mut host, mut adapter) = pair();
        ready(&mut host, &mut adapter);
        let mut frame = capture();
        if case == 2 {
            frame.lifetime += 1;
        }
        let mut packet = adapter
            .encode_message(BridgeMessage::Capture(Box::new(frame)))
            .unwrap();
        let expected = match case {
            0 => {
                host.receive(&packet).unwrap();
                TabGroupBridgeError::Protocol(ProtocolError::WrongSequence)
            }
            1 => {
                packet[32] ^= 1;
                TabGroupBridgeError::Protocol(ProtocolError::BadAuthentication)
            }
            _ => TabGroupBridgeError::CaptureRefused,
        };
        assert_eq!(host.receive(&packet), Err(expected));
        assert!(host.is_retired());
        assert_eq!(host.receive(&packet), Err(TabGroupBridgeError::Retired));
    }
}

#[test]
fn invalid_model_returns_authenticated_restore_not_a_mutation() {
    let (mut host, mut adapter) = pair();
    ready(&mut host, &mut adapter);
    let mut frame = capture();
    frame.tabs[0].id = 0;
    assert_eq!(send(&mut host, &mut adapter, frame).kind, RESTORE);
    assert!(host.is_retired());
}

#[test]
fn malformed_drag_and_invalid_no_hit_model_retire_authenticated_session() {
    for event in [5, 6] {
        for (hit, target, subject, bad_model) in [
            (99, 2, 1, true),
            (99, 2, 1, false),
            (0, 0, 1, true),
            (0, 0, 0, false),
            (0, 0, 99, false),
            (1, 0, 1, false),
            (1, 2, 0, false),
        ] {
            let (mut host, mut adapter) = pair();
            ready(&mut host, &mut adapter);
            let mut frame = capture();
            frame.event = event;
            frame.hit = hit;
            frame.target = target;
            frame.subject = subject;
            if bad_model {
                frame.tabs[0].id = 0;
            }
            assert_eq!(send(&mut host, &mut adapter, frame).kind, RESTORE);
            assert!(host.is_retired());
        }
    }
}

#[test]
fn ready_requires_canonical_model_free_payload() {
    for bad in [
        Frame {
            revision: 1,
            ..ready_frame()
        },
        Frame {
            flags: 1,
            ..ready_frame()
        },
        Frame {
            count: 129,
            ..ready_frame()
        },
        Frame {
            event: READY,
            ..capture()
        },
    ] {
        let (mut host, mut adapter) = pair();
        let packet = adapter
            .encode_message(BridgeMessage::Capture(Box::new(bad)))
            .unwrap();
        assert_eq!(
            host.receive(&packet),
            Err(TabGroupBridgeError::CaptureRefused)
        );
        assert!(host.is_retired());
    }
}

#[test]
fn callback_before_ready_or_duplicate_ready_is_terminal() {
    for duplicate in [false, true] {
        let (mut host, mut adapter) = pair();
        let mut frame = capture();
        if duplicate {
            ready(&mut host, &mut adapter);
            frame = ready_frame();
        }
        let packet = adapter
            .encode_message(BridgeMessage::Capture(Box::new(frame)))
            .unwrap();
        assert_eq!(
            host.receive(&packet),
            Err(TabGroupBridgeError::CaptureRefused)
        );
        assert!(host.is_retired());
    }
}

#[test]
fn admission_does_not_accept_an_unapproved_bundle_or_slot() {
    let (bytes, hash) = bundle();
    assert!(matches!(
        TabGroupBridge::admit(&bytes, Some([0; 32]), SCOPE, true, SESSION, &KEY),
        Err(TabGroupBridgeError::Admission(
            RuntimeError::ConsentRequired
        ))
    ));
    assert!(matches!(
        TabGroupBridge::admit(&bytes, Some(hash), SCOPE, false, SESSION, &KEY),
        Err(TabGroupBridgeError::Admission(RuntimeError::Refused))
    ));
}
