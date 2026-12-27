//! Owns the manager's private control pipe and durable recovery marker.
//! Never terminates a browser or its process job.
use super::{
    assets, browser,
    diagnostic::{self, Event, Operation},
    install::{self, Installation, InstalledBuild},
    measure::{Measured, Measurements},
    plan::Member,
    recovery::{check_ancestors, completed_previous, remove_acknowledged_pending},
    restart, Activation, Package, Progress, RegularStatus, Step,
};
#[cfg_attr(target_os = "linux", path = "linux/ended.rs")]
mod ended;
#[cfg_attr(target_os = "linux", path = "linux/launch.rs")]
mod launch;
use ended::{Browser, Watch};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

const STOP_TIMEOUT: Duration = Duration::from_secs(15);
/// A closing manager must not look frozen.
#[cfg(target_os = "linux")]
const LEAVE_TIMEOUT: Duration = Duration::from_secs(5);

struct Session {
    package: Package,
    members: Vec<Member>,
    palette: Option<launch::Palette>,
    child: launch::Controller,
    control: Option<launch::Control>,
    running: Arc<AtomicBool>,
    scope_reported: bool,
    pins: assets::Pins,
    revision: u32,
    group_border: Option<bool>,
    directory: PathBuf,
    watch: Option<Watch>,
}

pub(crate) struct RegularRuntime {
    root: PathBuf,
    session: Option<Session>,
    fault: bool,
    failure: Option<&'static str>,
    generation: u64,
    installation: Installation,
    measurements: Measurements,
    runtime_lookup: &'static str,
    embedded_runtime: Option<Arc<assets::Runtime>>,
    compatible: Option<Arc<assets::Runtime>>,
    next_runtime: Option<Arc<assets::Runtime>>,
    last_active: Option<(String, u32)>,
    rejected_update: Option<(String, u32)>,
    recovery_pins: Option<assets::Pins>,
    /// The browser of a session whose controller was lost while it was open.
    lost: Option<(Watch, PathBuf)>,
}

impl RegularRuntime {
    pub fn new(root: PathBuf) -> Self {
        Self {
            measurements: Measurements::open(&root),
            embedded_runtime: assets::embedded().ok().map(Arc::new),
            root,
            ..Self::unopened()
        }
    }

