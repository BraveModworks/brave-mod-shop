use crate::registry::{Checkpoint, PreviewPlan, RegistryError, VerifiedRegistry};
use bms_compatibility::ImageIdentity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    Stock,
    IsolatedPreview,
    DailyProfile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fallback {
    StockRequested,
    DailyProfileUnsupported,
    SafeMode,
    MissingRegistry,
    RegistryRejected(RegistryError),
    RegistryChanged,
    MissingPreviewInput,
    UserStop,
    RuntimeFault,
    HostStateRejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    StockOnly(Fallback),
    Prepared,
    Starting,
    Running,
    StopRequired(Fallback),
    RecoveryRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransitionError;

/// Only the trusted host may supply fresh measurements and adapter bytes.
/// A value is not proof of a real process or mapped-image attestation.
pub struct PreviewInput<'a> {
    pub image: &'a ImageIdentity,
    pub adapter_bytes: &'a [u8],
}

/// In-memory control-plane model. No OS process, IPC or native loader exists here.
/// All lifecycle notifications are simulated until a trusted controller is integrated.
pub struct Supervisor {
    trusted_key: [u8; 32],
    checkpoint: Option<Checkpoint>,
    registry: Option<VerifiedRegistry>,
    plan: Option<PreviewPlan>,
    phase: Phase,
    safe_mode: bool,
}

