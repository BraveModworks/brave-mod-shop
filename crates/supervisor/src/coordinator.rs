//! The durable control-plane coordinator. The isolated Windows controller
//! supplies real acknowledgments only after peer attestation and job drain.
use crate::{
    Checkpoint, Fallback, HostStore, LaunchMode, Phase, PreviewInput, StateError, Supervisor,
    TransitionError,
};
use bms_broker::{Broker, ErrorCode, NativeReconcileOutcome, NativeRowTarget, WindowKey};

#[derive(Debug)]
pub enum CoordinatorError {
    State(StateError),
    Transition(TransitionError),
    NativeRows(ErrorCode),
}
impl From<StateError> for CoordinatorError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}
impl From<TransitionError> for CoordinatorError {
    fn from(error: TransitionError) -> Self {
        Self::Transition(error)
    }
}

/// Owns the store and model together. Do not independently mutate their state
/// during a session. Only a trusted host may call this API.
pub struct Coordinator {
    store: HostStore,
    model: Supervisor,
}

impl Coordinator {
    pub fn restore(store: HostStore) -> Result<Self, StateError> {
        let model = store.restore_supervisor()?;
        Ok(Self { store, model })
    }

    pub fn phase(&self) -> Phase {
        self.model.phase()
    }
    pub fn recovery_latched(&self) -> bool {
        self.store.recovery_latched()
    }
    pub fn planned_adapter(&self) -> Option<&str> {
        self.model.planned_adapter()
    }