    /// Holds the place of a runtime that is still being opened.
    pub fn unopened() -> Self {
        Self {
            measurements: Measurements::default(),
            root: PathBuf::new(),
            session: None,
            fault: false,
            failure: None,
            generation: 0,
            installation: Installation::Checking,
            runtime_lookup: "waiting",
            embedded_runtime: None,
            compatible: None,
            next_runtime: None,
            last_active: None,
            rejected_update: None,
            recovery_pins: None,
            lost: None,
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

    /// Retire a marker whose session is known to be over. Native changes end
    /// with the browser that held them, so closing it leaves nothing to undo.
    fn clear_completed(&mut self) {
        if self.session.is_some() {
            return;
        }
        match self.lost.as_ref().map(|(watch, _)| watch.browser()) {
            Some(Browser::Closed) => {
                self.lost = None;
                if remove_acknowledged_pending(&self.pending()).is_ok()
                    && self.advance_generation().is_ok()
                {
                    self.fault = false;
                    self.failure = None;
                    self.recovery_pins = None;
                }
            }
            Some(Browser::Crashed) => {
                if let Some((_, directory)) = self.lost.take() {
                    self.crashed(&directory);
                }
            }
            Some(Browser::Open) | None => {}
        }
        if !self.fault && (completed_previous(&self.root) || ended::previous_over(&self.root)) {
            let _ = fs::remove_file(self.pending());
        }
    }

    fn crashed(&mut self, directory: &Path) {
        ended::record_crash(directory);
        self.fault = true;
        self.failure = Some("native.browserCrashed");
    }

    fn poll(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let had_scope = session.running.load(Ordering::Acquire);
        // The layout controller can signal readiness only after the visual
        // adapter has loaded. Missing or divergent colors revoke the set.
        if had_scope
            && !session.scope_reported
            && session.control.is_some()
            && session.palette.as_ref().is_some_and(|p| !p.acknowledged())
        {
            session.control.take();
            self.failure = Some("native.activationRecovery");
        }
        if had_scope && !session.scope_reported && session.control.is_some() {
            session.scope_reported = true;
            self.last_active = Some((session.pins.version.clone(), session.revision));
            let _ = diagnostic::record(&self.root, Some(&session.package), Event::ScopeReady);
        }
        if session.watch.is_none() {
            if let Ok(watch) = Watch::attach(&session.child, &session.directory) {
                let _ = watch.record(&session.directory);
                session.watch = Some(watch);
            }
        }
        match session.child.try_wait() {
            Ok(None) => {}
            Ok(Some(exit)) => {
                let attempted = (session.pins.version.clone(), session.revision);
                let pins = session.pins.clone();
                let stop_requested = session.control.is_none();
                let package = session.package.clone();
                let directory = session.directory.clone();
                let watch = session.watch.take();
                self.session = None;
                if self.advance_generation().is_err() {
                    self.fault = true;
                }
                let restoration_confirmed = completed_previous(&self.root);
                let restored = exit.success() && restoration_confirmed;
                if restored && !had_scope && !stop_requested {
                    // Brave refused the set and never changed.
                    self.failure = Some("native.startFailed");
                    self.reject_update(attempted.clone());
                }
                // The controller cannot restore a browser that is gone. That
                // is how every session ends when the user just closes Brave.
                let browser = match &watch {
                    _ if restored => None,
                    Some(watch) => Some(watch.browser()),
                    None => ended::previous_over(&self.root).then_some(Browser::Closed),
                };
                // Do not discard a previously observed fault even if a
                // subsequent process observation succeeds.
                self.fault = self.fault
                    || !(restored || browser == Some(Browser::Closed))
                    || fs::remove_file(self.pending()).is_err();
                let mut scaled = false;
                match browser {
                    Some(Browser::Closed) => {
                        self.failure = (!had_scope).then_some("native.activationClosed");
                        self.record(Some(&package), Event::BrowserClosed);
                    }
                    Some(Browser::Crashed) => {
                        self.crashed(&directory);
                        self.record(Some(&package), Event::BrowserCrashed);
                    }
                    Some(Browser::Open) => {
                        scaled = watch.as_ref().is_some_and(Watch::scaled);
                        self.lost = watch.map(|watch| (watch, directory));
                    }
                    None => {}
                }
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
                    // An unsupported window says nothing about the runtime.
                    if scaled {
                        self.failure = Some("native.activationScaling");
                    } else {
                        if browser != Some(Browser::Crashed) {
                            self.failure = Some("native.activationRecovery");
                        }
                        self.reject_update(attempted);
                    }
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
            Some(session) if session.scope_reported => {
                ("running", Some(session.package.id.clone()))
            }
            Some(session) => ("starting", Some(session.package.id.clone())),
            None if self.recovery_required() => ("recovery", None),
            None => ("off", None),
        };
        // Unknown counts as running: never promise a plain start.
        let browser_running = browser::running().unwrap_or(true);
        RegularStatus {
            cancelled: false,
            generation: self.generation,
            platform: super::PLATFORM,
            available: self.embedded_runtime.is_some(),
            phase,
            members: self
                .session
                .as_ref()
                .filter(|s| phase == "running" && s.scope_reported)
                .map(|s| s.members.clone())
                .unwrap_or_default(),
            id,
            compatibility: self.compatibility(),
            runtime_lookup: self.runtime_lookup,
            installed_build: self.installation.build().map(str::to_owned),
            session_build: self
                .session
                .as_ref()
                .map(|session| session.pins.version.clone()),
            capabilities: self
                .compatible
                .as_ref()
                .map_or_else(Vec::new, |runtime| runtime.features.capabilities.clone()),
            group_border: self
                .compatible
                .as_ref()
                .and_then(|runtime| runtime.features.group_border),
            session_group_border: self
                .session
                .as_ref()
                .and_then(|session| session.group_border),
            runtime_trust: self
                .compatible
                .as_ref()
                .map(|runtime| runtime.features.trust.label()),
            runtime_revision: self
                .session
                .as_ref()
                .map(|session| session.revision)
                .filter(|revision| *revision > 0),
            runtime_update_ready: self.compatible.as_ref().is_some_and(|selected| {
                match &self.session {
                    Some(active) => {
                        selected.pins.version != active.pins.version
                            || selected.revision > active.revision
                    }
                    None => {
                        phase == "off"
                            && self
                                .next_runtime
                                .as_ref()
                                .is_some_and(|staged| Arc::ptr_eq(selected, staged))
                            && self.last_active.as_ref().is_none_or(|(version, revision)| {
                                version != &selected.pins.version || *revision != selected.revision
                            })
                    }
                }
            }),
            crash_logging: diagnostic::enabled(&self.root),
            failure: self.failure,
            browser_running,
            recovery_restart: phase == "recovery"
                && browser_running
                && !ended::processes_gone(&self.root),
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

    /// Where finished sessions can be pruned without holding the runtime lock.
    pub(crate) fn root(&self) -> &Path {
        &self.root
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
        if self.embedded_runtime.is_none() {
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

    fn compatibility(&self) -> &'static str {
        if self.embedded_runtime.is_none() {
            return "unavailable";
        }
        match &self.installation {
            Installation::Checking => "checking",
            Installation::Missing => "missing",
            #[cfg(target_os = "linux")]
            Installation::Sandboxed => "sandboxed",
            Installation::Updating(_) => "updating",
            Installation::Present(_) if self.compatible.is_some() => "compatible",
            Installation::Present(installed)
                if self.measurements.awaited(installed) && self.candidates().next().is_some() =>
            {
                "checking"
            }
            Installation::Present(_) => "unsupported",
        }
    }

    pub fn observe_installation(&mut self) -> Result<(), String> {
        if self.embedded_runtime.is_none() {
            return Ok(());
        }
        self.update_installation(install::observe(&self.installation))?;
        if self.measurements.poll(&self.root) {
            self.select_compatible_runtime();
        }
        if self.candidates().next().is_some() {
            if let Installation::Present(installed) = &self.installation {
                self.measurements.request(installed);
            }
        }
        Ok(())
    }

    pub(super) fn measured(&self, installed: &InstalledBuild) -> Option<Measured> {
        self.measurements.known(installed).cloned()
    }

    pub(super) fn record_measurement(&mut self, measured: Measured) {
        self.measurements.record(&self.root, measured);
    }

    fn update_installation(&mut self, next: Installation) -> Result<(), String> {
        if next != self.installation {
            self.advance_generation()?;
            self.installation = next;
            if self.runtime_lookup != "disabled" {
                self.runtime_lookup = "waiting";
            }
            self.select_compatible_runtime();
        }
        Ok(())
    }

    pub(super) fn installed_build(&self) -> Option<&InstalledBuild> {
        match &self.installation {
            Installation::Present(installed) => Some(installed),
            _ => None,
        }
    }

    pub(super) fn disable_runtime_lookup(&mut self) {
        self.runtime_lookup = "disabled";
    }

    pub(super) fn set_runtime_lookup(&mut self, installed: &InstalledBuild, status: &'static str) {
        if self.installed_build() == Some(installed) {
            self.runtime_lookup = status;
        }
    }

    fn select_compatible_runtime(&mut self) {
        self.compatible = self
            .installed_build()
            .and_then(|installed| self.measurements.known(installed).map(|m| (installed, m)))
            .and_then(|(installed, measured)| {
                self.match_runtime(|pins| measured.matches(installed, pins))
            });
    }

    /// Runtimes for the installed version, newest first.
    fn candidates(&self) -> impl Iterator<Item = &Arc<assets::Runtime>> {
        let version = self.installed_build().map(|build| build.version.as_str());
        self.next_runtime
            .iter()
            .chain(self.embedded_runtime.iter())
            .filter(move |runtime| version == Some(runtime.pins.version.as_str()))
    }

    fn match_runtime(
        &self,
        verify: impl Fn(&assets::Pins) -> bool,
    ) -> Option<Arc<assets::Runtime>> {
        self.candidates()
            .find(|runtime| verify(&runtime.pins))
            .cloned()
    }

    pub fn check_capabilities(&self, required: &[String]) -> Result<(), String> {
        self.compatible_runtime()?.features.require(required)
    }

    pub(super) fn has_seen_update(&self, build: &str, revision: u32) -> bool {
        self.embedded_runtime.as_ref().is_some_and(|bundled| {
            bundled.revision > 0 && bundled.pins.version == build && bundled.revision >= revision
        }) || self
            .next_runtime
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
            self.select_compatible_runtime();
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
            self.select_compatible_runtime();
        }
        self.rejected_update = Some(attempted);
    }

    fn compatible_runtime(&self) -> Result<Arc<assets::Runtime>, String> {
        let candidate = self.compatible.as_ref().ok_or("native.unsupportedBuild")?;
        // Its files must still be the ones that were measured.
        if install::observe(&self.installation) != self.installation {
            return Err("native.unsupportedBuild".into());
        }
        Ok(Arc::clone(candidate))
    }

    fn advance_generation(&mut self) -> Result<(), String> {
        self.generation = self.generation.checked_add(1).ok_or("native.recovery")?;
        Ok(())
    }

    #[cfg(windows)]
    /// The sign-in path can only start a closed, verified stock browser.
    pub(crate) fn launch_stock_at_sign_in(&mut self) -> Result<(), String> {
        self.allow_mutation()?;
        self.observe_installation()?;
        let runtime = self.compatible_runtime()?;
        restart::require_idle(true)?;
        restart::reopen(true, Some(&runtime.pins), &|_| {})
    }

    /// The exact package has been approved. Verify the supported browser
    /// before stopping an existing session or requesting normal closure.
    /// `start_only` consent covers opening Brave, never closing one.
    pub fn start(
        &mut self,
        activation: Activation,
        start_only: bool,
        progress: Progress<'_>,
    ) -> Result<(), String> {
        self.preflight()?;
        if self.generation != activation.generation {
            return Err("native.selectionChanged".into());
        }
        let Activation {
            generation: _,
            package,
            set,
            preview,
            required,
        } = activation;
        let digest = &set
            .members
            .first()
            .filter(|member| member.id == package.id)
            .ok_or("native.selectionChanged")?
            .sha256;
        if !assets::sha256(&preview.bytes).eq_ignore_ascii_case(digest) {
            return Err("native.selectionChanged".into());
        }
        let runtime = self.compatible_runtime()?;
        runtime.features.require(&required)?;
        if set.theme.is_some() != required.iter().any(|cap| cap == "ui.theme") {
            return Err("native.selectionChanged".into());
        }
        let pins = &runtime.pins;
        self.record_runtime(Some(&package), pins, runtime.revision);
        self.advance_generation()?;
        // Prepare the entire selection before asking a working session to stop.
        progress(Step::Preparing);
        let prepared = launch::Prepared::new(&self.root, &preview.bytes, &runtime, &set)
            .map_err(|_| "native.startFailed")?;
        self.failure = None;
        let was_running = if start_only {
            // Even if Brave opened during consent, there is no Stop or close authority.
            self.allow_mutation()?;
            restart::require_idle(true)?;
            false
        } else {
            self.stop_cleanly(progress)?;
            restart::close(Some(pins), progress)?
        };
        restart::require_idle(start_only)?;
        progress(Step::Launching);
        let result = prepared.spawn(
            &self.root,
            package.clone(),
            digest,
            preview.max_stack_members,
        );
        match result {
            Ok(session) => {
                self.session = Some(session);
                self.record(Some(&package), Event::ControllerStarted);
                progress(Step::Confirming);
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
                    restart::reopen(was_running, Some(pins), &|_| {})?;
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

    fn stop_cleanly(&mut self, progress: Progress<'_>) -> Result<(), String> {
        if self.session.is_some() {
            progress(Step::Restoring);
        }
        self.stop();
        if !restart::wait_until(
            || !self.busy(),
            restart::retries(STOP_TIMEOUT),
            || std::thread::sleep(restart::POLL),
        ) {
            return Err("native.stopTimeout".into());
        }
        // Never close Brave before an active session's authenticated Stop
        // has succeeded. A fault requires separately approved recovery.
        self.allow_mutation()
    }

    /// The manager is closing. Brave would restore itself, but only this
    /// manager can record that it did.
    #[cfg(target_os = "linux")]
    pub(crate) fn leave(&mut self) {
        self.stop();
        restart::wait_until(
            || !self.busy(),
            restart::retries(LEAVE_TIMEOUT),
            || std::thread::sleep(restart::POLL),
        );
    }

    pub fn stop_and_restart(
        &mut self,
        restart_allowed: bool,
        progress: Progress<'_>,
    ) -> Result<(), String> {
        self.advance_generation()?;
        self.stop_cleanly(progress)?;
        if !restart_allowed {
            return Ok(());
        }
        let pins = self
            .compatible_runtime()
            .map_err(|_| "native.restartIncomplete")?;
        let was_running =
            restart::close(Some(&pins.pins), progress).map_err(|_| "native.restartIncomplete")?;
        restart::reopen(was_running, Some(&pins.pins), progress)
    }

    pub fn recover_and_restart(
        &mut self,
        restart_allowed: bool,
        progress: Progress<'_>,
    ) -> Result<(), String> {
        if self.busy() {
            return Err("native.busy".into());
        }
        if !self.recovery_required() {
            return Ok(());
        }
        // Any Brave that is open now was started later and holds no changes.
        if ended::processes_gone(&self.root) {
            return self.acknowledge();
        }
        if !restart_allowed {
            return self.recover();
        }
        // An already-closed browser can still be recovered if its build
        // changed. A running unsupported image requires manual close.
        let pins = self.recovery_pins.clone().or_else(|| {
            self.compatible_runtime()
                .ok()
                .map(|runtime| runtime.pins.clone())
        });
        let was_running = restart::close(pins.as_ref(), progress)?;
        progress(Step::Restoring);
        self.recover()?;
        restart::reopen(was_running, pins.as_ref(), progress)
    }

    fn recover(&mut self) -> Result<(), String> {
        if self.busy() {
            return Err("native.busy".into());
        }
        if !self.recovery_required() {
            return Ok(());
        }
        browser::require_idle().map_err(|_| "native.closeBrave".to_string())?;
        self.acknowledge()
    }

    fn acknowledge(&mut self) -> Result<(), String> {
        check_ancestors(&self.root).map_err(|_| "native.recovery")?;
        // Retain prior session files and recovery evidence. Explicit native
        // consent and a closed browser are required before clearing the lock.
        self.advance_generation()?;
        remove_acknowledged_pending(&self.pending()).map_err(|_| "native.recovery")?;
        self.fault = false;
        self.failure = None;
        self.recovery_pins = None;
        self.lost = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
