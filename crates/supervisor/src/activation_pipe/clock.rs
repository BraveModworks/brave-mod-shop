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

pub(crate) struct LeaseClock {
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
        let clock = Self {
            latest: Cell::new(floor),
            expiry,
            refused: Cell::new(false),
        };
        clock.check()?;
        Ok(clock)
    }

    pub(crate) fn check(&self) -> io::Result<u64> {
        let now = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(wall) => wall.as_secs(),
            Err(error) => {
                self.refused.set(true);
                return Err(io::Error::other(error));
            }
        };
        self.observe(now)?;
        Ok(now)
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

    #[test]
    fn checks_forward_expiry_and_backward_clock_changes() {
        let clock = LeaseClock {
            latest: Cell::new(100),
            expiry: 200,
            refused: Cell::new(false),
        };
        clock.observe(100).unwrap();
        clock.observe(150).unwrap();
        assert!(clock.observe(149).is_err());
        assert!(clock.observe(150).is_err());

        let fresh = LeaseClock {
            latest: Cell::new(100),
            expiry: 200,
            refused: Cell::new(false),
        };
        fresh.observe(199).unwrap();
        assert!(fresh.observe(200).is_err());
        assert!(fresh.observe(250).is_err());
        assert!(fresh.observe(199).is_err());
    }

    #[test]
    fn shared_observations_cannot_rollback_across_controller_and_transport() {
        let controller = Rc::new(LeaseClock {
            latest: Cell::new(100),
            expiry: 200,
            refused: Cell::new(false),
        });
        let transport = Rc::clone(&controller);
        controller.observe(120).unwrap();
        transport.observe(150).unwrap();
        assert!(controller.observe(140).is_err());
        assert!(transport.observe(160).is_err());
    }
}
