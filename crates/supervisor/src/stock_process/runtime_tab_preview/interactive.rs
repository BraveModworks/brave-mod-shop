//! One-shot operator control for a supervised, disposable tab preview.
//! These states report the owned qualification session, not a production grant.
use super::{fixture::ScopeSignal, Lease, OwnedJob};
use std::{
    io,
    path::Path,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
    time::{Duration, Instant},
};

const STOP_RESERVE: Duration = Duration::from_secs(10);
const SCOPE_TIMEOUT: Duration = Duration::from_secs(20);
const START_POLL: Duration = Duration::from_millis(20);
const WATCH_POLL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum InteractivePreviewState {
    Idle,
    Starting,
    AwaitingScope,
    Running,
    Stopping,
    Stopped,
    Faulted,
    // The activation request is in flight; cancellation now requires Stop.
    Activating,
}

/// A trusted desktop/QA host can retain this control on another thread.
/// A stop request never clears recovery or acknowledges native restoration.
pub struct InteractivePreviewControl {
    state: AtomicU8,
    stop: AtomicBool,
}

impl Default for InteractivePreviewControl {
    fn default() -> Self {
        Self::new()
    }
}

impl InteractivePreviewControl {
    pub fn new() -> Self {
        Self {
            state: AtomicU8::new(InteractivePreviewState::Idle as u8),
            stop: AtomicBool::new(false),
        }
    }

    pub fn state(&self) -> InteractivePreviewState {
        use InteractivePreviewState::*;
        match self.state.load(Ordering::Acquire) {
            0 => Idle,
            1 => Starting,
            2 => AwaitingScope,
            3 => Running,
            4 => Stopping,
            5 => Stopped,
            7 => Activating,
            _ => Faulted,
        }
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn set_state(&self, state: InteractivePreviewState) {
        self.state.store(state as u8, Ordering::Release);
    }

    pub(super) fn begin(&self) -> io::Result<SessionRun<'_>> {
        self.state
            .compare_exchange(
                InteractivePreviewState::Idle as u8,
                InteractivePreviewState::Starting as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map_err(|_| io::Error::other("interactive preview control already used"))?;
        Ok(SessionRun {
            control: self,
            finished: false,
        })
    }

    pub(super) fn check_before_activation(&self) -> io::Result<()> {
        if self.state() == InteractivePreviewState::Starting && self.stop_requested() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "preview cancelled before activation",
            ));
        }
        Ok(())
    }
}

pub(super) struct SessionRun<'a> {
    control: &'a InteractivePreviewControl,
    finished: bool,
}

impl SessionRun<'_> {
    pub(super) fn finish(mut self, result: &io::Result<()>) {
        self.control.set_state(if result.is_ok() {
            InteractivePreviewState::Stopped
        } else {
            InteractivePreviewState::Faulted
        });
        self.finished = true;
    }
}

