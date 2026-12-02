use bms_broker::{
    Broker, Capability, ChannelError, ErrorCode, GuestChannel, Handle, HostChannel, Reply,
    SessionKey, WindowKey, MAX_FRAME_BYTES,
};
use bms_sdk::rows::{RowMember, RowModel, ACTIVE, GROUP_HEADER, MAX_ROW_ITEMS, PRIMARY_ONLY};
use bms_sdk::{validate, ValidatedMod, STOCK_LAYOUT};
use serde_json::{json, Value};

fn package(id: &str, rows: bool) -> ValidatedMod {
    let caps = if rows {
        json!(["ui.layout.tabs", "ui.layout.rows"])
    } else {
        json!(["ui.layout.tabs"])
    };
    let manifest = json!({"schemaVersion":1,"id":id,"name":"Synthetic layout","version":"0.1.0",
        "sdk":">=0.1.0 <0.2.0","entry":{"kind":"declarative","path":"layout.json"},
        "capabilities":caps,"slots":[{"id":"tab-strip","mode":"exclusive"}],"license":"LicenseRef-Example-Only"});
    validate(
        manifest.to_string().as_bytes(),
        br#"{"tabHeightPx":32,"tabGapPx":2}"#,
        None,
    )
    .unwrap()
}
fn model() -> RowModel {
    RowModel {
        width_px: 640,
        height_px: 32,
        gap_px: 2,
        row_gap_px: 4,
        items: vec![
            RowMember(80, 80, PRIMARY_ONLY, 0),
            RowMember(56, 56, PRIMARY_ONLY | GROUP_HEADER, 1),
            RowMember(140, 64, ACTIVE, 1),
            RowMember(140, 64, 0, 1),
            RowMember(140, 64, 0, 0),
        ],
    }
}
fn frame(id: u64, action: Value) -> Vec<u8> {
    json!({"version":1,"requestId":id,"action":action})
        .to_string()
        .into_bytes()
}
fn read(h: Handle) -> Value {
    json!({"op":"readRows","handle":h.wire()})
}
fn claim(h: Handle, revision: u64, rows: &[u8]) -> Value {
    json!({"op":"claimRows","handle":h.wire(),"revision":revision,"rows":rows})
}
fn release(h: Handle, revision: u64) -> Value {
    json!({"op":"releaseRows","handle":h.wire(),"revision":revision})
}
fn send(b: &mut Broker, k: SessionKey, id: u64, action: Value) -> Result<Reply, ErrorCode> {
    b.dispatch(k, &frame(id, action), 0)
}
fn open(b: &mut Broker, w: WindowKey, id: &str) -> (SessionKey, Handle) {
    b.open_session(
        package(id, true),
        w,
        &[Capability::LayoutTabs, Capability::LayoutRows],
        0,
    )
    .unwrap()
}
fn setup() -> (Broker, WindowKey, SessionKey, Handle) {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    b.replace_row_model(w, Some(model())).unwrap();
    let (s, h) = open(&mut b, w, "org.example.first");
    (b, w, s, h)
}
fn rev(b: &Broker, w: WindowKey) -> u64 {
    b.snapshot(w).unwrap().revision
}
fn stock(b: &Broker, w: WindowKey) {
    assert!(b.row_plan(w).unwrap().is_none());
    let snapshot = b.snapshot(w).unwrap();
    assert_eq!(
        (snapshot.tab_height_px, snapshot.tab_gap_px),
        (STOCK_LAYOUT.tab_height_px, STOCK_LAYOUT.tab_gap_px)
    );
}

