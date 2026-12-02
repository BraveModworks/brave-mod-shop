use bms_broker::{
    Broker, Capability, ErrorCode, GuestChannel, Handle, HostChannel, NativeObservation,
    NativeReconcileOutcome, NativeRowModel, NativeRowPlan, NativeRowTarget, NativeTargetError,
    Reply, SessionKey, WindowKey, MAX_FRAME_BYTES,
};
use bms_sdk::{
    rows::{RowMember, RowModel, ACTIVE, COLLAPSED_HEADER, GROUP_HEADER, PRIMARY_ONLY},
    validate,
};
use serde_json::{json, Value};

fn capture(window: WindowKey) -> NativeRowModel {
    NativeRowModel {
        window,
        model: RowModel {
            width_px: 640,
            height_px: 32,
            gap_px: 2,
            row_gap_px: 4,
            items: vec![
                RowMember(56, 56, PRIMARY_ONLY | GROUP_HEADER | COLLAPSED_HEADER, 1),
                RowMember(56, 56, PRIMARY_ONLY | GROUP_HEADER, 2),
                RowMember(140, 64, ACTIVE, 2),
                RowMember(140, 64, 0, 2),
                RowMember(140, 64, 0, 0),
            ],
        },
        item_keys: vec![401, 509, 607, 809, 997],
    }
}
fn setup() -> (Broker, WindowKey, SessionKey, Handle, NativeRowModel) {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    let c = capture(w);
    b.publish_native_rows(w, 1, Some(c.clone())).unwrap();
    let p=validate(br#"{"schemaVersion":1,"id":"org.example.visible","name":"Rows","version":"0.1.0","sdk":">=0.1.0 <0.2.0","entry":{"kind":"declarative","path":"layout.json"},"capabilities":["ui.layout.tabs","ui.layout.rows"],"slots":[{"id":"tab-strip","mode":"exclusive"}],"license":"MIT"}"#,br#"{"tabHeightPx":32,"tabGapPx":2}"#,None).unwrap();
    let (s, h) = b
        .open_session(p, w, &[Capability::LayoutTabs, Capability::LayoutRows], 0)
        .unwrap();
    (b, w, s, h, c)
}
fn request(id: u64, action: Value) -> Vec<u8> {
    json!({"version":1,"requestId":id,"action":action})
        .to_string()
        .into_bytes()
}
fn claim(b: &mut Broker, s: SessionKey, h: Handle, id: u64, rev: u64) -> Result<Reply, ErrorCode> {
    b.dispatch(
        s,
        &request(
            id,
            json!({"op":"claimRows","handle":h.wire(),"revision":rev,"rows":[0,0,1,1,0]}),
        ),
        0,
    )
}
struct Target {
    observation: NativeObservation,
    visible_rows: bool,
    observe_error: bool,
    commit_error: Option<NativeTargetError>,
    restore_error: bool,
    observed: usize,
    commits: usize,
    restores: usize,
}
impl Target {
    fn new(model: NativeRowModel) -> Self {
        Self {
            observation: NativeObservation {
                generation: 1,
                model,
            },
            visible_rows: false,
            observe_error: false,
            commit_error: None,
            restore_error: false,
            observed: 0,
            commits: 0,
            restores: 0,
        }
    }
}
impl NativeRowTarget for Target {
    fn observe(&mut self, window: WindowKey) -> Result<NativeObservation, NativeTargetError> {
        self.observed += 1;
        assert_eq!(window, self.observation.model.window);
        if self.observe_error {
            return Err(NativeTargetError::Unavailable);
        }
        Ok(self.observation.clone())
    }

    fn commit_rows(
        &mut self,
        expected: &NativeObservation,
        plan: &NativeRowPlan,
    ) -> Result<(), NativeTargetError> {
        self.commits += 1;
        assert_eq!(expected.generation, self.observation.generation);
        assert!(expected.model == self.observation.model);
        assert_eq!(plan.window, expected.model.window);
        assert_eq!(plan.generation, expected.generation);
        assert_eq!(
            plan.placements.iter().map(|p| p.0).collect::<Vec<_>>(),
            expected.model.item_keys
        );
        // A stale target refuses before touching geometry. A fault can
        // simulate an incomplete commit that must be restored.
        if self.commit_error == Some(NativeTargetError::Stale) {
            return Err(NativeTargetError::Stale);
        }
        self.visible_rows = true;
        if let Some(error) = self.commit_error {
            return Err(error);
        }
        Ok(())
    }

    fn restore_stock(&mut self, window: WindowKey) -> Result<(), NativeTargetError> {
        assert_eq!(window, self.observation.model.window);
        self.restores += 1;
        if self.restore_error {
            return Err(NativeTargetError::Fault);
        }
        self.visible_rows = false;
        Ok(())
    }
}

#[test]
fn reconcile_only_commits_current_authorized_plan_and_restores_after_revoke() {
    let (mut b, w, s, h, c) = setup();
    let mut target = Target::new(c);
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Ok(NativeReconcileOutcome::Stock)
    );
    assert_eq!(target.commits, 0);
    claim(&mut b, s, h, 1, 2).unwrap();
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Ok(NativeReconcileOutcome::Applied { revision: 3 })
    );
    assert!(target.visible_rows);
    b.revoke(s).unwrap();
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Ok(NativeReconcileOutcome::Stock)
    );
    assert!(!target.visible_rows);
    assert_eq!(target.commits, 1);
}

