use bms_broker::{
    native_command_runtime::{Dispatch, RuntimeError, Scope},
    native_tab_group_runtime::{
        TabGroupCallback, TabGroupEffect, TabGroupEvent, TabGroupOutcome, TabGroupPort,
        TabGroupRuntime,
    },
};
use bms_sdk::{
    pack_directory,
    tab_groups::{
        DragFeedback, DragHit, DragSample, DropTarget, Group, GroupAction, GroupIntent, Tab,
        TabGroupModel,
    },
};
use ring::digest::{digest, SHA256};
use std::{num::NonZeroU32, path::Path};

const SCOPE: Scope = Scope {
    profile: 1,
    window: 2,
    target_generation: 3,
    private: false,
};

fn id(number: u32) -> NonZeroU32 {
    NonZeroU32::new(number).unwrap()
}

fn bundle() -> (Vec<u8>, [u8; 32]) {
    let bytes =
        pack_directory(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tab-groups"))
            .unwrap();
    let approved = digest(&SHA256, &bytes).as_ref().try_into().unwrap();
    (bytes, approved)
}

fn runtime() -> TabGroupRuntime {
    let (bytes, approved) = bundle();
    TabGroupRuntime::from_approved_bytes(&bytes, Some(approved), SCOPE, true).unwrap()
}

struct Port {
    model: TabGroupModel,
    available: bool,
    answer: Dispatch,
    restore: bool,
    effects: Vec<TabGroupEffect>,
    restored: usize,
}

impl Default for Port {
    fn default() -> Self {
        Self {
            model: TabGroupModel {
                revision: 8,
                tabs: [(1, None), (2, None), (3, Some(10)), (4, Some(10))]
                    .into_iter()
                    .map(|(tab, group)| Tab {
                        id: id(tab),
                        group: group.map(id),
                        pinned: false,
                        split: false,
                    })
                    .collect(),
                groups: vec![Group {
                    id: id(10),
                    collapsed: false,
                    named: false,
                    saved: false,
                }],
                active: id(1),
                single_selection: true,
                editable: true,
            },
            available: true,
            answer: Dispatch::Executed,
            restore: true,
            effects: Vec::new(),
            restored: 0,
        }
    }
}

impl TabGroupPort for Port {
    fn capture(&mut self, scope: Scope) -> Option<TabGroupModel> {
        assert_eq!(scope, SCOPE);
        self.available.then(|| self.model.clone())
    }

    fn apply_if_current(
        &mut self,
        callback: TabGroupCallback,
        expected: &TabGroupModel,
        effect: TabGroupEffect,
    ) -> Dispatch {
        assert_eq!(callback.scope, SCOPE);
        assert_eq!(callback.revision, self.model.revision);
        assert_eq!(expected, &self.model);
        self.effects.push(effect);
        self.answer
    }

    fn restore_stock(&mut self, scope: Scope) -> bool {
        assert_eq!(scope, SCOPE);
        self.restored += 1;
        self.restore
    }
}

fn event(sequence: u64, revision: u64, event: TabGroupEvent) -> TabGroupCallback {
    TabGroupCallback {
        scope: SCOPE,
        sequence,
        revision,
        event,
    }
}

fn drag(at_ms: u64) -> DragSample {
    DragSample {
        source: id(1),
        hit: DragHit::PrimaryCenter(DropTarget::Tab(id(2))),
        at_ms,
    }
}

#[test]
fn admission_requires_exact_digest_regular_scope_and_exclusive_slot() {
    let (bytes, approved) = bundle();
    assert!(matches!(
        TabGroupRuntime::from_approved_bytes(&bytes, Some([0; 32]), SCOPE, true),
        Err(RuntimeError::ConsentRequired)
    ));
    assert!(matches!(
        TabGroupRuntime::from_approved_bytes(
            &bytes,
            Some(approved),
            Scope {
                private: true,
                ..SCOPE
            },
            true
        ),
        Err(RuntimeError::Refused)
    ));
    assert!(matches!(
        TabGroupRuntime::from_approved_bytes(&bytes, Some(approved), SCOPE, false),
        Err(RuntimeError::Refused)
    ));
}

#[test]
fn package_dwell_and_collapse_dispatch_only_on_fresh_scoped_callbacks() {
    let mut port = Port::default();
    let mut runtime = runtime();
    let begin = event(1, 8, TabGroupEvent::DragSample(drag(100)));
    let wrong = TabGroupCallback {
        scope: Scope {
            target_generation: 2,
            ..SCOPE
        },
        ..begin
    };
    assert_eq!(
        runtime.dispatch(&mut port, wrong),
        Err(RuntimeError::Refused)
    );
    assert_eq!(
        runtime.dispatch(&mut port, begin),
        Ok(TabGroupOutcome::Drag(DragFeedback::Pending))
    );
    assert_eq!(
        runtime.dispatch(&mut port, event(2, 8, TabGroupEvent::ModelChanged)),
        Ok(TabGroupOutcome::Stock)
    );
    let drop = event(3, 8, TabGroupEvent::Drop(drag(350)));
    assert_eq!(
        runtime.dispatch(&mut port, drop),
        Ok(TabGroupOutcome::Applied)
    );
    assert_eq!(
        runtime.dispatch(&mut port, drop),
        Err(RuntimeError::Refused)
    );
    assert_eq!(
        runtime.dispatch(&mut port, event(4, 7, TabGroupEvent::ModelChanged)),
        Err(RuntimeError::Refused)
    );
    assert_eq!(
        runtime.dispatch(&mut port, event(5, 8, TabGroupEvent::ModelChanged)),
        Ok(TabGroupOutcome::Applied)
    );
    assert_eq!(
        port.effects,
        [
            TabGroupEffect::Action(GroupIntent {
                revision: 8,
                action: GroupAction::Create {
                    source: id(1),
                    target: id(2)
                }
            }),
            TabGroupEffect::Action(GroupIntent {
                revision: 8,
                action: GroupAction::SetCollapsed {
                    group: id(10),
                    collapsed: true
                }
            }),
        ]
    );
}

#[test]
fn unavailable_or_changed_same_revision_retires_and_restores_stock() {
    for drift in [false, true] {
        let mut port = Port::default();
        let mut runtime = runtime();
        runtime
            .dispatch(&mut port, event(1, 8, TabGroupEvent::DragSample(drag(100))))
            .unwrap();
        if drift {
            port.model.active = id(2);
        } else {
            port.available = false;
        }
        assert_eq!(
            runtime.dispatch(&mut port, event(2, 8, TabGroupEvent::Drop(drag(400)))),
            Err(RuntimeError::Retired)
        );
        assert_eq!(
            runtime.dispatch(&mut port, event(3, 8, TabGroupEvent::ModelChanged)),
            Err(RuntimeError::Retired)
        );
        assert_eq!(port.restored, 1);
        assert!(port.effects.is_empty());
    }
}

#[test]
fn fault_or_failed_revocation_latches_recovery() {
    for fault in [false, true] {
        let mut port = Port {
            answer: Dispatch::Fault,
            restore: fault,
            ..Port::default()
        };
        let mut runtime = runtime();
        let first = if fault {
            runtime
                .dispatch(&mut port, event(1, 8, TabGroupEvent::ModelChanged))
                .map(|_| ())
        } else {
            runtime.revoke(&mut port)
        };
        assert_eq!(first, Err(RuntimeError::RecoveryRequired));
        assert_eq!(
            runtime.revoke(&mut port),
            Err(RuntimeError::RecoveryRequired)
        );
        assert_eq!(port.restored, 1);
    }
}
