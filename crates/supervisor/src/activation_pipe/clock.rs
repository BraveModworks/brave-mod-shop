//! A signed lease's wall-clock window, checked during pending pipe operations.
//! The transport also retains its original monotonic deadline.
use std::{
    cell::Cell,
    io,
    panic::{catch_unwind, AssertUnwindSafe},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) const CHECK_INTERVAL_MS: u32 = 250;

/// A trusted host callback is still safe Rust and may panic. Refuse the
/// lease instead of unwinding through a pending Windows kernel operation.
pub(crate) fn check_guard(check: &dyn Fn() -> io::Result<()>) -> io::Result<()> {
    catch_unwind(AssertUnwindSafe(check))
        .map_err(|_| io::Error::other("activation package guard panicked"))?
}

/// Revalidate an installed-package lease during a stalled transport without
/// repeatedly reading the entire trust cache for every pipe fragment.
pub(super) struct GuardCheck<'a> {
    check: &'a dyn Fn() -> io::Result<()>,
    last: Cell<Instant>,
    refused: Cell<bool>,
}

impl<'a> GuardCheck<'a> {
    pub(super) fn new(check: &'a dyn Fn() -> io::Result<()>) -> io::Result<Self> {
        check_guard(check)?;
        Ok(Self {
            check,
            last: Cell::new(Instant::now()),
            refused: Cell::new(false),
        })
    }

    pub(super) fn check(&self) -> io::Result<()> {
        if self.refused.get() {
            return Err(io::Error::other("activation package lease retired"));
        }
        if self.last.get().elapsed() >= Duration::from_millis(u64::from(CHECK_INTERVAL_MS)) {
            if let Err(error) = check_guard(self.check) {
                self.refused.set(true);
                return Err(error);
            }
            self.last.set(Instant::now());
        }
        Ok(())
    }
}

/// Windows can set its clock back at any time, for example after a time sync.
/// The lease then keeps counting with the monotonic clock, so a session goes
/// on without gaining any time.
pub(crate) struct LeaseClock {
    started: Instant,
    started_at: u64,
    latest: Cell<u64>,
    expiry: u64,
    refused: Cell<bool>,
}

impl LeaseClock {
    pub(crate) fn remaining(&self) -> io::Result<Duration> {
        let now = self.check()?;
        // The signed clock uses whole seconds. Round down rather than
        // grant an additional partial second of authorization.
        Ok(Duration::from_secs(
            self.expiry.saturating_sub(now).saturating_sub(1),
        ))
    }

    pub(crate) fn new(floor: u64, expiry: u64) -> io::Result<Self> {
        let started_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        let clock = Self {
            started: Instant::now(),
            started_at,
            latest: Cell::new(floor),
            expiry,
            refused: Cell::new(false),
        };
        // The floor comes from an earlier observation. A clock behind it
        // cannot start a lease.
        clock.observe(started_at)?;
        Ok(clock)
    }

    pub(crate) fn check(&self) -> io::Result<u64> {
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |wall| wall.as_secs());
        let now = self.at(wall, self.started.elapsed());
        self.observe(now)?;
        Ok(now)
    }

    /// The latest time that any clock supports. It never goes back.
    fn at(&self, wall: u64, elapsed: Duration) -> u64 {
        wall.max(self.started_at.saturating_add(elapsed.as_secs()))
            .max(self.latest.get())
    }

    fn observe(&self, now: u64) -> io::Result<()> {
        if self.refused.get() || now < self.latest.get() || now >= self.expiry {
            self.refused.set(true);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "activation pipe lease clock refused",
            ));
        }
        self.latest.set(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    fn clock(latest: u64, expiry: u64) -> LeaseClock {
        LeaseClock {
            started: Instant::now(),
            started_at: latest,
            latest: Cell::new(latest),
            expiry,
            refused: Cell::new(false),
        }
    }

    #[test]
    fn a_clock_set_back_neither_ends_nor_extends_the_lease() {
        let clock = clock(100, 200);
        let secs = Duration::from_secs;
        clock.observe(clock.at(130, secs(30))).unwrap();
        // One second or several years back: the monotonic clock goes on.
        clock.observe(clock.at(129, secs(31))).unwrap();
        assert_eq!(clock.latest.get(), 131);
        clock.observe(clock.at(0, secs(60))).unwrap();
        assert_eq!(clock.latest.get(), 160);
        // The lease still ends after its original length.
        assert!(clock.observe(clock.at(0, secs(100))).is_err());
        assert!(clock.observe(clock.at(150, secs(60))).is_err());
    }

    #[test]
    fn a_clock_set_forward_counts_even_after_it_is_corrected() {
        let clock = clock(100, 200);
        clock
            .observe(clock.at(180, Duration::from_secs(1)))
            .unwrap();
        assert_eq!(clock.at(102, Duration::from_secs(2)), 180);
        assert!(clock
            .observe(clock.at(200, Duration::from_secs(3)))
            .is_err());
    }

    #[test]
    fn a_lease_cannot_start_behind_its_floor() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!(LeaseClock::new(now + 60, now + 120).is_err());
        assert!(LeaseClock::new(now, now + 120).unwrap().check().is_ok());
    }

    #[test]
    fn checks_forward_expiry_and_backward_clock_changes() {
        let first = clock(100, 200);
        first.observe(100).unwrap();
        first.observe(150).unwrap();
        assert!(first.observe(149).is_err());
        assert!(first.observe(150).is_err());

        let fresh = clock(100, 200);
        fresh.observe(199).unwrap();
        assert!(fresh.observe(200).is_err());
        assert!(fresh.observe(250).is_err());
        assert!(fresh.observe(199).is_err());
    }

    #[test]
    fn shared_observations_cannot_rollback_across_controller_and_transport() {
        let controller = Rc::new(clock(100, 200));
        let transport = Rc::clone(&controller);
        controller.observe(120).unwrap();
        transport.observe(150).unwrap();
        assert!(controller.observe(140).is_err());
        assert!(transport.observe(160).is_err());
    }
}