#[test]
fn reconcile_new_generation_restores_before_a_new_claim() {
    let (mut b, w, s, h, c) = setup();
    let mut target = Target::new(c);
    claim(&mut b, s, h, 1, 2).unwrap();
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Ok(NativeReconcileOutcome::Applied { revision: 3 })
    );
    target.observation.generation = 2;
    target.observation.model.item_keys[2] = 1001;
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Ok(NativeReconcileOutcome::ModelRefreshed)
    );
    assert!(!target.visible_rows);
    assert_eq!(target.commits, 1);
    assert_eq!(claim(&mut b, s, h, 2, 3), Err(ErrorCode::StaleState));
    claim(&mut b, s, h, 3, 4).unwrap();
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Ok(NativeReconcileOutcome::Applied { revision: 5 })
    );
    assert_eq!(target.commits, 2);
}

#[test]
fn reconcile_same_generation_drift_revokes_entire_window() {
    let (mut b, w, s, h, c) = setup();
    let mut target = Target::new(c);
    claim(&mut b, s, h, 1, 2).unwrap();
    target.observation.model.item_keys[2] = 1001;
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Ok(NativeReconcileOutcome::Revoked)
    );
    assert_eq!(target.commits, 0);
    assert_eq!(target.restores, 1);
    assert_eq!(b.snapshot(w), Err(ErrorCode::InvalidHandle));
    assert_eq!(claim(&mut b, s, h, 2, 3), Err(ErrorCode::ModDisabled));
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Err(ErrorCode::InvalidHandle)
    );
    assert_eq!(target.observed, 1);
    assert_eq!(target.restores, 1);
}

#[test]
fn failed_or_stale_commit_revokes_and_repairs_partial_layout() {
    for failure in [NativeTargetError::Stale, NativeTargetError::Fault] {
        let (mut b, w, s, h, c) = setup();
        let mut target = Target::new(c);
        claim(&mut b, s, h, 1, 2).unwrap();
        target.commit_error = Some(failure);
        assert_eq!(
            b.reconcile_native_target(w, &mut target),
            Ok(NativeReconcileOutcome::Revoked)
        );
        assert_eq!(target.commits, 1);
        assert_eq!(target.restores, 1);
        assert!(!target.visible_rows);
        assert_eq!(b.snapshot(w), Err(ErrorCode::InvalidHandle));
        assert_eq!(claim(&mut b, s, h, 2, 3), Err(ErrorCode::ModDisabled));
    }
}

#[test]
fn failed_restoration_never_retries_and_requires_owned_preview_recovery() {
    for with_claim in [false, true] {
        let (mut b, w, s, h, c) = setup();
        let mut target = Target::new(c);
        if with_claim {
            claim(&mut b, s, h, 1, 2).unwrap();
            target.commit_error = Some(NativeTargetError::Fault);
        }
        target.restore_error = true;
        assert_eq!(
            b.reconcile_native_target(w, &mut target),
            Ok(NativeReconcileOutcome::RecoveryRequired)
        );
        assert_eq!(b.snapshot(w), Err(ErrorCode::InvalidHandle));
        assert_eq!(target.restores, 1);
        assert_eq!(
            b.reconcile_native_target(w, &mut target),
            Err(ErrorCode::InvalidHandle)
        );
        assert_eq!(target.restores, 1);
        assert_eq!(claim(&mut b, s, h, 2, 3), Err(ErrorCode::ModDisabled));
    }
}