impl Drop for SessionRun<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.control.set_state(InteractivePreviewState::Faulted);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum RunMode<'a> {
    Qualification,
    Interactive(&'a InteractivePreviewControl),
    #[cfg(feature = "regular-profile-preview")]
    Regular(&'a InteractivePreviewControl),
}

impl<'a> RunMode<'a> {
    pub(super) fn interactive(self) -> bool {
        self.control().is_some()
    }

    pub(super) fn regular(self) -> bool {
        match self {
            #[cfg(feature = "regular-profile-preview")]
            Self::Regular(_) => true,
            _ => false,
        }
    }

    fn control(self) -> Option<&'a InteractivePreviewControl> {
        match self {
            Self::Qualification => None,
            Self::Interactive(control) => Some(control),
            #[cfg(feature = "regular-profile-preview")]
            Self::Regular(control) => Some(control),
        }
    }

    pub(super) fn check_start(self, lease: &mut Lease<'_>) -> io::Result<()> {
        if let Some(control) = self.control() {
            control.check_before_activation()?;
            if lease.remaining()? <= STOP_RESERVE {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "insufficient interactive preview lifetime",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn before_activate(self, lease: &mut Lease<'_>) -> io::Result<()> {
        self.check_start(lease)?;
        if let Some(control) = self.control() {
            // From this point cancellation must use authenticated Stop.
            control.set_state(InteractivePreviewState::Activating);
        }
        Ok(())
    }

    /// Only the authenticated Ready and confirmed coordinator transition
    /// establish the start of the independent scope-observation interval.
    pub(super) fn after_activate(self) {
        if let Some(control) = self.control() {
            control.set_state(InteractivePreviewState::AwaitingScope);
        }
    }

    pub(super) fn await_stop(
        self,
        job: &OwnedJob,
        profile: &Path,
        lease: &mut Lease<'_>,
    ) -> io::Result<()> {
        match self {
            Self::Qualification => super::fixture::await_acceptance(job, profile, lease),
            Self::Interactive(control) => await_interactive(control, job, profile, lease),
            #[cfg(feature = "regular-profile-preview")]
            Self::Regular(control) => await_interactive(control, job, profile, lease),
        }
    }

    pub(super) fn stop_deadline(self, lease_deadline: Instant, now: Instant) -> Instant {
        if self.regular() {
            lease_deadline.min(now + STOP_RESERVE)
        } else {
            lease_deadline
        }
    }
}

fn await_interactive(
    control: &InteractivePreviewControl,
    job: &OwnedJob,
    profile: &Path,
    lease: &mut Lease<'_>,
) -> io::Result<()> {
    let mut signal = ScopeSignal::new(profile.join("native-drag-trace.log"));
    let scope_deadline = Instant::now() + SCOPE_TIMEOUT;
    loop {
        let remaining = lease.remaining()?;
        job.verify_owned()?;
        let scoped = signal.poll()?;
        if scoped && control.state() == InteractivePreviewState::AwaitingScope {
            control.set_state(InteractivePreviewState::Running);
        }
        if !scoped && control.state() == InteractivePreviewState::Running {
            return Err(io::Error::other("interactive tab scope observation lost"));
        }
        if control.stop_requested() || remaining <= STOP_RESERVE {
            control.set_state(InteractivePreviewState::Stopping);
            return Ok(());
        }
        if !scoped && Instant::now() >= scope_deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "interactive tab scope not observed",
            ));
        }
        // Report the start without delay, then stay light for the session.
        std::thread::sleep(if scoped { WATCH_POLL } else { START_POLL });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "regular-profile-preview")]
    #[test]
    fn regular_stop_deadline_is_short_and_never_extends_lease() {
        let control = InteractivePreviewControl::new();
        let now = Instant::now();
        let long = now + crate::REGULAR_PROFILE_LIMIT;
        let short = now + Duration::from_secs(2);
        assert_eq!(
            RunMode::Regular(&control).stop_deadline(long, now),
            now + STOP_RESERVE
        );
        assert_eq!(RunMode::Regular(&control).stop_deadline(short, now), short);
        assert_eq!(
            RunMode::Interactive(&control).stop_deadline(long, now),
            long
        );
        assert_eq!(RunMode::Qualification.stop_deadline(long, now), long);
    }

    #[test]
    fn control_is_one_shot_and_stop_does_not_claim_restoration() {
        let control = InteractivePreviewControl::new();
        let run = control.begin().unwrap();
        assert!(control.begin().is_err());
        control.request_stop();
        assert_eq!(control.state(), InteractivePreviewState::Starting);
        assert_eq!(
            control.check_before_activation().unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        control.set_state(InteractivePreviewState::Activating);
        assert!(control.check_before_activation().is_ok());
        RunMode::Interactive(&control).after_activate();
        assert_eq!(control.state(), InteractivePreviewState::AwaitingScope);
        assert!(control.check_before_activation().is_ok());
        assert!(control.stop_requested());
        run.finish(&Err(io::Error::other("restore refused")));
        assert_eq!(control.state(), InteractivePreviewState::Faulted);
        assert!(control.begin().is_err());
    }

    #[test]
    fn abandonment_is_not_success() {
        let control = InteractivePreviewControl::new();
        drop(control.begin().unwrap());
        assert_eq!(control.state(), InteractivePreviewState::Faulted);
    }

    #[test]
    fn stop_can_be_requested_from_another_thread() {
        let control = InteractivePreviewControl::new();
        let run = control.begin().unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| control.request_stop());
        });
        assert!(control.stop_requested());
        run.finish(&Ok(()));
        assert_eq!(control.state(), InteractivePreviewState::Stopped);
    }
}
