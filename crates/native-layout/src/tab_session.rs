//! Runtime-selected declarative tab policies for a trusted adapter. The
//! controller supplies verified bytes, consent, and an exclusive native scope;
//! no package is compiled into this session or selected by mod identifier.

use crate::{
    row_policy::{plan_policy_rows, PolicyObservation},
    v2::{plan_policy_rows_v2, PolicyObservationV2, ResponseV2},
    Response,
};
use bms_broker::{
    native_command_runtime::{RuntimeError, Scope},
    native_tab_group_runtime::TabGroupRuntime,
    tab_group_values::{Decision, Frame, FrameV2, DISABLE, READY, RESTORE},
};

/// A first-party adapter planning session for one regular tab strip. Native
/// observations, user gestures, slot ownership, image attestation, UI-thread
/// application and verified restoration remain the trusted controller's duty.
pub struct TabSession {
    scope: Scope,
    groups: TabGroupRuntime,
}

impl TabSession {
    pub fn admit(
        bytes: &[u8],
        approved_digest: Option<[u8; 32]>,
        scope: Scope,
        exclusive_slot: bool,
    ) -> Result<Self, RuntimeError> {
        Self::admit_with_max_stack_members(bytes, approved_digest, scope, exclusive_slot, 0)
    }

    pub fn admit_with_max_stack_members(
        bytes: &[u8],
        approved_digest: Option<[u8; 32]>,
        scope: Scope,
        exclusive_slot: bool,
        max_stack_members: u16,
    ) -> Result<Self, RuntimeError> {
        let groups = TabGroupRuntime::from_approved_bytes_with_limit(
            bytes,
            approved_digest,
            scope,
            exclusive_slot,
            max_stack_members,
        )?;
        Ok(Self { scope, groups })
    }

    pub fn drag_presentation_flags(&self) -> u32 {
        self.groups.drag_presentation_flags()
    }

    /// Pure geometry; the adapter must revalidate the captured native model
    /// and ownership immediately before applying the complete plan.
    pub fn plan_rows(&self, scope: Scope, observation: &PolicyObservation) -> Response {
        self.groups
            .layout_package(scope)
            .map_or_else(Response::default, |package| {
                plan_policy_rows(package, observation)
            })
    }

    pub fn plan_rows_v2(&self, scope: Scope, observation: &PolicyObservationV2) -> ResponseV2 {
        self.groups
            .layout_package(scope)
            .map_or_else(ResponseV2::default, |package| {
                plan_policy_rows_v2(package, observation)
            })
    }

    /// The transport assigns a monotonically increasing callback sequence
    /// independently of the captured model revision. `None` is refusal, not
    /// permission to apply a stale decision. RESTORE is terminal.
    pub fn plan_groups(&mut self, frame: &Frame, sequence: u64) -> Option<Decision> {
        if !frame.valid_header(self.scope.target_generation) || frame.event == READY {
            return None;
        }
        if frame.event == DISABLE {
            return self.retire().ok();
        }
        frame.plan(&mut self.groups, self.scope, sequence)
    }

    pub fn plan_groups_v2(&mut self, frame: &FrameV2, sequence: u64) -> Option<Decision> {
        if !frame.valid_header(self.scope.target_generation) || frame.event == READY {
            return None;
        }
        if frame.event == DISABLE {
            return self.retire().ok();
        }
        frame.plan(&mut self.groups, self.scope, sequence)
    }

    /// Revoke all layout/group planning before restoring native stock views.
    /// The controller must stop its owned preview if restoration is uncertain.
    pub fn retire(&mut self) -> Result<Decision, RuntimeError> {
        self.groups.retire()?;
        Ok(Decision::effect(RESTORE, 0, 0, 0))
    }
}