#[test]
fn unavailable_or_invalid_native_observation_refuses_all_grants() {
    for case in 0..3 {
        let (mut b, w, s, h, c) = setup();
        let mut target = Target::new(c);
        claim(&mut b, s, h, 1, 2).unwrap();
        match case {
            0 => target.observe_error = true,
            1 => target.observation.generation = 0,
            _ => {
                target.observation.generation = 2;
                target.observation.model.item_keys[1] = target.observation.model.item_keys[0];
            }
        }
        assert_eq!(
            b.reconcile_native_target(w, &mut target),
            Ok(NativeReconcileOutcome::Revoked)
        );
        assert_eq!(target.commits, 0);
        assert_eq!(target.restores, 1);
        assert_eq!(b.snapshot(w), Err(ErrorCode::InvalidHandle));
    }
}

#[test]
fn failed_restore_after_fresh_generation_removes_new_model_too() {
    let (mut b, w, s, h, c) = setup();
    let mut target = Target::new(c);
    claim(&mut b, s, h, 1, 2).unwrap();
    target.observation.generation = 2;
    target.restore_error = true;
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Ok(NativeReconcileOutcome::RecoveryRequired)
    );
    assert_eq!(target.restores, 1);
    assert_eq!(target.commits, 0);
    assert_eq!(b.snapshot(w), Err(ErrorCode::InvalidHandle));
    assert_eq!(claim(&mut b, s, h, 2, 4), Err(ErrorCode::ModDisabled));
}
#[test]
fn collapsed_header_only_topology_and_native_order_are_preserved() {
    let (mut b, w, s, h, c) = setup();
    assert!(b.resolve_native_rows(w, 1, 2, &c).unwrap().is_none());
    let Reply::Rows(snapshot) = b
        .dispatch(
            s,
            &request(1, json!({"op":"readRows","handle":h.wire()})),
            0,
        )
        .unwrap()
    else {
        panic!("wrong reply")
    };
    assert_eq!(snapshot.model, c.model);
    assert_eq!(snapshot.revision, 2);
    claim(&mut b, s, h, 2, 2).unwrap();
    let plan = b.resolve_native_rows(w, 1, 3, &c).unwrap().unwrap();
    assert_eq!(plan.generation, 1);
    assert_eq!(plan.revision, 3);
    assert_eq!(plan.height_px, 68);
    assert_eq!(
        plan.placements.iter().map(|p| p.0).collect::<Vec<_>>(),
        c.item_keys
    );
    assert_eq!(
        plan.placements.iter().map(|p| p.1.row).collect::<Vec<_>>(),
        vec![0, 0, 1, 1, 0]
    );
    b.revoke(s).unwrap();
    assert!(b.resolve_native_rows(w, 1, 4, &c).unwrap().is_none());
    assert!(matches!(
        b.resolve_native_rows(w, 1, 3, &c),
        Err(ErrorCode::StaleState)
    ));
}
#[test]
fn new_generation_rejects_stale_claim_even_for_identical_metadata() {
    let (mut b, w, s, h, c) = setup();
    claim(&mut b, s, h, 1, 2).unwrap();
    b.publish_native_rows(w, 2, Some(c.clone())).unwrap();
    assert!(b.row_plan(w).unwrap().is_none());
    assert!(matches!(
        b.resolve_native_rows(w, 1, 3, &c),
        Err(ErrorCode::StaleState)
    ));
    assert_eq!(claim(&mut b, s, h, 2, 3), Err(ErrorCode::StaleState));
    assert_eq!(
        b.publish_native_rows(w, 1, Some(c.clone())),
        Err(ErrorCode::StaleState)
    );
    assert_eq!(
        b.publish_native_rows(w, 2, Some(c.clone())),
        Err(ErrorCode::StaleState)
    );
    assert!(b.resolve_native_rows(w, 2, 4, &c).unwrap().is_none());
    claim(&mut b, s, h, 3, 4).unwrap();
    let mut changed = c.clone();
    changed.item_keys[2] = 1003;
    assert!(matches!(
        b.resolve_native_rows(w, 2, 5, &changed),
        Err(ErrorCode::StaleState)
    ));
    changed = c.clone();
    changed.model.width_px = 800;
    assert!(matches!(
        b.resolve_native_rows(w, 2, 5, &changed),
        Err(ErrorCode::StaleState)
    ));
    b.publish_native_rows(w, 3, Some(changed.clone())).unwrap();
    assert!(b.resolve_native_rows(w, 3, 6, &changed).unwrap().is_none());
}
#[test]
fn invalid_fresh_capture_clears_row_authority_and_generation_cannot_be_reused() {
    let (mut b, w, s, h, c) = setup();
    claim(&mut b, s, h, 1, 2).unwrap();
    let mut bad = c.clone();
    bad.item_keys[2] = bad.item_keys[1];
    assert_eq!(
        b.publish_native_rows(w, 2, Some(bad)),
        Err(ErrorCode::InvalidArgument)
    );
    assert!(b.row_plan(w).unwrap().is_none());
    assert!(matches!(
        b.resolve_native_rows(w, 2, 4, &c),
        Err(ErrorCode::StaleState)
    ));
    assert_eq!(
        b.publish_native_rows(w, 2, Some(c.clone())),
        Err(ErrorCode::StaleState)
    );
    assert_eq!(
        b.dispatch(
            s,
            &request(2, json!({"op":"readRows","handle":h.wire()})),
            0
        ),
        Err(ErrorCode::UnsupportedBuild)
    );
    let mut bad = c.clone();
    bad.model.items.swap(1, 2);
    assert_eq!(
        b.publish_native_rows(w, 3, Some(bad)),
        Err(ErrorCode::InvalidArgument)
    );
    b.publish_native_rows(w, 4, Some(c.clone())).unwrap();
    b.publish_native_rows(w, 5, None).unwrap();
    assert!(b.row_plan(w).unwrap().is_none());
    assert!(matches!(
        b.resolve_native_rows(w, 5, 7, &c),
        Err(ErrorCode::StaleState)
    ));
}
#[test]
fn capture_is_scoped_to_window_and_synthetic_refresh_discards_binding() {
    let (mut b, w, s, h, c) = setup();
    let other = b.add_window(false).unwrap();
    assert_eq!(
        b.publish_native_rows(other, 1, Some(c.clone())),
        Err(ErrorCode::InvalidArgument)
    );
    let o = capture(other);
    b.publish_native_rows(other, 2, Some(o.clone())).unwrap();
    claim(&mut b, s, h, 1, 2).unwrap();
    assert!(matches!(
        b.resolve_native_rows(w, 1, 3, &o),
        Err(ErrorCode::StaleState)
    ));
    assert!(matches!(
        b.resolve_native_rows(other, 2, 3, &c),
        Err(ErrorCode::StaleState)
    ));
    b.replace_row_model(w, Some(c.model.clone())).unwrap();
    claim(&mut b, s, h, 2, 4).unwrap(); // synthetic only
    assert!(matches!(
        b.resolve_native_rows(w, 1, 5, &c),
        Err(ErrorCode::StaleState)
    ));
    b.close_window(w).unwrap();
    assert!(matches!(
        b.resolve_native_rows(w, 1, 5, &c),
        Err(ErrorCode::InvalidHandle)
    ));
}
#[test]
fn guest_channel_never_serializes_native_tokens_and_revocation_invalidates_plan() {
    let (mut b, w, s, h, c) = setup();
    let (mut host, key) = HostChannel::new(s).unwrap();
    let mut guest = GuestChannel::from_bootstrap(&key);
    let packet = guest
        .request(&request(1, json!({"op":"readRows","handle":h.wire()})))
        .unwrap();
    let result = host.receive(&mut b, &packet, 0).unwrap();
    let body = guest.response(&result).unwrap();
    assert!(body.len() <= MAX_FRAME_BYTES);
    let data: Value = serde_json::from_slice(body).unwrap();
    assert_eq!(
        data["snapshot"]["model"],
        serde_json::to_value(&c.model).unwrap()
    );
    assert!(data["snapshot"].get("itemKeys").is_none());
    assert!(data["snapshot"].get("generation").is_none());
    assert!(data["snapshot"].get("window").is_none());
    let packet = guest
        .request(&request(
            2,
            json!({"op":"claimRows","handle":h.wire(),"revision":2,"rows":[0,0,1,1,0]}),
        ))
        .unwrap();
    let result = host.receive(&mut b, &packet, 0).unwrap();
    guest.response(&result).unwrap();
    assert!(b.resolve_native_rows(w, 1, 3, &c).unwrap().is_some());
    host.close(&mut b).unwrap();
    assert!(b.resolve_native_rows(w, 1, 4, &c).unwrap().is_none());
}
