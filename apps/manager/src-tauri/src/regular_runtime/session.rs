//! Owns the manager's private control pipe and durable recovery marker.
//! Never terminates a browser or its process job.
use super::{
    assets,
    diagnostic::{self, Event, Operation},
    restart, ActivationStep, Package, RegularStatus,
};
mod launch;
pub(super) mod recovery;
use recovery::{check_ancestors, completed_previous, remove_acknowledged_pending};
use std::{
    fs, io,
    path::PathBuf,
    process::{Child, ChildStdin},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

struct Session {
    package: Package,
    child: Child,
    control: Option<ChildStdin>,
    running: Arc<AtomicBool>,
    scope_reported: bool,
    pins: assets::Pins,
    revision: u32,
}

pub(crate) struct RegularRuntime {
    root: PathBuf,
    session: Option<Session>,
    fault: bool,
    failure: Option<&'static str>,
    generation: u64,
    next_runtime: Option<Arc<assets::Runtime>>,
    rejected_update: Option<(String, u32)>,
    recovery_pins: Option<assets::Pins>,
}

impl RegularRuntime {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            session: None,
            fault: false,
            failure: None,
            generation: 0,
            next_runtime: None,
            rejected_update: None,
            recovery_pins: None,
        }
    }

    fn pending(&self) -> PathBuf {
        self.root.join("pending")
    }

    fn recovery_required(&self) -> bool {
        self.fault
            || !matches!(self.pending().symlink_metadata(),
            Err(error) if error.kind() == io::ErrorKind::NotFound)
    }

    fn clear_completed(&mut self) {
        if !self.fault
            && self.session.is_none()
            && completed_previous(&self.root)
            && fs::remove_file(self.pending()).is_ok()
        {
            self.fault = false;
        }
    }

    fn poll(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let had_scope = session.running.load(Ordering::Acquire);
        if had_scope && !session.scope_reported {
            session.scope_reported = true;
            let _ = diagnostic::record(&self.root, Some(&session.package), Event::ScopeReady);
        }
        match session.child.try_wait() {
            Ok(None) => {}
            Ok(Some(exit)) => {
                let attempted = (session.pins.version.clone(), session.revision);
                let pins = session.pins.clone();
                let stop_requested = session.control.is_none();
                let package = session.package.clone();
                self.session = None;
                let restoration_confirmed = completed_previous(&self.root);
                // Do not discard a previously observed fault even if a
                // subsequent process observation succeeds.
                self.fault = self.fault
                    || !exit.success()
                    || !restoration_confirmed
                    || fs::remove_file(self.pending()).is_err();
                self.record(
                    Some(&package),
                    Event::ControllerExited {
                        exit_code: exit.code().map(|code| code as u32),
                        scope_observed: had_scope,
                        stop_requested,
                        restoration_confirmed,
                        recovery_required: self.fault,
                    },
                );
                if self.fault {
                    self.recovery_pins = Some(pins);
                }
                if self.fault && !had_scope {
                    self.failure = Some("native.activationRecovery");
                    self.reject_update(attempted);
                }
            }
            Err(error) => {
                session.control.take();
                self.recovery_pins = Some(session.pins.clone());
                if !self.fault {
                    let _ = diagnostic::record(
                        &self.root,
                        Some(&session.package),
                        Event::ControllerWaitFailed {
                            os_error: error.raw_os_error(),
                        },
                    );
                }
                self.fault = true;
            }
        }
    }

    pub fn status(&mut self) -> RegularStatus {
        self.poll();
        self.clear_completed();
        let (phase, id) = match &self.session {
            Some(session) if session.control.is_none() => {
                ("stopping", Some(session.package.id.clone()))
            }
            Some(session) if session.running.load(Ordering::Acquire) => {
                ("running", Some(session.package.id.clone()))
            }
            Some(session) => ("starting", Some(session.package.id.clone())),
            None if self.recovery_required() => ("recovery", None),
            None => ("off", None),
        };
        RegularStatus {
            available: assets::available(),
            phase,
            id,
            runtime_revision: self
                .session
                .as_ref()
                .map(|session| session.revision)
                .filter(|revision| *revision > 0),
            runtime_update_ready: self.next_runtime.as_ref().is_some_and(|next| {
                self.session.as_ref().is_none_or(|active| {
                    next.pins.version != active.pins.version || next.revision > active.revision
                })
            }),
            crash_logging: diagnostic::enabled(&self.root),
            failure: self.failure,
        }
    }

    pub(super) fn set_crash_logging(&self, enabled: bool) -> Result<(), String> {
        let was_enabled = diagnostic::enabled(&self.root);
        diagnostic::set_enabled(&self.root, enabled).map_err(|_| "native.crashLoggingFailed")?;
        if enabled && !was_enabled {
            self.record(None, Event::LoggingEnabled);
            if let Some(session) = &self.session {
                self.record_runtime(Some(&session.package), &session.pins, session.revision);
            }
        }
        Ok(())
    }

    pub(crate) fn log_manager_start(&self) {
        self.record(
            None,
            Event::ManagerStarted {
                recovery_pending: self.recovery_required(),
            },
        );
    }

    pub(crate) fn crash_diagnostics(&self) -> Option<(Vec<diagnostic::Entry>, bool, bool)> {
        if !diagnostic::enabled(&self.root) {
            return None;
        }
        let history = diagnostic::entries(&self.root);
        let log_readable = history.is_ok();
        Some((
            history.unwrap_or_default(),
            self.recovery_required(),
            log_readable,
        ))
    }

    fn record(&self, package: Option<&Package>, event: Event) {
        let _ = diagnostic::record(&self.root, package, event);
    }

    fn record_runtime(&self, package: Option<&Package>, pins: &assets::Pins, revision: u32) {
        self.record(
            package,
            Event::RuntimeSelected {
                brave_build: diagnostic::build_number(&pins.version),
                runtime_revision: revision,
            },
        );
    }

    pub(super) fn log_operation<T>(
        &mut self,
        operation: Operation,
        package: Option<&Package>,
        run: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        self.record(package, Event::OperationRequested { operation });
        let result = run(self);
        self.record(
            package,
            match &result {
                Ok(_) => Event::OperationCompleted { operation },
                Err(reason) => Event::failed(operation, reason),
            },
        );
        result
    }

    fn busy(&mut self) -> bool {
        self.poll();
        self.session.is_some()
    }

    pub fn allow_mutation(&mut self) -> Result<(), String> {
        if self.busy() {
            return Err("native.busy".into());
        }
        self.clear_completed();
        if self.recovery_required() {
            return Err("native.recovery".into());
        }
        Ok(())
    }

    pub fn preflight(&mut self) -> Result<(), String> {
        if !assets::available() {
            return Err("native.runtimeUnavailable".into());
        }
        match self.status().phase {
            "off" | "running" => Ok(()),
            "recovery" => Err("native.recovery".into()),
            _ => Err("native.busy".into()),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn has_seen_update(&self, build: &str, revision: u32) -> bool {
        self.next_runtime
            .as_ref()
            .is_some_and(|runtime| runtime.pins.version == build && runtime.revision >= revision)
            || self
                .rejected_update
                .as_ref()
                .is_some_and(|(version, rejected)| version == build && *rejected >= revision)
    }

    pub(super) fn offer_update(&mut self, runtime: assets::Runtime) -> Result<(), String> {
        if !self.has_seen_update(&runtime.pins.version, runtime.revision) {
            self.advance_generation()?;
            self.record(
                None,
                Event::UpdateStaged {
                    brave_build: diagnostic::build_number(&runtime.pins.version),
                    runtime_revision: runtime.revision,
                },
            );
            self.next_runtime = Some(Arc::new(runtime));
        }
        Ok(())
    }

    fn reject_update(&mut self, attempted: (String, u32)) {
        if attempted.1 == 0 {
            return;
        }
        if self
            .next_runtime
            .as_ref()
            .is_some_and(|next| next.pins.version == attempted.0 && next.revision == attempted.1)
        {
            self.next_runtime = None;
        }
        self.rejected_update = Some(attempted);
    }

    fn compatible_runtime(&self) -> Result<Arc<assets::Runtime>, String> {
        if let Some(next) = &self.next_runtime {
            if restart::validate_build(&next.pins).is_ok() {
                return Ok(Arc::clone(next));
            }
        }
        let bundled = assets::embedded().map_err(|_| "native.runtimeUnavailable")?;
        restart::validate_build(&bundled.pins)?;
        Ok(Arc::new(bundled))
    }

    fn advance_generation(&mut self) -> Result<(), String> {
        self.generation = self.generation.checked_add(1).ok_or("native.recovery")?;
        Ok(())
    }

    /// The exact package has been approved. Verify the supported browser
    /// before stopping an existing session or requesting normal closure.
    pub fn start(
        &mut self,
        package: Package,
        digest: &str,
        bytes: &[u8],
        progress: impl Fn(ActivationStep),
    ) -> Result<(), String> {
        self.preflight()?;
        if !assets::sha256(bytes).eq_ignore_ascii_case(digest) {
            return Err("native.selectionChanged".into());
        }
        let runtime = self.compatible_runtime()?;
        let pins = &runtime.pins;
        self.record_runtime(Some(&package), pins, runtime.revision);
        self.advance_generation()?;
        if self.session.is_some() {
            progress(ActivationStep::RESTORING);
        }
        self.stop_cleanly()?;
        progress(ActivationStep::CLOSING);
        let was_running = restart::close(Some(pins))?;
        progress(ActivationStep::PREPARING);
        // Stage immediately before launch, not while waiting for the old
        // browser to exit. If preparation fails, reopen stock only if no
        // uncertain native session exists.
        let result = match launch::Prepared::new(&self.root, bytes, &runtime) {
            Ok(prepared) => {
                // Brave can reopen during staging. Check before arming recovery.
                restart::require_idle()?;
                progress(ActivationStep::LAUNCHING);
                prepared.spawn(&self.root, package.clone(), digest)
            }
            Err(error) => Err(error),
        };
        match result {
            Ok(session) => {
                self.session = Some(session);
                self.record(Some(&package), Event::ControllerStarted);
                progress(ActivationStep::CONFIRMING);
                Ok(())
            }
            Err(error) => {
                self.record(
                    Some(&package),
                    Event::ControllerLaunchFailed {
                        os_error: error.raw_os_error(),
                    },
                );
                self.reject_update((pins.version.clone(), runtime.revision));
                // A failed launch before the recovery latch was armed may
                // reopen stock. Any uncertain live session blocks this.
                if !self.recovery_required() {
                    restart::reopen(was_running, Some(pins))?;
                } else {
                    self.recovery_pins = Some(pins.clone());
                }
                Err("native.startFailed".into())
            }
        }
    }

    pub fn stop(&mut self) {
        self.poll();
        if let Some(session) = self.session.as_mut() {
            // Closing the private pipe requests authenticated restoration.
            if session.control.take().is_some() {
                let _ =
                    diagnostic::record(&self.root, Some(&session.package), Event::StopRequested);
            }
        }
    }

    fn stop_cleanly(&mut self) -> Result<(), String> {
        self.stop();
        if !restart::wait_until(|| !self.busy(), 60, || std::thread::sleep(restart::POLL)) {
            return Err("native.stopTimeout".into());
        }
        // Never close Brave before an active session's authenticated Stop
        // has succeeded. A fault requires separately approved recovery.
        self.allow_mutation()
    }

    pub fn stop_and_restart(&mut self) -> Result<(), String> {
        self.advance_generation()?;
        let pins = self
            .session
            .as_ref()
            .map(|session| session.pins.clone())
            .or_else(|| {
                self.compatible_runtime()
                    .ok()
                    .map(|runtime| runtime.pins.clone())
            })
            .ok_or("native.runtimeUnavailable")?;
        self.stop_cleanly()?;
        let was_running = restart::close(Some(&pins)).map_err(|_| "native.restartIncomplete")?;
        restart::reopen(was_running, Some(&pins))
    }

    pub fn recover_and_restart(&mut self) -> Result<(), String> {
        if self.busy() {
            return Err("native.busy".into());
        }
        if !self.recovery_required() {
            return Ok(());
        }
        // An already-closed browser can still be recovered if its build
        // changed. A running unsupported image requires manual close.
        let pins = self.recovery_pins.clone().or_else(|| {
            self.compatible_runtime()
                .ok()
                .map(|runtime| runtime.pins.clone())
        });
        let was_running = restart::close(pins.as_ref())?;
        self.recover()?;
        restart::reopen(was_running, pins.as_ref())
    }

    fn recover(&mut self) -> Result<(), String> {
        if self.busy() {
            return Err("native.busy".into());
        }
        if !self.recovery_required() {
            return Ok(());
        }
        bms_supervisor::RuntimeTabPreview::require_regular_recovery_idle()
            .map_err(|_| "native.closeBrave".to_string())?;
        check_ancestors(&self.root).map_err(|_| "native.recovery")?;
        // Retain prior session files and recovery evidence. Explicit native
        // consent and a closed browser are required before clearing the lock.
        self.advance_generation()?;
        remove_acknowledged_pending(&self.pending()).map_err(|_| "native.recovery")?;
        self.fault = false;
        self.failure = None;
        self.recovery_pins = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
