use bms_broker::native_command_runtime::{
    CommandPort, CommandRuntime, Dispatch, NativeActivation, RuntimeError, Scope,
};
use bms_sdk::{
    commands::{Activation, CommandAction, CommandButton, Placement},
    pack_directory,
};
use ring::digest::{digest, SHA256};
use std::{collections::VecDeque, path::Path};

const SCOPE: Scope = Scope {
    profile: 1,
    window: 2,
    target_generation: 3,
    private: false,
};

#[derive(Default)]
struct Port {
    calls: Vec<(NativeActivation, CommandAction)>,
    answers: VecDeque<Dispatch>,
}

impl CommandPort for Port {
    fn dispatch_if_current(&mut self, event: NativeActivation, action: CommandAction) -> Dispatch {
        self.calls.push((event, action));
        self.answers.pop_front().unwrap_or(Dispatch::Executed)
    }
}

fn bundle(name: &str) -> Vec<u8> {
    pack_directory(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../sdk/examples")
            .join(name),
    )
    .unwrap()
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    digest(&SHA256, bytes).as_ref().try_into().unwrap()
}

fn commands() -> CommandRuntime {
    let bytes = bundle("chrome-commands");
    CommandRuntime::from_approved_bytes(&bytes, Some(sha(&bytes)), SCOPE).unwrap()
}

fn click(runtime: &CommandRuntime, id: u64) -> NativeActivation {
    NativeActivation {
        profile: SCOPE.profile,
        event: Activation {
            session: runtime.token(),
            window: SCOPE.window,
            target_generation: SCOPE.target_generation,
            event_id: id,
            button: CommandButton {
                action: CommandAction::ZoomIn,
                placement: Placement::Toolbar,
            },
            private: false,
            user_gesture: true,
            native_enabled: true,
        },
    }
}

#[test]
fn exact_digest_kind_and_valid_scope_are_required() {
    let bytes = bundle("chrome-commands");
    for approved in [None, Some([0; 32])] {
        assert!(matches!(
            CommandRuntime::from_approved_bytes(&bytes, approved, SCOPE),
            Err(RuntimeError::ConsentRequired)
        ));
    }
    for scope in [
        Scope {
            profile: 0,
            ..SCOPE
        },
        Scope { window: 0, ..SCOPE },
        Scope {
            target_generation: 0,
            ..SCOPE
        },
        Scope {
            private: true,
            ..SCOPE
        },
    ] {
        assert!(matches!(
            CommandRuntime::from_approved_bytes(&bytes, Some(sha(&bytes)), scope),
            Err(RuntimeError::Refused)
        ));
    }
    let sidebar = bundle("reading-sidebar");
    assert!(matches!(
        CommandRuntime::from_approved_bytes(&sidebar, Some(sha(&sidebar)), SCOPE),
        Err(RuntimeError::InvalidBundle)
    ));
    assert!(matches!(
        CommandRuntime::open_sidebar(&bytes, Some(sha(&bytes)), SCOPE, true, true),
        Err(RuntimeError::InvalidBundle)
    ));
    let mut bad = bytes.clone();
    bad[0] ^= 1;
    assert!(matches!(
        CommandRuntime::from_approved_bytes(&bad, Some(sha(&bad)), SCOPE),
        Err(RuntimeError::InvalidBundle)
    ));
}

#[test]
fn invalid_callbacks_never_reach_the_native_port() {
    let mut runtime = commands();
    let mut port = Port::default();
    let mut invalid = click(&runtime, 1);
    invalid.profile = 2;
    assert_eq!(
        runtime.dispatch(&mut port, invalid),
        Err(RuntimeError::Refused)
    );
    let mut invalid = click(&runtime, 1);
    invalid.event.window = 3;
    assert_eq!(
        runtime.dispatch(&mut port, invalid),
        Err(RuntimeError::Refused)
    );
    for (id, private, gesture, enabled) in [
        (1, true, true, true),
        (2, false, false, true),
        (3, false, true, false),
    ] {
        let mut invalid = click(&runtime, id);
        invalid.event.private = private;
        invalid.event.user_gesture = gesture;
        invalid.event.native_enabled = enabled;
        assert_eq!(
            runtime.dispatch(&mut port, invalid),
            Err(RuntimeError::Refused)
        );
        let replay = click(&runtime, id);
        assert_eq!(
            runtime.dispatch(&mut port, replay),
            Err(RuntimeError::Refused)
        );
    }
    let mut invalid = click(&runtime, 4);
    invalid.event.button.placement = Placement::Sidebar;
    assert_eq!(
        runtime.dispatch(&mut port, invalid),
        Err(RuntimeError::Refused)
    );
    assert!(port.calls.is_empty());
    let valid = click(&runtime, 5);
    assert_eq!(runtime.dispatch(&mut port, valid), Ok(()));
    assert_eq!(
        runtime.dispatch(&mut port, valid),
        Err(RuntimeError::Refused)
    );
    assert_eq!(port.calls, vec![(valid, CommandAction::ZoomIn)]);
}

