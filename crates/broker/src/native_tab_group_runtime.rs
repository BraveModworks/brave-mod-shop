//! Host-only coordination for a reviewed, digest-bound tab group policy.
use crate::native_command_runtime::{approved_package, Dispatch, RuntimeError, Scope};
use bms_sdk::tab_groups::{
    DragFeedback, DragSample, GroupAppearance, GroupDrag, GroupDrop, GroupId, GroupIntent,
    TabGroupModel, TabGroupPolicy, TabId,
};
use bms_sdk::ValidatedMod;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabGroupEvent {
    DragSample(DragSample),
    Drop(DragSample),
    CancelDrag,
    /// A valid drag capture with no hit target. Validate the model before
    /// clearing the gesture; an unavailable model retires the session.
    DragOutside(TabId),
    /// A decoder rejected the capture. Retire only the authenticated scope.
    MalformedCapture,
    ModelChanged,
    HeaderActivated {
        group: GroupId,
        remembered: Option<TabId>,
    },
    Ungroup(GroupId),
    Appearance {
        group: GroupId,
        remembered: Option<TabId>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabGroupCallback {
    pub scope: Scope,
    pub sequence: u64,
    pub revision: u64,
    pub event: TabGroupEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabGroupEffect {
    Action(GroupIntent),
    KeepGroup,
    Appearance {
        group: GroupId,
        value: Option<GroupAppearance>,
    },
}

/// Implement in the trusted adapter on the browser's UI thread. Capture
/// rejects unsupported, private, closing, or mismatched targets. Before any
/// effect, revalidate the whole model, slot, callback origin and (where
/// applicable) current native user gesture. Refusal means no effect occurred.
pub trait TabGroupPort {
    fn capture(&mut self, scope: Scope) -> Option<TabGroupModel>;

    fn apply_if_current(
        &mut self,
        callback: TabGroupCallback,
        expected: &TabGroupModel,
        effect: TabGroupEffect,
    ) -> Dispatch;

    /// Restore stock presentation and gesture handling for the bound strip.
    /// Keep completed user-directed native membership edits.
    fn restore_stock(&mut self, scope: Scope) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabGroupOutcome {
    Stock,
    Drag(DragFeedback),
    Applied,
}

/// A scoped decision that has not yet been applied by the native adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabGroupPlan {
    Stock,
    Drag(DragFeedback),
    Effect(TabGroupEffect),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lifecycle {
    Active,
    Retired,
    RecoveryRequired,
}

/// Isolated host policy coordinator. Admission and exclusive slot ownership
/// are supplied by the trusted controller. There is no guest endpoint.
pub struct TabGroupRuntime {
    scope: Scope,
    package: ValidatedMod,
    policy: TabGroupPolicy,
    drag: GroupDrag,
    last_sequence: u64,
    last_model: Option<TabGroupModel>,
    dragging: bool,
    lifecycle: Lifecycle,
}

impl TabGroupRuntime {
    pub fn from_approved_bytes(
        bytes: &[u8],
        approved_digest: Option<[u8; 32]>,
        scope: Scope,
        exclusive_slot: bool,
    ) -> Result<Self, RuntimeError> {
        Self::from_approved_bytes_with_limit(bytes, approved_digest, scope, exclusive_slot, 0)
    }

    /// Admit an approved package with an optional validated per-stack cap (`0`
    /// uses the bundle's declared default).
    pub fn from_approved_bytes_with_limit(
        bytes: &[u8],
        approved_digest: Option<[u8; 32]>,
        scope: Scope,
        exclusive_slot: bool,
        max_stack_members: u16,
    ) -> Result<Self, RuntimeError> {
        if !exclusive_slot
            || scope.private
            || scope.profile == 0
            || scope.window == 0
            || scope.target_generation == 0
        {
            return Err(RuntimeError::Refused);
        }
        let package = approved_package(bytes, approved_digest)?;
        let limit = package
            .resolve_tab_group_max_members((max_stack_members != 0).then_some(max_stack_members))
            .map_err(|_| RuntimeError::InvalidBundle)?;
        let policy = package
            .tab_group_policy()
            .ok_or(RuntimeError::InvalidBundle)?
            .with_max_members(limit)
            .map_err(|_| RuntimeError::InvalidBundle)?;
        Ok(Self {
            scope,
            package,
            policy,
            drag: GroupDrag::default(),
            last_sequence: 0,
            last_model: None,
            dragging: false,
            lifecycle: Lifecycle::Active,
        })
    }

    pub fn dispatch(
        &mut self,
        port: &mut impl TabGroupPort,
        callback: TabGroupCallback,
    ) -> Result<TabGroupOutcome, RuntimeError> {
        if !self.begin(callback)? {
            return Ok(TabGroupOutcome::Stock);
        }
        let model = port.capture(self.scope);
        let plan = match self.evaluate(callback, model.as_ref()) {
            Ok(plan) => plan,
            Err(RuntimeError::Retired) => {
                self.revoke(port)?;
                return Err(RuntimeError::Retired);
            }
            Err(error) => return Err(error),
        };
        let effect = match plan {
            TabGroupPlan::Stock => return Ok(TabGroupOutcome::Stock),
            TabGroupPlan::Drag(feedback) => return Ok(TabGroupOutcome::Drag(feedback)),
            TabGroupPlan::Effect(effect) => effect,
        };
        let model = model.as_ref().ok_or(RuntimeError::Retired)?;
        match port.apply_if_current(callback, model, effect) {
            Dispatch::Executed => Ok(TabGroupOutcome::Applied),
            Dispatch::Refused => Err(RuntimeError::Refused),
            Dispatch::Retired => {
                self.revoke(port)?;
                Err(RuntimeError::Retired)
            }
            Dispatch::Fault => {
                self.cancel_drag();
                self.lifecycle = Lifecycle::RecoveryRequired;
                port.restore_stock(self.scope);
                Err(RuntimeError::RecoveryRequired)
            }
        }
    }

    pub fn drag_presentation_flags(&self) -> u32 {
        if self.active().is_err() {
            return 0;
        }
        let presentation = self.policy.drag_presentation();
        u32::from(presentation.hold_other_tabs)
            | (u32::from(presentation.animate_member_reorder) << 1)
    }

    /// The row planner and group coordinator use the very same admitted
    /// package. A different scope or a retired session cannot claim rows.
    /// Access does not confer authority to mutate a browser view.
    pub fn layout_package(&self, scope: Scope) -> Option<&ValidatedMod> {
        (self.scope == scope && self.active().is_ok()).then_some(&self.package)
    }

    /// Plan for a trusted value-only adapter. The caller must revalidate
    /// its native scope and model before use. Retired requires the caller
    /// to disable the session and restore stock presentation immediately.
    pub fn plan(
        &mut self,
        callback: TabGroupCallback,
        model: Option<&TabGroupModel>,
    ) -> Result<TabGroupPlan, RuntimeError> {
        if !self.begin(callback)? {
            return Ok(TabGroupPlan::Stock);
        }
        let result = self.evaluate(callback, model);
        if matches!(result, Err(RuntimeError::Retired)) {
            self.retire()?;
        }
        result
    }

    fn begin(&mut self, callback: TabGroupCallback) -> Result<bool, RuntimeError> {
        self.active()?;
        if callback.scope != self.scope || callback.sequence <= self.last_sequence {
            return Err(RuntimeError::Refused);
        }
        self.last_sequence = callback.sequence;
        if callback.event == TabGroupEvent::CancelDrag {
            self.cancel_drag();
            return Ok(false);
        }
        Ok(true)
    }

    fn evaluate(
        &mut self,
        callback: TabGroupCallback,
        model: Option<&TabGroupModel>,
    ) -> Result<TabGroupPlan, RuntimeError> {
        let model = model.ok_or(RuntimeError::Retired)?;
        let drift = self.last_model.as_ref().is_some_and(|last| {
            model.revision < last.revision || (model.revision == last.revision && model != last)
        });
        if !model.valid() || drift {
            return Err(RuntimeError::Retired);
        }
        self.last_model = Some(model.clone());
        if callback.revision != model.revision {
            self.cancel_drag();
            return Err(RuntimeError::Refused);
        }
        let effect = match callback.event {
            TabGroupEvent::DragSample(sample) => {
                self.dragging = true;
                return Ok(TabGroupPlan::Drag(self.drag.observe(
                    &self.policy,
                    model,
                    sample,
                )));
            }
            TabGroupEvent::Drop(sample) => {
                self.dragging = false;
                match self.drag.release(&self.policy, model, sample) {
                    GroupDrop::Stock => None,
                    GroupDrop::KeepGroup => Some(TabGroupEffect::KeepGroup),
                    GroupDrop::Apply(intent) => Some(TabGroupEffect::Action(intent)),
                }
            }
            TabGroupEvent::DragOutside(source) => {
                if !model.tabs.iter().any(|tab| tab.id == source) {
                    return Err(RuntimeError::Retired);
                }
                self.cancel_drag();
                None
            }
            TabGroupEvent::MalformedCapture => return Err(RuntimeError::Retired),
            TabGroupEvent::CancelDrag => None,
            TabGroupEvent::ModelChanged if self.dragging => None,
            TabGroupEvent::ModelChanged => {
                self.policy.next_collapse(model).map(TabGroupEffect::Action)
            }
            TabGroupEvent::HeaderActivated { group, remembered } => self
                .policy
                .activate_member(model, group, remembered)
                .map(TabGroupEffect::Action),
            TabGroupEvent::Ungroup(group) => self
                .policy
                .ungroup(model, group)
                .map(TabGroupEffect::Action),
            TabGroupEvent::Appearance { group, remembered }
                if model.groups.iter().any(|entry| entry.id == group) =>
            {
                Some(TabGroupEffect::Appearance {
                    group,
                    value: self.policy.appearance(model, group, remembered),
                })
            }
            TabGroupEvent::Appearance { .. } => None,
        };
        Ok(effect.map_or(TabGroupPlan::Stock, TabGroupPlan::Effect))
    }

    /// Clear all callback authority before the adapter restores the native UI.
    pub fn retire(&mut self) -> Result<(), RuntimeError> {
        self.active()?;
        self.cancel_drag();
        self.last_model = None;
        self.lifecycle = Lifecycle::Retired;
        Ok(())
    }

    fn cancel_drag(&mut self) {
        self.drag.cancel();
        self.dragging = false;
    }

    fn active(&self) -> Result<(), RuntimeError> {
        match self.lifecycle {
            Lifecycle::Active => Ok(()),
            Lifecycle::Retired => Err(RuntimeError::Retired),
            Lifecycle::RecoveryRequired => Err(RuntimeError::RecoveryRequired),
        }
    }

    /// Terminal on disable, disconnect, or slot loss. The controller must
    /// stop the owned preview if stock restoration cannot be verified.
    pub fn revoke(&mut self, port: &mut impl TabGroupPort) -> Result<(), RuntimeError> {
        self.retire()?;
        if !port.restore_stock(self.scope) {
            self.lifecycle = Lifecycle::RecoveryRequired;
            return Err(RuntimeError::RecoveryRequired);
        }
        Ok(())
    }
}