    /// Explicit stock-only launch. The borrowed session prevents concurrent
    /// coordinator transitions; it never clears a native recovery latch.
    #[cfg(windows)]
    pub fn launch_checked_stock(
        &mut self,
        exe: &std::path::Path,
        images: crate::StockImages,
        profile_root: &std::path::Path,
        mode: crate::StockRunMode,
    ) -> std::io::Result<crate::CheckedStockSession<'_>> {
        self.prepare(LaunchMode::Stock, None, 0)
            .map_err(|_| std::io::Error::other("stock launch not allowed in current phase"))?;
        crate::CheckedStockSession::launch(self, exe, images, profile_root, mode)
    }

    /// Explicit stock fallback for an independently pinned installed Brave.
    /// Unlike the disposable controller, this never owns a terminating job.
    /// A native recovery latch stays armed; ordinary launch cannot clear it.
    #[cfg(windows)]
    pub fn launch_regular_stock(
        &mut self,
        exe: &std::path::Path,
        images: crate::StockImages,
    ) -> std::io::Result<crate::RegularStockSession<'_>> {
        self.prepare(LaunchMode::Stock, None, 0)
            .map_err(|_| std::io::Error::other("stock launch not allowed in current phase"))?;
        crate::RegularStockSession::launch(self, exe, images)
    }

    fn observe(&mut self, now: u64) -> Result<(), CoordinatorError> {
        if let Err(error) = self.store.observe_time(now) {
            self.model.reject_registry(Fallback::HostStateRejected);
            return Err(error.into());
        }
        Ok(())
    }

    /// A signed registry becomes usable only after the checkpoint is durable.
    /// Any rejected replacement invalidates the usable in-memory registry.
    pub fn accept_registry(
        &mut self,
        payload: &[u8],
        signature: &[u8],
        now: u64,
    ) -> Result<Checkpoint, CoordinatorError> {
        match self.store.accept_registry(payload, signature, now) {
            Ok(registry) => Ok(self.model.install_registry(registry)),
            Err(error) => {
                let reason = match &error {
                    StateError::Registry(reason) => Fallback::RegistryRejected(*reason),
                    _ => Fallback::HostStateRejected,
                };
                self.model.reject_registry(reason);
                Err(error.into())
            }
        }
    }

    pub fn prepare(
        &mut self,
        mode: LaunchMode,
        input: Option<PreviewInput<'_>>,
        now: u64,
    ) -> Result<Phase, CoordinatorError> {
        // Stock is always selectable when there is no active modified session.
        // It does not depend on usable registry metadata or clock state.
        if mode == LaunchMode::IsolatedPreview
            || (mode == LaunchMode::DailyProfile
                && cfg!(all(windows, feature = "regular-profile-preview"))
                && input.is_some())
        {
            self.observe(now)?;
        }
        Ok(self.model.prepare(mode, input, now)?)
    }

    /// Before returning a successful start decision, persist the recovery latch.
    /// This is deliberately a simulation; no actual process has been created.
    pub fn begin_simulated_start(
        &mut self,
        input: PreviewInput<'_>,
        now: u64,
    ) -> Result<Phase, CoordinatorError> {
        self.arm_start(input, now)
    }

    pub(crate) fn arm_start(
        &mut self,
        input: PreviewInput<'_>,
        now: u64,
    ) -> Result<Phase, CoordinatorError> {
        if self.model.phase() != Phase::Prepared {
            return Err(TransitionError.into());
        }
        self.observe(now)?;
        let phase = self.model.begin_simulated_start(input, now)?;
        if phase == Phase::Starting {
            if let Err(error) = self.store.arm_recovery() {
                self.model.reject_registry(Fallback::HostStateRejected);
                return Err(error.into());
            }
        }
        Ok(phase)
    }

    pub fn confirm_simulated_start(&mut self, now: u64) -> Result<Phase, CoordinatorError> {
        self.confirm_start(now)
    }

    pub(crate) fn confirm_start(&mut self, now: u64) -> Result<Phase, CoordinatorError> {
        if self.model.phase() != Phase::Starting {
            return Err(TransitionError.into());
        }
        self.observe(now)?;
        Ok(self.model.confirm_simulated_start(now)?)
    }

    /// Explicit trusted host clock observation; not a background task.
    pub fn check_deadline(&mut self, now: u64) -> Result<Phase, CoordinatorError> {
        self.observe(now)?;
        Ok(self.model.check_deadline(now))
    }

    pub fn request_stop(&mut self) -> Result<Phase, CoordinatorError> {
        Ok(self.model.request_stop()?)
    }

    pub fn runtime_fault(&mut self) -> Result<Phase, CoordinatorError> {
        Ok(self.model.runtime_fault()?)
    }

    /// Reconcile a fixture window only during a started isolated simulation.
    /// The broker must be dedicated to that preview. If stock cannot be
    /// verified, revoke all of its grants and require the controller to stop
    /// the entire preview before acknowledging recovery. The latch was
    /// persisted before simulated start and stays armed throughout.
    pub fn reconcile_simulated_native_rows(
        &mut self,
        broker: &mut Broker,
        window: WindowKey,
        target: &mut impl NativeRowTarget,
    ) -> Result<NativeReconcileOutcome, CoordinatorError> {
        if self.model.phase() != Phase::Running || !self.store.recovery_latched() {
            return Err(TransitionError.into());
        }
        let outcome = broker
            .reconcile_native_target(window, target)
            .map_err(CoordinatorError::NativeRows)?;
        if outcome == NativeReconcileOutcome::RecoveryRequired {
            broker.close_native_preview();
            self.runtime_fault()?;
        }
        Ok(outcome)
    }

    /// Only after a trusted simulated stop acknowledgment may a normal
    /// shutdown clear the pre-start latch. Faults keep the latch armed.
    pub fn confirm_simulated_stop(&mut self) -> Result<Phase, CoordinatorError> {
        self.confirm_stopped()
    }

    pub(crate) fn confirm_stopped(&mut self) -> Result<Phase, CoordinatorError> {
        let phase = self.model.confirm_simulated_stop()?;
        if phase == Phase::Idle {
            if let Err(error) = self.store.acknowledge_stopped_recovery() {
                self.model.force_recovery();
                return Err(error.into());
            }
        }
        Ok(phase)
    }

    /// Explicit recovery acknowledgment after stop confirmation or restart.
    /// For a future real host, independently prove all owned modified
    /// processes have stopped; this method does not perform that proof.
    pub fn acknowledge_simulated_recovery(&mut self) -> Result<(), CoordinatorError> {
        if !self.model.safe_mode()
            || !matches!(
                self.model.phase(),
                Phase::RecoveryRequired | Phase::StockOnly(_)
            )
        {
            return Err(TransitionError.into());
        }
        self.store.acknowledge_stopped_recovery()?;
        Ok(self.model.acknowledge_recovery()?)
    }
}
