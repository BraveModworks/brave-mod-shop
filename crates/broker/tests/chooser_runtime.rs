use bms_broker::chooser_runtime::{
    Begin, Callback, ChooserPort, ChooserRuntime, RuntimeError, Selection,
};
use bms_sdk::file_chooser::{Mode, Request, Scope, Token};
use bms_sdk::pack_directory;
use ring::digest::{digest, SHA256};
use std::{collections::VecDeque, path::Path};

#[derive(Default)]
struct Port {
    calls: Vec<(Request, Selection)>,
    answers: VecDeque<Callback>,
}
impl ChooserPort for Port {
    fn finish(&mut self, r: Request, choice: &Selection) -> Callback {
        self.calls.push((r, choice.clone()));
        self.answers.pop_front().unwrap_or(Callback::Delivered)
    }
}
fn package(name: &str) -> Vec<u8> {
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
fn runtime() -> ChooserRuntime {
    let bytes = package("file-chooser");
    ChooserRuntime::from_approved_bytes(&bytes, Some(sha(&bytes)), 1, 2).unwrap()
}
fn request(generation: u64) -> Request {
    Request {
        scope: Scope {
            profile: 1,
            window: 2,
            frame: 3,
            document: 4,
        },
        native_request: generation,
        mode: Mode::SingleFile,
        private: false,
        user_gesture: true,
    }
}
fn open(host: &mut ChooserRuntime, port: &mut Port, r: Request) -> Token {
    match host.begin(port, r).unwrap() {
        Begin::Open { token, policy } => {
            assert_eq!(policy.max_recent_suggestions, 24);
            token
        }
        other => panic!("expected open, got {other:?}"),
    }
}

#[test]
fn digest_consent_and_kind_are_independent() {
    let bytes = package("file-chooser");
    assert!(matches!(
        ChooserRuntime::from_approved_bytes(&bytes, None, 1, 2),
        Err(RuntimeError::ConsentRequired)
    ));
    assert!(matches!(
        ChooserRuntime::from_approved_bytes(&bytes, Some([0; 32]), 1, 2),
        Err(RuntimeError::ConsentRequired)
    ));
    let tabs = package("compact-layout");
    assert!(matches!(
        ChooserRuntime::from_approved_bytes(&tabs, Some(sha(&tabs)), 1, 2),
        Err(RuntimeError::InvalidBundle)
    ));
    let mut bad = bytes.clone();
    bad[0] ^= 1;
    assert!(matches!(
        ChooserRuntime::from_approved_bytes(&bad, Some(sha(&bad)), 1, 2),
        Err(RuntimeError::InvalidBundle)
    ));
}

#[test]
fn duplicate_and_supersession_resolve_exactly_one_listener() {
    let mut host = runtime();
    let mut port = Port::default();
    let first = request(1);
    let old = open(&mut host, &mut port, first);
    for _ in 0..100 {
        assert_eq!(host.begin(&mut port, first).unwrap(), Begin::Existing(old));
    }
    let second = Request {
        mode: Mode::MultipleFiles,
        ..request(2)
    };
    let new = open(&mut host, &mut port, second);
    assert_eq!(port.calls, [(first, Selection::Cancel)]);
    assert_eq!(
        host.choose(&mut port, old, first.scope, Selection::ClipboardImage(1)),
        Err(RuntimeError::Stale)
    );
    assert_eq!(
        host.choose(&mut port, new, second.scope, Selection::Recent(vec![1, 1])),
        Err(RuntimeError::Refused)
    );
    assert_eq!(
        host.choose(&mut port, new, second.scope, Selection::Recent(vec![0])),
        Err(RuntimeError::Refused)
    );
    host.choose(&mut port, new, second.scope, Selection::Recent(vec![1, 2]))
        .unwrap();
    assert_eq!(
        port.calls,
        [
            (first, Selection::Cancel),
            (second, Selection::Recent(vec![1, 2]))
        ]
    );
    assert_eq!(
        host.choose(&mut port, new, second.scope, Selection::Cancel),
        Err(RuntimeError::Stale)
    );
    assert_eq!(host.begin(&mut port, second), Err(RuntimeError::Stale));
}

#[test]
fn unsupported_and_private_requests_stay_stock() {
    let mut host = runtime();
    let mut port = Port::default();
    let r = request(1);
    let token = open(&mut host, &mut port, r);
    assert_eq!(
        host.begin(
            &mut port,
            Request {
                scope: Scope {
                    profile: 99,
                    ..r.scope
                },
                ..request(2)
            }
        )
        .unwrap(),
        Begin::Stock
    );
    assert!(port.calls.is_empty());
    assert_eq!(
        host.begin(
            &mut port,
            Request {
                mode: Mode::Directory,
                ..request(2)
            }
        )
        .unwrap(),
        Begin::Stock
    );
    assert_eq!(port.calls, [(r, Selection::Cancel)]);
    assert_eq!(
        host.choose(&mut port, token, r.scope, Selection::ClipboardImage(1)),
        Err(RuntimeError::Stale)
    );
    assert_eq!(
        host.begin(
            &mut port,
            Request {
                private: true,
                ..request(3)
            }
        )
        .unwrap(),
        Begin::Stock
    );
    assert_eq!(
        host.begin(
            &mut port,
            Request {
                mode: Mode::SaveAs,
                ..request(4)
            }
        )
        .unwrap(),
        Begin::Stock
    );
    assert_eq!(port.calls.len(), 1);
}

#[test]
fn navigation_revocation_and_browse_are_scope_bound() {
    let mut host = runtime();
    let mut port = Port::default();
    let r = request(1);
    let token = open(&mut host, &mut port, r);
    let wrong = Scope {
        document: 5,
        ..r.scope
    };
    assert_eq!(
        host.choose(&mut port, token, wrong, Selection::BrowseStock),
        Err(RuntimeError::Stale)
    );
    host.invalidate(&mut port, wrong).unwrap();
    assert!(port.calls.is_empty());
    host.invalidate(&mut port, r.scope).unwrap();
    host.invalidate(&mut port, r.scope).unwrap();
    let next = Request {
        scope: wrong,
        ..request(2)
    };
    let token = open(&mut host, &mut port, next);
    host.choose(&mut port, token, wrong, Selection::BrowseStock)
        .unwrap();
    let third = request(3);
    open(&mut host, &mut port, third);
    host.revoke(&mut port).unwrap();
    host.revoke(&mut port).unwrap();
    assert_eq!(host.begin(&mut port, request(4)).unwrap(), Begin::Stock);
    assert_eq!(
        port.calls,
        [
            (r, Selection::Cancel),
            (next, Selection::BrowseStock),
            (third, Selection::Cancel)
        ]
    );
}

#[test]
fn refusal_cancels_but_uncertain_callback_latches_recovery() {
    let mut host = runtime();
    let mut port = Port::default();
    let r = request(1);
    let token = open(&mut host, &mut port, r);
    port.answers
        .extend([Callback::Refused, Callback::Delivered]);
    assert_eq!(
        host.choose(&mut port, token, r.scope, Selection::ClipboardImage(1)),
        Err(RuntimeError::Refused)
    );
    assert_eq!(
        port.calls,
        [(r, Selection::ClipboardImage(1)), (r, Selection::Cancel)]
    );
    let next = request(2);
    let token = open(&mut host, &mut port, next);
    port.answers.push_back(Callback::Fault);
    assert_eq!(
        host.choose(&mut port, token, next.scope, Selection::ClipboardImage(2)),
        Err(RuntimeError::RecoveryRequired)
    );
    assert!(host.recovery_required());
    assert_eq!(host.revoke(&mut port), Err(RuntimeError::RecoveryRequired));
    assert_eq!(
        host.begin(&mut port, request(3)),
        Err(RuntimeError::RecoveryRequired)
    );
    assert_eq!(port.calls.len(), 3);
}

#[test]
fn failed_supersession_does_not_open_another_picker() {
    let mut host = runtime();
    let mut port = Port::default();
    let r = request(1);
    open(&mut host, &mut port, r);
    port.answers.push_back(Callback::Refused);
    assert_eq!(
        host.begin(&mut port, request(2)),
        Err(RuntimeError::RecoveryRequired)
    );
    assert!(host.recovery_required());
    assert_eq!(port.calls, [(r, Selection::Cancel)]);
}
