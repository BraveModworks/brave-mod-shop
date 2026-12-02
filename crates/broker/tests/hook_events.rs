use bms_broker::{
    Broker, Capability, ErrorCode, GuestChannel, Handle, HostChannel, NativeRowModel, Reply,
    SessionKey, WindowKey, MAX_FRAME_BYTES,
};
use bms_sdk::{
    hooks::{BrowserHook, BrowserHookEvent, HookError},
    rows::{RowMember, RowModel, ACTIVE, GROUP_HEADER, PRIMARY_ONLY},
    validate, ValidatedMod,
};
use serde_json::{json, Value};

const HOOK: BrowserHook = BrowserHook::TabStripRows;

fn package(id: &str) -> ValidatedMod {
    let manifest = json!({
        "schemaVersion":1,"id":id,"name":"Rows","version":"0.1.0",
        "sdk":">=0.1.0 <0.2.0","entry":{"kind":"declarative","path":"layout.json"},
        "capabilities":["ui.layout.tabs","ui.layout.rows"],
        "slots":[{"id":"tab-strip","mode":"exclusive"}],"license":"MIT"
    });
    validate(
        manifest.to_string().as_bytes(),
        br#"{"tabHeightPx":32,"tabGapPx":2}"#,
        None,
    )
    .unwrap()
}

fn open(b: &mut Broker, window: WindowKey, id: &str) -> (SessionKey, Handle) {
    b.open_session(
        package(id),
        window,
        &[Capability::LayoutTabs, Capability::LayoutRows],
        0,
    )
    .unwrap()
}

fn native_model(window: WindowKey, width: u16) -> NativeRowModel {
    NativeRowModel {
        window,
        model: RowModel {
            width_px: width,
            height_px: 32,
            gap_px: 2,
            row_gap_px: 4,
            items: vec![
                RowMember(56, 56, PRIMARY_ONLY | GROUP_HEADER, 1),
                RowMember(140, 64, ACTIVE, 1),
                RowMember(140, 64, 0, 1),
            ],
        },
        item_keys: vec![401, 509, 607],
    }
}

fn frame(id: u64, action: Value) -> Vec<u8> {
    json!({"version":1,"requestId":id,"action":action})
        .to_string()
        .into_bytes()
}

fn subscription(handle: Handle, op: &str) -> Value {
    json!({"op":op,"handle":handle.wire(),"hook":"tab-strip.rows"})
}

fn event(b: &mut Broker, key: SessionKey) -> BrowserHookEvent {
    b.take_hook_event(key, HOOK).unwrap().unwrap()
}

#[test]
fn trusted_native_capture_triggers_revision_bound_hook_and_claim() {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    let (s, h) = open(&mut b, w, "org.example.first");
    assert_eq!(b.take_hook_event(s, HOOK), Err(ErrorCode::PermissionDenied));
    assert_eq!(
        b.dispatch(s, &frame(1, subscription(h, "subscribeHook")), 0),
        Ok(Reply::Accepted)
    );
    assert_eq!(
        event(&mut b, s).claim_rows(vec![]),
        Err(HookError::Unavailable)
    );
    let model = native_model(w, 640);
    b.publish_native_rows(w, 1, Some(model.clone())).unwrap();
    let e = event(&mut b, s);
    assert!(serde_json::to_vec(&e).unwrap().len() <= MAX_FRAME_BYTES);
    assert_eq!(
        e,
        BrowserHookEvent::TabStripRows {
            revision: 2,
            model: Some(model.model.clone())
        }
    );
    let intent = e.claim_rows(vec![0, 1, 1]).unwrap();
    b.dispatch(s, &frame(2, json!({"op":"claimRows","handle":h.wire(),"revision":intent.revision,"rows":intent.rows})), 0).unwrap();
    assert!(b.resolve_native_rows(w, 1, 3, &model).unwrap().is_some());
    assert_eq!(b.take_hook_event(s, HOOK), Ok(None));
    b.publish_native_rows(w, 2, None).unwrap();
    assert_eq!(
        event(&mut b, s).claim_rows(vec![]),
        Err(HookError::Unavailable)
    );
    assert!(b.row_plan(w).unwrap().is_none());
}

