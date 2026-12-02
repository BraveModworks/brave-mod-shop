use bms_broker::{
    run_declarative_worker, Broker, Capability, ErrorCode, Handle, Reply, SessionKey, WindowKey,
    WorkerError, GLOBAL_BURST, MAX_FRAME_BYTES, MAX_SESSIONS, MAX_WINDOWS, MAX_WORKER_BYTES,
    MAX_WORKER_STEPS, SESSION_BURST,
};
use bms_sdk::{validate, SettingValue, ValidatedMod, STOCK_LAYOUT};
use serde_json::{json, Value};

fn package(id: &str, settings: bool) -> ValidatedMod {
    let mut manifest = json!({
        "schemaVersion": 1, "id":id, "name":"Synthetic mod", "version":"0.1.0",
        "sdk":">=0.1.0 <0.2.0", "entry":{"kind":"declarative","path":"layout.json"},
        "capabilities":["ui.layout.tabs"], "slots":[{"id":"tab-strip","mode":"exclusive"}],
        "license":"LicenseRef-Example-Only"
    });
    let schema: &[u8] = br#"{"schemaVersion":1,"fields":[{"id":"gap","type":"integer","min":0,"max":8,"default":2},{"id":"enabled","type":"boolean","default":true}]}"#;
    if settings {
        manifest["capabilities"] = json!(["ui.layout.tabs", "settings.local"]);
        manifest["settingsSchema"] = json!("settings.schema.json");
    }
    validate(
        manifest.to_string().as_bytes(),
        br#"{"tabHeightPx":32,"tabGapPx":2}"#,
        settings.then_some(schema),
    )
    .unwrap()
}

fn request(id: u64, action: Value) -> Vec<u8> {
    json!({"version":1,"requestId":id,"action":action})
        .to_string()
        .into_bytes()
}
fn send(b: &mut Broker, key: SessionKey, id: u64, action: Value) -> Result<Reply, ErrorCode> {
    b.dispatch(key, &request(id, action), 0)
}
fn claim(handle: Handle, rev: u64, height: u16, gap: u16) -> Value {
    json!({"op":"claimLayout","handle":handle.wire(),"revision":rev,"tabHeightPx":height,"tabGapPx":gap})
}
fn read(handle: Handle) -> Value {
    json!({"op":"readLayout","handle":handle.wire()})
}
fn setup() -> (Broker, WindowKey, SessionKey, Handle) {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    let (key, h) = b
        .open_session(
            package("org.example.first", true),
            w,
            &[
                Capability::LayoutTabs,
                Capability::SettingsLocal,
                Capability::LayoutEvents,
            ],
            0,
        )
        .unwrap();
    (b, w, key, h)
}
fn stock(b: &Broker, w: WindowKey) {
    let s = b.snapshot(w).unwrap();
    assert_eq!(
        (s.tab_height_px, s.tab_gap_px),
        (STOCK_LAYOUT.tab_height_px, STOCK_LAYOUT.tab_gap_px)
    );
}

#[test]
fn deny_by_default_and_unapproved_capabilities() {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    let p = package("org.example.first", false);
    assert!(matches!(
        b.open_session(p.clone(), w, &[Capability::SettingsLocal], 0),
        Err(ErrorCode::PermissionDenied)
    ));
    assert!(matches!(
        b.open_session(p.clone(), w, &[Capability::LayoutEvents], 0),
        Err(ErrorCode::PermissionDenied)
    ));
    assert!(matches!(
        b.open_session(
            p.clone(),
            w,
            &[Capability::LayoutTabs, Capability::LayoutTabs],
            0
        ),
        Err(ErrorCode::PermissionDenied)
    ));
    let (k, h) = b.open_session(p, w, &[], 0).unwrap();
    assert_eq!(
        send(&mut b, k, 1, read(h)),
        Err(ErrorCode::PermissionDenied)
    );
    assert_eq!(
        send(&mut b, k, 2, claim(h, 1, 32, 2)),
        Err(ErrorCode::PermissionDenied)
    );
    assert_eq!(
        send(&mut b, k, 3, json!({"op":"readSetting","key":"gap"})),
        Err(ErrorCode::PermissionDenied)
    );
    assert_eq!(
        send(
            &mut b,
            k,
            4,
            json!({"op":"subscribeLayout","handle":h.wire()})
        ),
        Err(ErrorCode::PermissionDenied)
    );
    stock(&b, w);
}

