//! Host-side value dispatch for an independently admitted tab-group package.
//! The trusted controller owns peer attestation, key provisioning and
//! native restoration; a valid packet alone never authorizes activation.
use crate::{BridgeEndpoint, BridgeMessage, ProtocolError, Role};
use bms_broker::{
    native_command_runtime::{RuntimeError, Scope},
    native_tab_group_runtime::TabGroupRuntime,
    tab_group_values::{Decision, AVAILABLE, DISABLE, READY, RESTORE},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabGroupBridgeError {
    Protocol(ProtocolError),
    Admission(RuntimeError),
    CaptureRefused,
    Retired,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    AwaitingReady,
    Active,
    Retired,
}

/// One host-side policy session over a freshly keyed private connection.
/// Package selection is independent of the adapter artifact and browser build.
pub struct TabGroupBridge {
    endpoint: BridgeEndpoint,
    runtime: TabGroupRuntime,
    scope: Scope,
    phase: Phase,
}

impl TabGroupBridge {
    pub fn admit(
        bytes: &[u8],
        approved_digest: Option<[u8; 32]>,
        scope: Scope,
        exclusive_slot: bool,
        session: [u8; 16],
        key: &[u8; 32],
    ) -> Result<Self, TabGroupBridgeError> {
        let runtime =
            TabGroupRuntime::from_approved_bytes(bytes, approved_digest, scope, exclusive_slot)
                .map_err(TabGroupBridgeError::Admission)?;
        Ok(Self {
            endpoint: BridgeEndpoint::new(Role::Host, session, key),
            runtime,
            scope,
            phase: Phase::AwaitingReady,
        })
    }

    pub fn is_retired(&self) -> bool {
        self.phase == Phase::Retired
    }

    /// Process one authenticated capture and return one authenticated reply.
    /// Any refusal retires the bridge; the controller must restore stock or
    /// stop the owned preview. A RESTORE reply also retires it, but is not
    /// proof that restoration actually occurred.
    pub fn receive(&mut self, packet: &[u8]) -> Result<Vec<u8>, TabGroupBridgeError> {
        if self.is_retired() {
            return Err(TabGroupBridgeError::Retired);
        }
        let result = self.evaluate(packet);
        if result.is_err() {
            self.retire();
        }
        result
    }

    fn evaluate(&mut self, packet: &[u8]) -> Result<Vec<u8>, TabGroupBridgeError> {
        let BridgeMessage::Capture(frame) = self
            .endpoint
            .decode_message(packet)
            .map_err(TabGroupBridgeError::Protocol)?
        else {
            return Err(TabGroupBridgeError::CaptureRefused);
        };
        if !frame.valid_header(self.scope.target_generation) {
            return Err(TabGroupBridgeError::CaptureRefused);
        }
        let decision = match (self.phase, frame.event) {
            (Phase::AwaitingReady, READY) if frame.valid_ready() => {
                self.phase = Phase::Active;
                Decision::effect(AVAILABLE, 0, 0, self.runtime.drag_presentation_flags())
            }
            (Phase::Active, DISABLE) => Decision::effect(RESTORE, 0, 0, 0),
            (Phase::Active, event) if event != READY => frame
                .plan(
                    &mut self.runtime,
                    self.scope,
                    self.endpoint.received_sequence(),
                )
                .ok_or(TabGroupBridgeError::CaptureRefused)?,
            _ => return Err(TabGroupBridgeError::CaptureRefused),
        };
        let output = self
            .endpoint
            .encode_message(BridgeMessage::Decision(decision))
            .map_err(TabGroupBridgeError::Protocol)?;
        if decision.kind == RESTORE {
            self.retire();
        }
        Ok(output)
    }

    /// Terminal on disconnect, revocation, expired admission or slot loss.
    /// The caller must independently verify stock restoration.
    pub fn retire(&mut self) {
        let _ = self.runtime.retire();
        self.endpoint.close();
        self.phase = Phase::Retired;
    }
}