#[test]
fn changed_target_and_new_runtime_reject_old_callbacks() {
    let mut runtime = commands();
    let mut port = Port::default();
    let old = click(&runtime, 1);
    runtime.advance_target(4).unwrap();
    assert_eq!(runtime.advance_target(3), Err(RuntimeError::Refused));
    assert_eq!(runtime.dispatch(&mut port, old), Err(RuntimeError::Refused));
    let mut fresh = old;
    fresh.event.target_generation = 4;
    assert_eq!(runtime.dispatch(&mut port, fresh), Ok(()));
    runtime.revoke();
    assert!(runtime.command_policy().is_none());
    let mut reopened = commands();
    assert_ne!(runtime.token(), reopened.token());
    assert_eq!(
        reopened.dispatch(&mut port, old),
        Err(RuntimeError::Refused)
    );
    assert_eq!(
        runtime.dispatch(&mut port, fresh),
        Err(RuntimeError::Retired)
    );
    assert_eq!(port.calls.len(), 1);
}

#[test]
fn native_refusal_consumes_event_and_retirement_is_terminal() {
    let mut runtime = commands();
    let mut port = Port {
        answers: VecDeque::from([Dispatch::Refused, Dispatch::Retired]),
        ..Port::default()
    };
    let first = click(&runtime, 1);
    assert_eq!(
        runtime.dispatch(&mut port, first),
        Err(RuntimeError::Refused)
    );
    assert_eq!(
        runtime.dispatch(&mut port, first),
        Err(RuntimeError::Refused)
    );
    let second = click(&runtime, 2);
    assert_eq!(
        runtime.dispatch(&mut port, second),
        Err(RuntimeError::Retired)
    );
    let third = click(&runtime, 3);
    assert_eq!(
        runtime.dispatch(&mut port, third),
        Err(RuntimeError::Retired)
    );
    assert_eq!(runtime.advance_target(4), Err(RuntimeError::Retired));
    assert!(!runtime.recovery_required());
    assert_eq!(port.calls.len(), 2);
}

#[test]
fn uncertain_native_outcome_requires_recovery_and_never_retries() {
    let mut runtime = commands();
    let mut port = Port {
        answers: VecDeque::from([Dispatch::Fault]),
        ..Port::default()
    };
    let event = click(&runtime, 1);
    assert_eq!(
        runtime.dispatch(&mut port, event),
        Err(RuntimeError::RecoveryRequired)
    );
    runtime.revoke();
    assert!(runtime.recovery_required());
    assert!(runtime.command_policy().is_none());
    assert_eq!(
        runtime.advance_target(4),
        Err(RuntimeError::RecoveryRequired)
    );
    let fresh = click(&runtime, 2);
    assert_eq!(
        runtime.dispatch(&mut port, fresh),
        Err(RuntimeError::RecoveryRequired)
    );
    assert_eq!(port.calls.len(), 1);
}

#[test]
fn sidebar_needs_open_gesture_slot_and_own_declared_actions() {
    let bytes = bundle("reading-sidebar");
    for (gesture, slot) in [(false, true), (true, false)] {
        assert!(matches!(
            CommandRuntime::open_sidebar(&bytes, Some(sha(&bytes)), SCOPE, gesture, slot),
            Err(RuntimeError::Refused)
        ));
    }
    let mut runtime =
        CommandRuntime::open_sidebar(&bytes, Some(sha(&bytes)), SCOPE, true, true).unwrap();
    let action = runtime
        .sidebar_policy()
        .unwrap()
        .blocks
        .iter()
        .find_map(|block| match block {
            bms_sdk::sidebar::Block::Action { action } => Some(*action),
            _ => None,
        })
        .unwrap();
    let mut port = Port::default();
    let invalid = click(&runtime, 1);
    assert_eq!(
        runtime.dispatch(&mut port, invalid),
        Err(RuntimeError::Refused)
    );
    let mut valid = click(&runtime, 2);
    valid.event.button = CommandButton {
        action,
        placement: Placement::Sidebar,
    };
    assert_eq!(runtime.dispatch(&mut port, valid), Ok(()));
    assert_eq!(port.calls, vec![(valid, action)]);
    runtime.revoke();
    assert!(runtime.sidebar_policy().is_none());
    assert_eq!(
        runtime.dispatch(&mut port, valid),
        Err(RuntimeError::Retired)
    );
    let mut reopened =
        CommandRuntime::open_sidebar(&bytes, Some(sha(&bytes)), SCOPE, true, true).unwrap();
    assert_eq!(
        reopened.dispatch(&mut port, valid),
        Err(RuntimeError::Refused)
    );
}