#[test]
fn layout_revision_conflict_and_revocation_restore_stock() {
    let (mut b, w, k, h) = setup();
    let (other, oh) = b
        .open_session(
            package("org.example.other", false),
            w,
            &[Capability::LayoutTabs],
            0,
        )
        .unwrap();
    assert_eq!(
        send(&mut b, k, 1, claim(h, 1, 32, 2)),
        Ok(Reply::Layout(b.snapshot(w).unwrap()))
    );
    assert_eq!(b.snapshot(w).unwrap().revision, 2);
    assert_eq!(
        send(&mut b, other, 1, claim(oh, 2, 36, 3)),
        Err(ErrorCode::Conflict)
    );
    assert_eq!(
        send(&mut b, k, 2, claim(h, 1, 36, 3)),
        Err(ErrorCode::StaleState)
    );
    assert_eq!(
        send(&mut b, k, 3, claim(h, 2, 32, 2)),
        Ok(Reply::Layout(b.snapshot(w).unwrap()))
    );
    assert_eq!(b.snapshot(w).unwrap().revision, 2);
    assert_eq!(
        send(&mut b, k, 4, claim(h, 2, 27, 2)),
        Err(ErrorCode::InvalidArgument)
    );
    assert_eq!(
        send(&mut b, k, 5, claim(h, 2, 48, 9)),
        Err(ErrorCode::InvalidArgument)
    );
    b.revoke(k).unwrap();
    stock(&b, w);
    assert_eq!(b.snapshot(w).unwrap().revision, 3);
    assert_eq!(send(&mut b, k, 6, read(h)), Err(ErrorCode::ModDisabled));
    assert!(send(&mut b, other, 2, claim(oh, 3, 35, 1)).is_ok());
    b.revoke(other).unwrap();
    stock(&b, w);
}

#[test]
fn cross_session_and_cross_window_handles_are_rejected() {
    let (mut b, w, k, h) = setup();
    let w2 = b.add_window(false).unwrap();
    let (same_window, sh) = b
        .open_session(
            package("org.example.second", true),
            w,
            &[Capability::LayoutTabs],
            0,
        )
        .unwrap();
    let (other, oh) = b
        .open_session(
            package("org.example.first", true),
            w2,
            &[Capability::LayoutTabs, Capability::SettingsLocal],
            0,
        )
        .unwrap();
    assert!(h.wire() != sh.wire() && h.wire() != oh.wire() && sh.wire() != oh.wire());
    assert_eq!(send(&mut b, k, 1, read(oh)), Err(ErrorCode::InvalidHandle));
    assert_eq!(
        send(&mut b, same_window, 1, claim(h, 1, 32, 2)),
        Err(ErrorCode::InvalidHandle)
    );
    assert_eq!(
        send(&mut b, other, 1, read(h)),
        Err(ErrorCode::InvalidHandle)
    );
    assert!(send(&mut b, other, 2, claim(oh, 1, 32, 2)).is_ok());
    stock(&b, w);
    b.close_window(w2).unwrap();
    assert_eq!(
        send(&mut b, other, 3, read(oh)),
        Err(ErrorCode::ModDisabled)
    );
    assert_eq!(b.snapshot(w2), Err(ErrorCode::InvalidHandle));
    let replacement = b.add_window(false).unwrap();
    let (new, nh) = b
        .open_session(
            package("org.example.first", true),
            replacement,
            &[Capability::LayoutTabs],
            0,
        )
        .unwrap();
    assert_ne!(nh.wire(), oh.wire());
    assert_eq!(
        send(&mut b, new, 1, read(oh)),
        Err(ErrorCode::InvalidHandle)
    );
}

#[test]
fn request_replay_and_denied_request_ids_are_consumed() {
    let (mut b, w, k, h) = setup();
    let frame = request(1, claim(h, 1, 32, 2));
    assert!(b.dispatch(k, &frame, 0).is_ok());
    assert_eq!(b.dispatch(k, &frame, 0), Err(ErrorCode::StaleState));
    assert_eq!(
        send(&mut b, k, 3, claim(h, 2, 99, 0)),
        Err(ErrorCode::InvalidArgument)
    );
    assert_eq!(
        send(&mut b, k, 3, claim(h, 2, 33, 2)),
        Err(ErrorCode::StaleState)
    );
    assert_eq!(
        send(&mut b, k, 2, claim(h, 2, 33, 2)),
        Err(ErrorCode::StaleState)
    );
    assert_eq!(b.snapshot(w).unwrap().tab_height_px, 32);
}

