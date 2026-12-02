use bms_broker::{
    Broker, Capability, ErrorCode, Handle, NativeObservation, NativeReconcileOutcome,
    NativeRowModel, NativeRowPlan, NativeRowTarget, NativeTargetError, SessionKey, WindowKey,
};
use bms_sdk::{
    rows::{RowMember, RowModel, ACTIVE, GROUP_HEADER, PRIMARY_ONLY},
    validate, ValidatedMod,
};
use serde_json::{json, Value};

fn package(id: &str, policy: bool) -> ValidatedMod {
    let manifest = json!({
        "schemaVersion":1, "id":id, "name":"Row policy", "version":"0.1.0",
        "sdk":">=0.1.0 <0.2.0", "entry":{"kind":"declarative","path":"layout.json"},
        "capabilities":["ui.layout.tabs","ui.layout.rows"],
        "slots":[{"id":"tab-strip","mode":"exclusive"}], "license":"MIT"
    });
    let mut layout = json!({"tabHeightPx":32,"tabGapPx":2});
    if policy {
        layout["rowPolicy"] =
            json!({"version":1,"rules":[{"group":"activeGroup","minMembers":2,"row":1}]});
    }
    validate(
        manifest.to_string().as_bytes(),
        layout.to_string().as_bytes(),
        None,
    )
    .unwrap()
}

fn observation(window: WindowKey, generation: u64, active: usize) -> NativeObservation {
    let mut items = vec![
        RowMember(80, 80, PRIMARY_ONLY, 0),
        RowMember(56, 56, PRIMARY_ONLY | GROUP_HEADER, 1),
        RowMember(140, 64, 0, 1),
        RowMember(140, 64, 0, 1),
        RowMember(56, 56, PRIMARY_ONLY | GROUP_HEADER, 2),
        RowMember(140, 64, 0, 2),
        RowMember(140, 64, 0, 2),
    ];
    items[active].2 |= ACTIVE;
    NativeObservation {
        generation,
        model: NativeRowModel {
            window,
            model: RowModel {
                width_px: 800,
                height_px: 32,
                gap_px: 2,
                row_gap_px: 4,
                items,
            },
            item_keys: (101..108).collect(),
        },
    }
}

struct Target {
    observed: NativeObservation,
    next: Option<NativeObservation>,
    visible: Vec<u64>,
    reads: usize,
    restores: usize,
    commit_fault: bool,
}

impl Target {
    fn new(window: WindowKey) -> Self {
        Self {
            observed: observation(window, 1, 2),
            next: None,
            visible: vec![],
            reads: 0,
            restores: 0,
            commit_fault: false,
        }
    }
}

impl NativeRowTarget for Target {
    fn observe(&mut self, window: WindowKey) -> Result<NativeObservation, NativeTargetError> {
        self.reads += 1;
        assert_eq!(window, self.observed.model.window);
        let result = self.observed.clone();
        if let Some(next) = self.next.take() {
            self.observed = next;
        }
        Ok(result)
    }
    fn commit_rows(
        &mut self,
        expected: &NativeObservation,
        plan: &NativeRowPlan,
    ) -> Result<(), NativeTargetError> {
        assert!(expected == &self.observed);
        self.visible = plan
            .placements
            .iter()
            .filter(|(_, p)| p.row == 1)
            .map(|(key, _)| *key)
            .collect();
        if self.commit_fault {
            Err(NativeTargetError::Fault)
        } else {
            Ok(())
        }
    }
    fn restore_stock(&mut self, _: WindowKey) -> Result<(), NativeTargetError> {
        self.restores += 1;
        self.visible.clear();
        Ok(())
    }
}

fn open(
    b: &mut Broker,
    w: WindowKey,
    id: &str,
    policy: bool,
    grants: &[Capability],
) -> (SessionKey, Handle) {
    b.open_session(package(id, policy), w, grants, 0).unwrap()
}

const GRANTS: &[Capability] = &[Capability::LayoutTabs, Capability::LayoutRows];
fn send(
    b: &mut Broker,
    s: SessionKey,
    id: u64,
    action: Value,
) -> Result<bms_broker::Reply, ErrorCode> {
    b.dispatch(
        s,
        json!({"version":1,"requestId":id,"action":action})
            .to_string()
            .as_bytes(),
        0,
    )
}