impl Supervisor {
    /// The trusted host must persist checkpoint and recovery latch atomically
    /// before allowing any future real activation. This prototype has no storage.
    pub fn new(
        trusted_key: [u8; 32],
        checkpoint: Option<Checkpoint>,
        recovery_latched: bool,
    ) -> Self {
        Self {
            trusted_key,
            checkpoint,
            registry: None,
            plan: None,
            phase: if recovery_latched {
                Phase::RecoveryRequired
            } else {
                Phase::Idle
            },
            safe_mode: recovery_latched,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn checkpoint(&self) -> Option<Checkpoint> {
        self.checkpoint
    }

    pub fn safe_mode(&self) -> bool {
        self.safe_mode
    }

    pub fn planned_adapter(&self) -> Option<&str> {
        self.plan.as_ref().map(|plan| plan.adapter_id.as_str())
    }

    /// Replace only with metadata authenticated by the pinned host key.
    /// Invalid replacements clear the usable registry but never its rollback floor.
    pub fn accept_registry(
        &mut self,
        payload: &[u8],
        signature: &[u8],
        now: u64,
    ) -> Result<Checkpoint, RegistryError> {
        match VerifiedRegistry::verify(payload, signature, &self.trusted_key, now, self.checkpoint)
        {
            Ok(registry) => Ok(self.install_registry(registry)),
            Err(error) => {
                self.reject_registry(Fallback::RegistryRejected(error));
                Err(error)
            }
        }
    }

    pub(crate) fn install_registry(&mut self, registry: VerifiedRegistry) -> Checkpoint {
        let checkpoint = registry.checkpoint();
        let changed = self.checkpoint.is_some_and(|old| old != checkpoint);
        self.checkpoint = Some(checkpoint);
        self.registry = Some(registry);
        if changed {
            self.invalidate(Fallback::RegistryChanged);
        }
        checkpoint
    }

    pub(crate) fn reject_registry(&mut self, reason: Fallback) {
        self.registry = None;
        self.invalidate(reason);
    }

    /// Used only after stop confirmation when durable recovery cannot clear.
    pub(crate) fn force_recovery(&mut self) {
        self.plan = None;
        self.safe_mode = true;
        self.phase = Phase::RecoveryRequired;
    }

    fn invalidate(&mut self, reason: Fallback) {
        match self.phase {
            Phase::Prepared => {
                self.plan = None;
                self.phase = Phase::StockOnly(reason);
            }
            Phase::Starting | Phase::Running | Phase::StopRequired(_) => {
                self.plan = None;
                self.safe_mode = true;
                self.phase = Phase::StopRequired(reason);
            }
            _ => {}
        }
    }

    fn checked_plan(
        &self,
        input: Option<PreviewInput<'_>>,
        now: u64,
    ) -> Result<PreviewPlan, Fallback> {
        let registry = self.registry.as_ref().ok_or(Fallback::MissingRegistry)?;
        let input = input.ok_or(Fallback::MissingPreviewInput)?;
        registry
            .plan(input.image, input.adapter_bytes, now)
            .map_err(Fallback::RegistryRejected)
    }

    /// Plan only. Stock fallback is an instruction to a future controller,
    /// not a claim that an unmodified browser has been started.
    pub fn prepare(
        &mut self,
        mode: LaunchMode,
        input: Option<PreviewInput<'_>>,
        now: u64,
    ) -> Result<Phase, TransitionError> {
        if !matches!(
            self.phase,
            Phase::Idle | Phase::StockOnly(_) | Phase::RecoveryRequired
        ) {
            return Err(TransitionError);
        }
        self.plan = None;
        let outcome = match mode {
            LaunchMode::Stock => Err(Fallback::StockRequested),
            LaunchMode::DailyProfile
                if !cfg!(all(windows, feature = "regular-profile-preview")) || input.is_none() =>
            {
                Err(Fallback::DailyProfileUnsupported)
            }
            LaunchMode::DailyProfile if self.safe_mode => Err(Fallback::SafeMode),
            LaunchMode::DailyProfile => self.checked_plan(input, now).and_then(|plan| {
                if plan.regular_profile() {
                    Ok(plan)
                } else {
                    Err(Fallback::DailyProfileUnsupported)
                }
            }),
            LaunchMode::IsolatedPreview if self.safe_mode => Err(Fallback::SafeMode),
            LaunchMode::IsolatedPreview => self.checked_plan(input, now).and_then(|plan| {
                if plan.regular_profile() {
                    Err(Fallback::RegistryRejected(
                        RegistryError::PreviewBindingMismatch,
                    ))
                } else {
                    Ok(plan)
                }
            }),
        };
        self.phase = match outcome {
            Ok(plan) => {
                self.plan = Some(plan);
                Phase::Prepared
            }
            Err(reason) => Phase::StockOnly(reason),
        };
        Ok(self.phase)
    }

    /// Recheck fresh host measurements immediately before the modeled start.
    /// A future loader must independently verify actual mapped image identity.
    pub fn begin_simulated_start(
        &mut self,
        input: PreviewInput<'_>,
        now: u64,
    ) -> Result<Phase, TransitionError> {
        if self.phase != Phase::Prepared {
            return Err(TransitionError);
        }
        match self.checked_plan(Some(input), now) {
            Ok(plan) if self.plan.as_ref() == Some(&plan) => {
                self.phase = Phase::Starting;
            }
            Ok(_) => self.invalidate(Fallback::RegistryChanged),
            Err(reason) => self.invalidate(reason),
        }
        Ok(self.phase)
    }

    /// Simulation acknowledgment; never accepts a community mod as a peer.
    pub fn confirm_simulated_start(&mut self, now: u64) -> Result<Phase, TransitionError> {
        if self.phase != Phase::Starting {
            return Err(TransitionError);
        }
        self.check_deadline(now);
        if self.phase == Phase::Starting {
            self.phase = Phase::Running;
        }
        Ok(self.phase)
    }

    /// Call from the future controller when checking metadata deadlines.
    /// No background timer or process is created by this library.
    pub fn check_deadline(&mut self, now: u64) -> Phase {
        let reason = match self.registry.as_ref() {
            Some(registry) => registry
                .check_time(now)
                .err()
                .map(Fallback::RegistryRejected),
            None => Some(Fallback::MissingRegistry),
        };
        if let Some(reason) = reason {
            self.invalidate(reason);
        }
        self.phase
    }

    pub fn request_stop(&mut self) -> Result<Phase, TransitionError> {
        match self.phase {
            Phase::Prepared | Phase::StockOnly(_) => {
                self.plan = None;
                self.phase = if self.safe_mode {
                    Phase::RecoveryRequired
                } else {
                    Phase::Idle
                };
            }
            Phase::Starting | Phase::Running => {
                self.plan = None;
                self.phase = Phase::StopRequired(Fallback::UserStop);
            }
            Phase::StopRequired(_) => {}
            _ => return Err(TransitionError),
        }
        Ok(self.phase)
    }

    pub fn runtime_fault(&mut self) -> Result<Phase, TransitionError> {
        if !matches!(
            self.phase,
            Phase::Starting | Phase::Running | Phase::StopRequired(_)
        ) {
            return Err(TransitionError);
        }
        self.invalidate(Fallback::RuntimeFault);
        Ok(self.phase)
    }

    /// Trusted simulated acknowledgment that all owned processes have stopped.
    pub fn confirm_simulated_stop(&mut self) -> Result<Phase, TransitionError> {
        if !matches!(self.phase, Phase::StopRequired(_)) {
            return Err(TransitionError);
        }
        self.plan = None;
        self.phase = if self.safe_mode {
            Phase::RecoveryRequired
        } else {
            Phase::Idle
        };
        Ok(self.phase)
    }

    /// Explicit recovery after stop confirmation; never automatically restarts.
    pub fn acknowledge_recovery(&mut self) -> Result<(), TransitionError> {
        if !self.safe_mode || !matches!(self.phase, Phase::RecoveryRequired | Phase::StockOnly(_)) {
            return Err(TransitionError);
        }
        self.safe_mode = false;
        self.phase = Phase::Idle;
        Ok(())
    }
}