#[test]
fn malformed_and_spoofed_messages_never_mutate() {
    let (mut b, w, k, h) = setup();
    let _h = h.wire();
    let bad = [
        vec![], b"null".to_vec(), b"{}".to_vec(),
        br#"{"version":1,"requestId":1,"requestId":2,"action":{"op":"readSetting","key":"gap"}}"#.to_vec(),
        br#"{"version":1,"requestId":1,"action":{"op":"readSetting","key":"gap","key":"enabled"}}"#.to_vec(),
        br#"{"version":1,"requestId":1,"session":"forged","action":{"op":"readSetting","key":"gap"}}"#.to_vec(),
        br#"{"version":1,"requestId":1,"action":{"op":"writeSetting","key":"gap","value":4,"modId":"org.example.other"}}"#.to_vec(),
        br#"{"version":1,"requestId":0,"action":{"op":"readSetting","key":"gap"}}"#.to_vec(),
        br#"{"version":2,"requestId":1,"action":{"op":"readSetting","key":"gap"}}"#.to_vec(),
        br#"{"version":1,"requestId":1,"action":{"op":"claimLayout","revision":1,"tabHeightPx":32,"tabGapPx":2,"handle":"fake","hideSecurityUI":true}}"#.to_vec(),
        br#"{"version":1,"requestId":1,"action":{"op":"writeSetting","key":"gap","value":2.5}}"#.to_vec(),
        br#"{"version":1,"requestId":1,"action":{"op":"readSetting","key":"gap"}} garbage"#.to_vec(),
        vec![b' ';MAX_FRAME_BYTES+1],
        vec![255],
    ];
    for frame in bad {
        assert_eq!(b.dispatch(k, &frame, 0), Err(ErrorCode::InvalidArgument));
    }
    stock(&b, w);
    assert_eq!(
        send(&mut b, k, 1, json!({"op":"readSetting","key":"gap"})),
        Ok(Reply::Setting(SettingValue::Integer(2)))
    );
    assert_eq!(
        send(
            &mut b,
            k,
            2,
            json!({"op":"readLayout","handle":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"})
        ),
        Err(ErrorCode::InvalidHandle)
    );
}

#[test]
fn settings_namespaces_types_and_session_reset() {
    let (mut b, w, k, _) = setup();
    let (other, _) = b
        .open_session(
            package("org.example.other", true),
            w,
            &[Capability::SettingsLocal],
            0,
        )
        .unwrap();
    let get = json!({"op":"readSetting","key":"gap"});
    assert_eq!(
        send(&mut b, k, 1, get.clone()),
        Ok(Reply::Setting(SettingValue::Integer(2)))
    );
    assert_eq!(
        send(
            &mut b,
            k,
            2,
            json!({"op":"writeSetting","key":"gap","value":8})
        ),
        Ok(Reply::Accepted)
    );
    assert_eq!(
        send(
            &mut b,
            k,
            3,
            json!({"op":"writeSetting","key":"gap","value":9})
        ),
        Err(ErrorCode::InvalidArgument)
    );
    assert_eq!(
        send(
            &mut b,
            k,
            4,
            json!({"op":"writeSetting","key":"gap","value":true})
        ),
        Err(ErrorCode::InvalidArgument)
    );
    assert_eq!(
        send(
            &mut b,
            k,
            5,
            json!({"op":"writeSetting","key":"unknown","value":0})
        ),
        Err(ErrorCode::InvalidArgument)
    );
    assert_eq!(
        send(&mut b, k, 6, get.clone()),
        Ok(Reply::Setting(SettingValue::Integer(8)))
    );
    assert_eq!(
        send(&mut b, other, 1, get.clone()),
        Ok(Reply::Setting(SettingValue::Integer(2)))
    );
    b.revoke(k).unwrap();
    let (new, _) = b
        .open_session(
            package("org.example.first", true),
            w,
            &[Capability::SettingsLocal],
            0,
        )
        .unwrap();
    assert_eq!(
        send(&mut b, new, 1, get),
        Ok(Reply::Setting(SettingValue::Integer(2)))
    );
}

#[test]
fn event_scope_coalescing_and_unsubscribe() {
    let (mut b, w, k, h) = setup();
    let w2 = b.add_window(false).unwrap();
    let (peer, ph) = b
        .open_session(
            package("org.example.observer", false),
            w,
            &[Capability::LayoutTabs, Capability::LayoutEvents],
            0,
        )
        .unwrap();
    let (other, oh) = b
        .open_session(
            package("org.example.other", false),
            w2,
            &[Capability::LayoutTabs, Capability::LayoutEvents],
            0,
        )
        .unwrap();
    for (s, handle) in [(peer, ph), (other, oh)] {
        assert!(send(
            &mut b,
            s,
            1,
            json!({"op":"subscribeLayout","handle":handle.wire()})
        )
        .is_ok());
    }
    assert!(send(&mut b, k, 1, claim(h, 1, 32, 2)).is_ok());
    assert!(send(&mut b, k, 2, claim(h, 2, 33, 2)).is_ok());
    assert_eq!(
        b.take_event(peer).unwrap().unwrap().snapshot,
        b.snapshot(w).unwrap()
    );
    assert_eq!(b.take_event(peer).unwrap(), None);
    assert_eq!(b.take_event(other).unwrap(), None);
    assert_eq!(b.take_event(k), Err(ErrorCode::PermissionDenied));
    assert!(send(&mut b, k, 3, claim(h, 3, 34, 2)).is_ok());
    assert!(send(
        &mut b,
        peer,
        2,
        json!({"op":"unsubscribeLayout","handle":ph.wire()})
    )
    .is_ok());
    assert_eq!(b.take_event(peer), Err(ErrorCode::PermissionDenied));
    assert!(send(
        &mut b,
        peer,
        3,
        json!({"op":"subscribeLayout","handle":ph.wire()})
    )
    .is_ok());
    assert_eq!(b.take_event(peer).unwrap(), None);
    b.revoke(k).unwrap();
    assert_eq!(
        b.take_event(peer).unwrap().unwrap().snapshot,
        b.snapshot(w).unwrap()
    );
    assert_eq!(b.take_event(other).unwrap(), None);
    b.revoke(peer).unwrap();
    assert_eq!(b.take_event(peer), Err(ErrorCode::ModDisabled));
}

#[test]
fn private_windows_and_resource_caps() {
    let mut b = Broker::new(0);
    assert_eq!(b.add_window(true), Err(ErrorCode::PermissionDenied));
    let w = b.add_window(false).unwrap();
    for _ in 1..MAX_WINDOWS {
        b.add_window(false).unwrap();
    }
    assert_eq!(b.add_window(false), Err(ErrorCode::RateLimited));
    let (first, _) = b
        .open_session(package("org.example.first", false), w, &[], 0)
        .unwrap();
    assert!(matches!(
        b.open_session(package("org.example.first", false), w, &[], 0),
        Err(ErrorCode::Conflict)
    ));
    for i in 1..MAX_SESSIONS {
        b.open_session(package(&format!("org.example.mod-{i}"), false), w, &[], 0)
            .unwrap();
    }
    assert!(matches!(
        b.open_session(package("org.example.extra", false), w, &[], 0),
        Err(ErrorCode::RateLimited)
    ));
    b.revoke(first).unwrap();
    b.open_session(package("org.example.extra", false), w, &[], 0)
        .unwrap();
    b.close_window(w).unwrap();
    b.add_window(false).unwrap();
}

#[test]
fn session_budget_charges_malformed_frames_and_refills_monotonically() {
    let (mut b, _, k, h) = setup();
    for _ in 0..SESSION_BURST {
        assert_eq!(
            b.dispatch(k, b"malformed", 0),
            Err(ErrorCode::InvalidArgument)
        );
    }
    assert_eq!(send(&mut b, k, 1, read(h)), Err(ErrorCode::RateLimited));
    assert_eq!(
        b.dispatch(k, &request(1, read(h)), 99),
        Err(ErrorCode::RateLimited)
    );
    assert!(b.dispatch(k, &request(1, read(h)), 100).is_ok());
    assert_eq!(
        b.dispatch(k, &request(2, read(h)), 99),
        Err(ErrorCode::Internal)
    );
    assert_eq!(
        b.dispatch(k, &request(2, read(h)), 100),
        Err(ErrorCode::RateLimited)
    );
    assert!(b.dispatch(k, &request(2, read(h)), 200).is_ok());
}

#[test]
fn global_budget_bounds_multiple_sessions_and_unknown_peers() {
    let (mut b, w, k, h) = setup();
    b.revoke(k).unwrap();
    for _ in 0..GLOBAL_BURST {
        assert_eq!(send(&mut b, k, 1, read(h)), Err(ErrorCode::ModDisabled));
    }
    let (next, nh) = b
        .open_session(
            package("org.example.next", false),
            w,
            &[Capability::LayoutTabs],
            0,
        )
        .unwrap();
    assert_eq!(send(&mut b, next, 1, read(nh)), Err(ErrorCode::RateLimited));
    assert!(b.dispatch(next, &request(1, read(nh)), 10).is_ok());
}

fn worker(frames: Vec<Value>) -> Vec<u8> {
    json!({"schemaVersion":1,"frames":frames.iter().map(Value::to_string).collect::<Vec<_>>()})
        .to_string()
        .into_bytes()
}
fn envelope(id: u64, action: Value) -> Value {
    json!({"version":1,"requestId":id,"action":action})
}

#[test]
fn declarative_worker_has_only_typed_broker_operations() {
    let (mut b, w, k, h) = setup();
    let program = worker(vec![
        envelope(1, claim(h, 1, 32, 2)),
        envelope(2, json!({"op":"writeSetting","key":"gap","value":4})),
        envelope(3, json!({"op":"readSetting","key":"gap"})),
    ]);
    let replies = run_declarative_worker(&mut b, k, &program, 0).unwrap();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[2], Reply::Setting(SettingValue::Integer(4)));
    b.revoke(k).unwrap();
    stock(&b, w);
}

#[test]
fn worker_denies_synthetic_secret_file_network_process_and_native_requests() {
    let (mut b, w, k, h) = setup();
    for action in [
        json!({"op":"readFile","path":"synthetic-secret.txt"}),
        json!({"op":"network","url":"https://example.invalid"}),
        json!({"op":"readBrowserSecret","field":"cookies"}),
        json!({"op":"process","command":"synthetic"}),
        json!({"op":"nativeCall","address":1}),
        json!({"op":"privateWindow","handle":h.wire()}),
    ] {
        let program = worker(vec![envelope(1, action)]);
        assert_eq!(
            run_declarative_worker(&mut b, k, &program, 0),
            Err(WorkerError::Denied {
                step: 1,
                code: ErrorCode::InvalidArgument
            })
        );
    }
    stock(&b, w);
}

#[test]
fn worker_bounds_program_and_stops_on_first_denial() {
    let (mut b, w, k, h) = setup();
    let bad = worker(vec![envelope(1, read(h)); MAX_WORKER_STEPS + 1]);
    assert_eq!(
        run_declarative_worker(&mut b, k, &bad, 0),
        Err(WorkerError::InvalidProgram)
    );
    assert_eq!(
        run_declarative_worker(&mut b, k, &vec![b' '; MAX_WORKER_BYTES + 1], 0),
        Err(WorkerError::InvalidProgram)
    );
    for invalid in [
        br#"{"schemaVersion":1,"frames":[]}"#.as_slice(),
        br#"{"schemaVersion":1,"frames":["{}"],"loop":true}"#,
        br#"{"schemaVersion":1,"frames":["{}"],"schemaVersion":1}"#,
    ] {
        assert_eq!(
            run_declarative_worker(&mut b, k, invalid, 0),
            Err(WorkerError::InvalidProgram)
        );
    }
    let oversized = json!({"schemaVersion":1,"frames":["x".repeat(MAX_FRAME_BYTES+1)]}).to_string();
    assert_eq!(
        run_declarative_worker(&mut b, k, oversized.as_bytes(), 0),
        Err(WorkerError::InvalidProgram)
    );
    stock(&b, w);
    let program = worker(vec![
        envelope(1, claim(h, 1, 32, 2)),
        envelope(2, json!({"op":"readFile","path":"synthetic"})),
        envelope(3, claim(h, 2, 48, 8)),
    ]);
    assert_eq!(
        run_declarative_worker(&mut b, k, &program, 0),
        Err(WorkerError::Denied {
            step: 2,
            code: ErrorCode::InvalidArgument
        })
    );
    assert_eq!(b.snapshot(w).unwrap().tab_height_px, 32);
    b.revoke(k).unwrap();
    stock(&b, w);
}
