use std::{
    io,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) fn unix_now() -> io::Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs())
}

/// Monotonic deadline bounded by both signed registry and package expiry.
pub(super) struct Lease {
    floor: u64,
    expiry: u64,
    deadline: Instant,
}

impl Lease {
    pub(super) fn new(floor: u64, expiry: u64, timeout: Duration) -> io::Result<Self> {
        if timeout.is_zero() || timeout > Duration::from_secs(300) {
            return Err(io::Error::other("invalid isolated preview deadline"));
        }
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let remaining = Duration::from_secs(expiry)
            .checked_sub(wall)
            .filter(|value| !value.is_zero())
            .ok_or_else(|| io::Error::other("preview lease expired"))?;
        let mut lease = Self {
            floor,
            expiry,
            deadline: Instant::now() + remaining.min(timeout),
        };
        lease.check()?;
        Ok(lease)
    }

    pub(super) fn deadline(&self) -> Instant {
        self.deadline
    }

    pub(super) fn check(&mut self) -> io::Result<u64> {
        let now = unix_now()?;
        if Instant::now() >= self.deadline || now < self.floor || now >= self.expiry {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "preview clock or lease refused",
            ));
        }
        self.floor = now;
        Ok(now)
    }
}