#[test]
fn coalescing_window_scope_and_unsubscribe_are_fail_closed() {
    let mut b = Broker::new(0);
    let w1 = b.add_window(false).unwrap();
    let w2 = b.add_window(false).unwrap();
    let (s1, h1) = open(&mut b, w1, "org.example.first");
    let (s2, h2) = open(&mut b, w2, "org.example.second");
    assert_eq!(
        b.dispatch(s1, &frame(1, subscription(h2, "subscribeHook")), 0),
        Err(ErrorCode::InvalidHandle)
    );
    b.dispatch(s1, &frame(2, subscription(h1, "subscribeHook")), 0)
        .unwrap();
    b.dispatch(s2, &frame(1, subscription(h2, "subscribeHook")), 0)
        .unwrap();
    event(&mut b, s1);
    event(&mut b, s2);
    b.publish_native_rows(w1, 1, Some(native_model(w1, 640)))
        .unwrap();
    b.publish_native_rows(w1, 2, Some(native_model(w1, 800)))
        .unwrap();
    let latest = event(&mut b, s1);
    assert_eq!(
        latest,
        BrowserHookEvent::TabStripRows {
            revision: 3,
            model: Some(native_model(w1, 800).model)
        }
    );
    assert_eq!(b.take_hook_event(s1, HOOK), Ok(None));
    assert_eq!(b.take_hook_event(s2, HOOK), Ok(None));
    b.dispatch(s1, &frame(3, subscription(h1, "subscribeHook")), 0)
        .unwrap();
    assert_eq!(b.take_hook_event(s1, HOOK), Ok(None));
    b.publish_native_rows(w1, 3, None).unwrap();
    b.dispatch(s1, &frame(4, subscription(h1, "unsubscribeHook")), 0)
        .unwrap();
    assert_eq!(
        b.take_hook_event(s1, HOOK),
        Err(ErrorCode::PermissionDenied)
    );
    b.close_window(w1).unwrap();
    assert_eq!(b.take_hook_event(s1, HOOK), Err(ErrorCode::ModDisabled));
}

#[test]
fn authenticated_subscription_requires_grant_and_rejects_unknown_hook() {
    let mut b = Broker::new(0);
    assert_eq!(b.add_window(true), Err(ErrorCode::PermissionDenied));
    let w = b.add_window(false).unwrap();
    let (denied, h) = b
        .open_session(
            package("org.example.denied"),
            w,
            &[Capability::LayoutTabs],
            0,
        )
        .unwrap();
    assert_eq!(
        b.dispatch(denied, &frame(1, subscription(h, "subscribeHook")), 0),
        Err(ErrorCode::PermissionDenied)
    );
    let (s, h) = open(&mut b, w, "org.example.allowed");
    let (mut host, key) = HostChannel::new(s).unwrap();
    let mut guest = GuestChannel::from_bootstrap(&key);
    for (id, hook, expected) in [
        (1, "native-symbol", "INVALID_ARGUMENT"),
        (2, "tab-strip.rows", ""),
    ] {
        let packet = guest
            .request(&frame(
                id,
                json!({"op":"subscribeHook","handle":h.wire(),"hook":hook}),
            ))
            .unwrap();
        let reply = host.receive(&mut b, &packet, 0).unwrap();
        let body: Value = serde_json::from_slice(guest.response(&reply).unwrap()).unwrap();
        if expected.is_empty() {
            assert_eq!(body["ok"], true);
        } else {
            assert_eq!(body["error"], expected);
        }
    }
    b.publish_native_rows(w, 1, Some(native_model(w, 640)))
        .unwrap();
    host.close(&mut b).unwrap();
    assert_eq!(b.take_hook_event(s, HOOK), Err(ErrorCode::ModDisabled));
}