#[test]
fn manifest_and_consent_are_independent_requirements() {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    b.replace_row_model(w, Some(model())).unwrap();
    assert!(matches!(
        b.open_session(
            package("org.example.first", false),
            w,
            &[Capability::LayoutTabs, Capability::LayoutRows],
            0
        ),
        Err(ErrorCode::PermissionDenied)
    ));
    assert!(matches!(
        b.open_session(
            package("org.example.first", true),
            w,
            &[Capability::LayoutRows],
            0
        ),
        Err(ErrorCode::PermissionDenied)
    ));
    let (s, h) = b
        .open_session(
            package("org.example.first", true),
            w,
            &[Capability::LayoutTabs],
            0,
        )
        .unwrap();
    assert_eq!(
        send(&mut b, s, 1, read(h)),
        Err(ErrorCode::PermissionDenied)
    );
    assert_eq!(
        send(&mut b, s, 2, claim(h, 2, &[0, 0, 1, 1, 0])),
        Err(ErrorCode::PermissionDenied)
    );
    stock(&b, w);
}
#[test]
fn read_claim_and_release_preserve_authoritative_dimensions_and_item_order() {
    let (mut b, w, s, h) = setup();
    let Reply::Rows(snapshot) = send(&mut b, s, 1, read(h)).unwrap() else {
        panic!("wrong reply");
    };
    assert_eq!(snapshot.model, model());
    assert_eq!(snapshot.revision, 2);
    send(&mut b, s, 2, claim(h, 2, &[0, 0, 1, 1, 0])).unwrap();
    let plan = b.row_plan(w).unwrap().unwrap();
    assert_eq!(plan.height_px, 68);
    assert_eq!(
        plan.placements.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![1, 2, 5, 3, 4]
    );
    assert_eq!(plan.placements[0].width, 80);
    assert_eq!(rev(&b, w), 3);
    send(&mut b, s, 3, claim(h, 3, &[0, 0, 1, 1, 0])).unwrap();
    assert_eq!(rev(&b, w), 3);
    send(&mut b, s, 4, release(h, 3)).unwrap();
    stock(&b, w);
    assert_eq!(rev(&b, w), 4);
}
#[test]
fn stale_generation_and_wrong_window_handle_are_rejected() {
    let (mut b, w, s, h) = setup();
    let other_window = b.add_window(false).unwrap();
    b.replace_row_model(other_window, Some(model())).unwrap();
    let (_, other) = open(&mut b, other_window, "org.example.other");
    assert_eq!(
        send(&mut b, s, 1, read(other)),
        Err(ErrorCode::InvalidHandle)
    );
    assert_eq!(
        send(&mut b, s, 2, claim(other, 2, &[0, 0, 1, 1, 0])),
        Err(ErrorCode::InvalidHandle)
    );
    send(&mut b, s, 3, claim(h, 2, &[0, 0, 1, 1, 0])).unwrap();
    b.replace_row_model(w, Some(model())).unwrap(); // even equal data is a new generation
    stock(&b, w);
    assert_eq!(
        send(&mut b, s, 4, claim(h, 3, &[0, 0, 1, 1, 0])),
        Err(ErrorCode::StaleState)
    );
    assert_eq!(
        send(&mut b, s, 5, claim(h, 4, &[0, 0, 1, 1, 0])).map(|_| ()),
        Ok(())
    );
}
#[test]
fn malformed_or_partial_assignments_never_mutate_slot() {
    let (mut b, w, s, h) = setup();
    for (i, rows) in [
        &[0, 0, 1, 1][..],
        &[0, 0, 1, 1, 0, 0],
        &[1, 0, 0, 0, 0],
        &[0, 1, 1, 1, 0],
        &[0, 0, 2, 2, 0],
        &[0, 0, 4, 0, 0],
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(
            send(&mut b, s, i as u64 + 1, claim(h, 2, rows)),
            Err(ErrorCode::InvalidArgument)
        );
        stock(&b, w);
        assert_eq!(rev(&b, w), 2);
    }
    let mut malicious = claim(h, 2, &[0, 0, 1, 1, 0]);
    malicious["widthPx"] = json!(9999);
    assert_eq!(
        send(&mut b, s, 7, malicious),
        Err(ErrorCode::InvalidArgument)
    );
    stock(&b, w);
}
#[test]
fn exclusive_slot_arbitrates_single_and_multiple_row_claims() {
    let (mut b, w, s, h) = setup();
    let (o, oh) = open(&mut b, w, "org.example.other");
    send(&mut b, s, 1, claim(h, 2, &[0, 0, 1, 1, 0])).unwrap();
    assert_eq!(
        send(&mut b, o, 1, claim(oh, 3, &[0, 0, 1, 1, 0])),
        Err(ErrorCode::Conflict)
    );
    assert_eq!(send(&mut b, o, 2, release(oh, 3)), Err(ErrorCode::Conflict));
    assert_eq!(
        send(
            &mut b,
            o,
            3,
            json!({"op":"claimLayout","handle":oh.wire(),"revision":3,"tabHeightPx":32,"tabGapPx":2})
        ),
        Err(ErrorCode::Conflict)
    );
    // Same owner can return to a conventional claim; no stale row plan remains.
    send(
        &mut b,
        s,
        2,
        json!({"op":"claimLayout","handle":h.wire(),"revision":3,"tabHeightPx":32,"tabGapPx":2}),
    )
    .unwrap();
    assert!(b.row_plan(w).unwrap().is_none());
    assert_eq!(rev(&b, w), 4);
    assert_eq!(
        send(&mut b, o, 4, claim(oh, 4, &[0, 0, 1, 1, 0])),
        Err(ErrorCode::Conflict)
    );
    b.revoke(s).unwrap();
    stock(&b, w);
    send(&mut b, o, 5, claim(oh, 5, &[0, 0, 1, 1, 0])).unwrap();
    b.revoke(o).unwrap();
    stock(&b, w);
}
#[test]
fn overflow_and_bad_host_model_fail_closed() {
    let (mut b, w, s, h) = setup();
    let mut narrow = model();
    narrow.width_px = 120;
    b.replace_row_model(w, Some(narrow)).unwrap();
    assert_eq!(
        send(&mut b, s, 1, claim(h, 3, &[0, 0, 1, 1, 0])),
        Err(ErrorCode::InvalidArgument)
    );
    stock(&b, w);
    b.replace_row_model(w, Some(model())).unwrap();
    send(&mut b, s, 2, claim(h, 4, &[0, 0, 1, 1, 0])).unwrap();
    let mut bad = model();
    bad.items[1].0 = 9999;
    assert_eq!(
        b.replace_row_model(w, Some(bad)),
        Err(ErrorCode::InvalidArgument)
    );
    stock(&b, w);
    assert_eq!(
        send(&mut b, s, 3, read(h)),
        Err(ErrorCode::UnsupportedBuild)
    );
    b.close_window(w).unwrap();
    assert_eq!(send(&mut b, s, 4, read(h)), Err(ErrorCode::ModDisabled));
}
#[test]
fn authenticated_channel_uses_same_grants_and_revokes_on_replay() {
    let (mut b, w, s, h) = setup();
    let (mut host, key) = HostChannel::new(s).unwrap();
    let mut guest = GuestChannel::from_bootstrap(&key);
    let packet = guest.request(&frame(1, read(h))).unwrap();
    let reply = host.receive(&mut b, &packet, 0).unwrap();
    let value: Value = serde_json::from_slice(guest.response(&reply).unwrap()).unwrap();
    assert_eq!(value["snapshot"]["revision"], 2);
    assert_eq!(
        value["snapshot"]["model"]["items"][2],
        json!([140, 64, 2, 1])
    );
    let packet = guest
        .request(&frame(2, claim(h, 2, &[0, 0, 1, 1, 0])))
        .unwrap();
    let reply = host.receive(&mut b, &packet, 0).unwrap();
    guest.response(&reply).unwrap();
    assert!(b.row_plan(w).unwrap().is_some());
    assert_eq!(
        host.receive(&mut b, &packet, 0),
        Err(ChannelError::Sequence)
    );
    stock(&b, w);
}
#[test]
fn max_snapshot_fits_existing_authenticated_frame_bound() {
    let (mut b, w, s, h) = setup();
    let full = RowModel {
        width_px: 16384,
        height_px: 48,
        gap_px: 8,
        row_gap_px: 12,
        items: vec![RowMember(1024, 1024, PRIMARY_ONLY, 0); MAX_ROW_ITEMS],
    };
    b.replace_row_model(w, Some(full)).unwrap();
    let (mut host, key) = HostChannel::new(s).unwrap();
    let mut guest = GuestChannel::from_bootstrap(&key);
    let packet = guest.request(&frame(1, read(h))).unwrap();
    let reply = host.receive(&mut b, &packet, 0).unwrap();
    let bytes = guest.response(&reply).unwrap();
    assert!(bytes.len() <= MAX_FRAME_BYTES);
    let v: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(
        v["snapshot"]["model"]["items"].as_array().unwrap().len(),
        MAX_ROW_ITEMS
    );
}
#[test]
fn model_events_are_coalesced_and_private_windows_have_no_handles() {
    let mut b = Broker::new(0);
    assert_eq!(b.add_window(true), Err(ErrorCode::PermissionDenied));
    let w = b.add_window(false).unwrap();
    let (s, h) = b
        .open_session(
            package("org.example.first", true),
            w,
            &[
                Capability::LayoutTabs,
                Capability::LayoutRows,
                Capability::LayoutEvents,
            ],
            0,
        )
        .unwrap();
    send(
        &mut b,
        s,
        1,
        json!({"op":"subscribeLayout","handle":h.wire()}),
    )
    .unwrap();
    b.replace_row_model(w, Some(model())).unwrap();
    b.replace_row_model(w, Some(model())).unwrap();
    assert_eq!(b.take_event(s).unwrap().unwrap().snapshot.revision, 3);
    assert!(b.take_event(s).unwrap().is_none());
}
