//! Synchronous trusted-host reconciliation for row layouts. The target
//! implementation is a development contract, not an authenticated native
//! adapter or browser loader. No guest can implement or invoke this API.
use super::{
    Broker, BrokerResult, ErrorCode, NativeRowModel, NativeRowPlan, SessionKey, WindowKey,
};

/// Complete observation on the target's owning UI thread. Geometry inputs
/// describe the native model, not the previously applied mod rectangles.
#[derive(Clone, PartialEq, Eq)]
pub struct NativeObservation {
    pub generation: u64,
    pub model: NativeRowModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeTargetError {
    Unavailable,
    Stale,
    Fault,
}

/// Trusted target for one broker-owned window. Implementations must refuse
/// ineligible/private windows and must never accept guest-provided tokens.
/// These methods must be synchronous, non-reentrant, and scoped to the
/// supplied window. Return success only after verifying the whole result.
pub trait NativeRowTarget {
    fn observe(&mut self, window: WindowKey) -> Result<NativeObservation, NativeTargetError>;

    /// Revalidate generation, ordered lifetime tokens and model immediately
    /// before committing the complete plan on the owning thread. No cached
    /// plans, deferred mutations, or partial success acknowledgments.
    fn commit_rows(
        &mut self,
        expected: &NativeObservation,
        plan: &NativeRowPlan,
    ) -> Result<(), NativeTargetError>;

    /// Restore and verify stock layout; idempotent if already stock.
    /// If a failed commit left partial geometry, restore must repair it too.
    fn restore_stock(&mut self, window: WindowKey) -> Result<(), NativeTargetError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeReconcileOutcome {
    /// A fresh generation was published; stock is verified. A guest must
    /// claim again using the new revision before rows may be applied.
    ModelRefreshed,
    /// No authorized row plan; stock is verified.
    Stock,
    /// The current complete plan was committed and verified by the target.
    Applied { revision: u64 },
    /// Window and all grants removed; stock is verified.
    Revoked,
    /// Window and all grants removed, but stock could not be verified.
    /// The trusted controller must stop the owned preview and latch recovery;
    /// do not retry or reopen this target automatically.
    RecoveryRequired,
}

impl Broker {
    /// Retire all windows and grants scoped to this owned preview. The
    /// controller must stop the preview when native restoration is uncertain.
    pub fn close_native_preview(&mut self) {
        self.sessions.clear();
        self.windows.clear();
    }

    fn retire_native_target(
        &mut self,
        window: WindowKey,
        target: &mut impl NativeRowTarget,
    ) -> BrokerResult<NativeReconcileOutcome> {
        // Revoke first, even if restoration itself fails.
        self.close_window(window)?;
        Ok(if target.restore_stock(window).is_ok() {
            NativeReconcileOutcome::Revoked
        } else {
            NativeReconcileOutcome::RecoveryRequired
        })
    }

    /// Trusted host selects the granted, package-defined policy for this
    /// window. The ordinary reconciliation path remains authoritative.
    /// A second observation is required before committing a new policy claim;
    /// if the model advances again, leave stock until the next native callback.
    pub fn reconcile_declared_row_target(
        &mut self,
        key: SessionKey,
        target: &mut impl NativeRowTarget,
    ) -> BrokerResult<NativeReconcileOutcome> {
        let window = self.declared_row_window(key)?;
        let outcome = self.reconcile_native_target(window, target)?;
        if matches!(
            outcome,
            NativeReconcileOutcome::Revoked | NativeReconcileOutcome::RecoveryRequired
        ) {
            return Ok(outcome);
        }
        match self.apply_declared_row_policy(key) {
            Ok(true) => self.reconcile_native_target(window, target),
            Ok(false) => Ok(outcome),
            Err(_) => self.retire_native_target(window, target),
        }
    }

    /// A single synchronous observation/authorization/commit-or-restore
    /// transition. Holding &mut Broker prevents guest dispatch interleaving
    /// with this transition. The target must independently check UI lifetime
    /// at commit, since browser state can still change outside the broker.
    ///
    /// Faults, invalid observations and same-generation drift revoke the
    /// entire window rather than leaving stale permissions behind. An unknown
    /// window never calls target methods. No native activation is enabled.
    pub fn reconcile_native_target(
        &mut self,
        window: WindowKey,
        target: &mut impl NativeRowTarget,
    ) -> BrokerResult<NativeReconcileOutcome> {
        let w = self.windows.get(&window).ok_or(ErrorCode::InvalidHandle)?;
        let generation = w.native_generation;
        let revision = w.revision;
        let Ok(observation) = target.observe(window) else {
            return self.retire_native_target(window, target);
        };
        if observation.generation == 0
            || observation.model.window != window
            || observation.generation < generation
        {
            return self.retire_native_target(window, target);
        }
        if observation.generation > generation {
            // No old claim survives a new generation. Guest dispatch cannot
            // interleave while we verify restoration.
            if self
                .publish_native_rows(window, observation.generation, Some(observation.model))
                .is_err()
            {
                return self.retire_native_target(window, target);
            }
            if target.restore_stock(window).is_err() {
                // Restoration was attempted already. Do not repeatedly call a
                // failed target; the owner must stop it and latch recovery.
                self.close_window(window)?;
                return Ok(NativeReconcileOutcome::RecoveryRequired);
            }
            return Ok(NativeReconcileOutcome::ModelRefreshed);
        }
        match self.resolve_native_rows(window, generation, revision, &observation.model) {
            Ok(Some(plan)) => {
                if target.commit_rows(&observation, &plan).is_ok() {
                    Ok(NativeReconcileOutcome::Applied { revision })
                } else {
                    self.retire_native_target(window, target)
                }
            }
            Ok(None) => {
                if target.restore_stock(window).is_ok() {
                    Ok(NativeReconcileOutcome::Stock)
                } else {
                    self.close_window(window)?;
                    Ok(NativeReconcileOutcome::RecoveryRequired)
                }
            }
            Err(_) => self.retire_native_target(window, target),
        }
    }
}
