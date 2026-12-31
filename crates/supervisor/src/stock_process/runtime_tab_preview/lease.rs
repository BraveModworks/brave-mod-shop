use crate::activation_pipe::{check_guard, LeaseClock};
use std::{
    io,
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) fn unix_now() -> io::Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs())
}

/// Monotonic deadline bounded by both signed registry and package expiry.
pub(super) struct Lease<'a> {
    clock: Rc<LeaseClock>,
    deadline: Instant,
    guard: Option<&'a dyn Fn() -> io::Result<()>>,
    last_guard_check: Instant,
}

impl<'a> Lease<'a> {
    pub(super) fn new(
        floor: u64,
        expiry: u64,
        timeout: Duration,
        guard: Option<&'a dyn Fn() -> io::Result<()>>,
    ) -> io::Result<Self> {
        Self::bounded(floor, expiry, timeout, Duration::from_secs(300), guard)
    }

    #[cfg(feature = "regular-profile-preview")]
    pub(super) fn new_regular(
        floor: u64,
        expiry: u64,
        timeout: Duration,
        guard: Option<&'a dyn Fn() -> io::Result<()>>,
    ) -> io::Result<Self> {
        Self::bounded(floor, expiry, timeout, crate::REGULAR_PROFILE_LIMIT, guard)
    }

    fn bounded(
        floor: u64,
        expiry: u64,
        timeout: Duration,
        maximum: Duration,
        guard: Option<&'a dyn Fn() -> io::Result<()>>,
    ) -> io::Result<Self> {
        if timeout.is_zero() || timeout > maximum {
            return Err(io::Error::other("invalid preview deadline"));
        }
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let remaining = Duration::from_secs(expiry)
            .checked_sub(wall)
            .filter(|value| !value.is_zero())
            .ok_or_else(|| io::Error::other("preview lease expired"))?;
        let mut lease = Self {
            clock: Rc::new(LeaseClock::new(floor, expiry)?),
            deadline: Instant::now() + remaining.min(timeout),
            guard,
            last_guard_check: Instant::now(),
        };
        lease.check()?;
        Ok(lease)
    }

    pub(super) fn deadline(&self) -> Instant {
        self.deadline
    }

    pub(super) fn remaining(&mut self) -> io::Result<Duration> {
        self.poll()?;
        Ok(self
            .clock
            .remaining()?
            .min(self.deadline.saturating_duration_since(Instant::now())))
    }

    pub(super) fn clock(&self) -> Rc<LeaseClock> {
        Rc::clone(&self.clock)
    }

    pub(super) fn guard(&self) -> Option<&'a dyn Fn() -> io::Result<()>> {
        self.guard
    }

    pub(super) fn check(&mut self) -> io::Result<u64> {
        self.check_clock()?;
        if let Some(guard) = self.guard {
            check_guard(guard)?;
        }
        self.last_guard_check = Instant::now();
        // A filesystem revalidation may itself take time. Do not admit a
        // transition after it has consumed the remaining lifetime.
        self.check_clock()
    }

    pub(super) fn poll(&mut self) -> io::Result<u64> {
        if self.last_guard_check.elapsed() >= Duration::from_millis(250) {
            self.check()
        } else {
            self.check_clock()
        }
    }

    fn check_clock(&mut self) -> io::Result<u64> {
        if Instant::now() >= self.deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "preview clock or lease refused",
            ));
        }
        self.clock.check()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn lease_refuses_initial_and_later_guard_failures() {
        let now = unix_now().unwrap();
        let allowed = Cell::new(false);
        let guard = || {
            if allowed.get() {
                Ok(())
            } else {
                Err(io::Error::other("catalog selection refused"))
            }
        };
        assert!(Lease::new(now, now + 60, Duration::from_secs(30), Some(&guard)).is_err());
        allowed.set(true);
        let mut lease = Lease::new(now, now + 60, Duration::from_secs(30), Some(&guard)).unwrap();
        assert!(lease.check().is_ok());
        allowed.set(false);
        // Simulate the next periodic active-loop revalidation, without sleep.
        lease.last_guard_check = Instant::now() - Duration::from_millis(250);
        assert_eq!(
            lease.poll().unwrap_err().to_string(),
            "catalog selection refused"
        );
    }

    #[cfg(feature = "regular-profile-preview")]
    #[test]
    fn only_a_regular_session_outlasts_a_working_day() {
        let limit = crate::REGULAR_PROFILE_LIMIT;
        let now = unix_now().unwrap();
        let expiry = now + limit.as_secs();
        let mut lease = Lease::new_regular(now, expiry, limit, None).unwrap();
        assert!(lease.remaining().unwrap() > Duration::from_secs(24 * 60 * 60));
        assert!(Lease::new(now, expiry, limit, None).is_err());
        let longer = limit + Duration::from_secs(1);
        assert!(Lease::new_regular(now, expiry, longer, None).is_err());
    }

    #[test]
    fn signed_expiry_and_monotonic_deadline_bound_guard() {
        let now = unix_now().unwrap();
        let calls = Cell::new(0);
        let guard = || {
            calls.set(calls.get() + 1);
            Ok(())
        };
        assert!(Lease::new(now, now, Duration::from_secs(300), Some(&guard)).is_err());
        assert_eq!(calls.get(), 0);
        let mut lease = Lease::new(now, now + 60, Duration::from_secs(300), Some(&guard)).unwrap();
        assert!(
            lease.deadline().saturating_duration_since(Instant::now()) <= Duration::from_secs(60)
        );
        lease.deadline = Instant::now();
        assert_eq!(lease.check().unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(calls.get(), 1);
    }
}