#[test]
fn independent_policy_reacts_to_native_group_changes_and_revocation() {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    let (s, _) = open(&mut b, w, "org.example.policy", true, GRANTS);
    let mut target = Target::new(w);
    assert!(matches!(
        b.reconcile_declared_row_target(s, &mut target),
        Ok(NativeReconcileOutcome::Applied { .. })
    ));
    assert_eq!(target.visible, vec![103, 104]);
    target.observed = observation(w, 2, 5);
    assert!(matches!(
        b.reconcile_declared_row_target(s, &mut target),
        Ok(NativeReconcileOutcome::Applied { .. })
    ));
    assert_eq!(target.visible, vec![106, 107]);
    target.observed = observation(w, 3, 0);
    assert_eq!(
        b.reconcile_declared_row_target(s, &mut target),
        Ok(NativeReconcileOutcome::ModelRefreshed)
    );
    assert!(target.visible.is_empty());
    target.observed = observation(w, 4, 2);
    b.reconcile_declared_row_target(s, &mut target).unwrap();
    b.revoke(s).unwrap();
    assert_eq!(
        b.reconcile_declared_row_target(s, &mut target),
        Err(ErrorCode::ModDisabled)
    );
    assert_eq!(
        b.reconcile_native_target(w, &mut target),
        Ok(NativeReconcileOutcome::Stock)
    );
    assert!(target.visible.is_empty());
}

#[test]
fn consent_owner_and_manual_mutation_checks_run_before_policy_execution() {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    let mut target = Target::new(w);
    let (denied, _) = open(
        &mut b,
        w,
        "org.example.denied",
        true,
        &[Capability::LayoutTabs],
    );
    assert_eq!(
        b.reconcile_declared_row_target(denied, &mut target),
        Err(ErrorCode::PermissionDenied)
    );
    let (s, h) = open(&mut b, w, "org.example.policy", true, GRANTS);
    assert_eq!(
        send(
            &mut b,
            s,
            1,
            json!({"op":"claimLayout","handle":h.wire(),"revision":1,"tabHeightPx":32,"tabGapPx":2})
        ),
        Err(ErrorCode::PermissionDenied)
    );
    let (other, other_h) = open(&mut b, w, "org.example.manual", false, GRANTS);
    send(&mut b,other,1,json!({"op":"claimLayout","handle":other_h.wire(),"revision":1,"tabHeightPx":32,"tabGapPx":2})).unwrap();
    assert_eq!(
        b.reconcile_declared_row_target(s, &mut target),
        Err(ErrorCode::Conflict)
    );
    assert_eq!(target.reads, 0);
}

#[test]
fn generation_change_before_commit_keeps_stock_without_retries() {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    let (s, _) = open(&mut b, w, "org.example.policy", true, GRANTS);
    let mut target = Target::new(w);
    target.next = Some(observation(w, 2, 5));
    assert_eq!(
        b.reconcile_declared_row_target(s, &mut target),
        Ok(NativeReconcileOutcome::ModelRefreshed)
    );
    assert!(target.visible.is_empty());
    assert!(b.row_plan(w).unwrap().is_none());
    assert!(matches!(
        b.reconcile_declared_row_target(s, &mut target),
        Ok(NativeReconcileOutcome::Applied { .. })
    ));
    assert_eq!(target.visible, vec![106, 107]);
}

#[test]
fn partial_commit_retires_policy_session_and_restores_stock() {
    let mut b = Broker::new(0);
    let w = b.add_window(false).unwrap();
    let (s, _) = open(&mut b, w, "org.example.policy", true, GRANTS);
    let mut target = Target::new(w);
    target.commit_fault = true;
    assert_eq!(
        b.reconcile_declared_row_target(s, &mut target),
        Ok(NativeReconcileOutcome::Revoked)
    );
    assert!(target.visible.is_empty());
    assert_eq!(
        b.reconcile_declared_row_target(s, &mut target),
        Err(ErrorCode::ModDisabled)
    );
}
