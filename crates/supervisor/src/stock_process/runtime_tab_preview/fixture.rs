use super::{Lease, OwnedJob};
use crate::host_state::{checked_directory, checked_regular_file};
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) fn validate_version(version: &str) -> io::Result<()> {
    if version.is_empty()
        || version.len() > 32
        || version.split('.').count() != 4
        || !version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(io::Error::other("expected an exact dotted Brave version"));
    }
    Ok(())
}

pub(super) fn validate_fixture(root: &Path, version: &str) -> io::Result<PathBuf> {
    validate_version(version)?;
    checked_directory(root).map_err(io::Error::other)?;
    let profile = root.join("brave-stack-tabs-lab");
    checked_directory(&profile).map_err(io::Error::other)?;
    checked_regular_file(&profile.join(".brave-stack-tabs-lab")).map_err(io::Error::other)?;
    for entry in fs::read_dir(&profile)? {
        if entry?.file_name() != ".brave-stack-tabs-lab" {
            return Err(io::Error::other("expected a fresh disposable test profile"));
        }
    }
    for page in ["Alpha.html", "Beta.html", "Gamma.html"] {
        checked_regular_file(&root.join(page)).map_err(io::Error::other)?;
    }
    Ok(profile)
}

pub(super) fn await_acceptance(
    job: &OwnedJob,
    profile: &Path,
    lease: &mut Lease<'_>,
) -> io::Result<()> {
    let trace = profile.join("native-drag-trace.log");
    loop {
        lease.poll()?;
        job.verify_owned()?;
        if trace.try_exists()? && acceptance_signal(&trace)? {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn acceptance_signal(trace: &Path) -> io::Result<bool> {
    let log = read_trace(trace)?;
    for line in log.split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii) {
        if line == b"stack-sdk test: waiting for authenticated stock restoration" {
            // Readiness only; restoration is acknowledged on the attested channel.
            return Ok(true);
        }
        if line == b"stack-sdk test: native checks timed out" {
            return Err(io::Error::other("native visual checks timed out"));
        }
    }
    Ok(false)
}

fn read_trace(trace: &Path) -> io::Result<Vec<u8>> {
    checked_regular_file(trace).map_err(io::Error::other)?;
    let mut log = Vec::new();
    fs::File::open(trace)?.take(262_145).read_to_end(&mut log)?;
    if log.len() > 262_144 {
        return Err(io::Error::other("preview trace exceeds limit"));
    }
    Ok(log)
}

/// Follows the adapter's trace for the length of a session. Every tab press
/// adds lines, so a day of use writes far more than the startup checks read.
/// Take only what is new, and hold no more than one line of it.
pub(super) struct ScopeSignal {
    trace: PathBuf,
    read: u64,
    line: Vec<u8>,
    scoped: bool,
}

impl ScopeSignal {
    const MAX_LINE: usize = 1024;
    const MAX_NEW: u64 = 65_536;

    pub(super) fn new(trace: PathBuf) -> Self {
        Self {
            trace,
            read: 0,
            line: Vec::new(),
            scoped: false,
        }
    }

    /// True once the adapter has reported a scope. Its retirement is an error.
    pub(super) fn poll(&mut self) -> io::Result<bool> {
        if self.read == 0 && !self.trace.try_exists()? {
            return Ok(false);
        }
        checked_regular_file(&self.trace).map_err(io::Error::other)?;
        let mut file = fs::File::open(&self.trace)?;
        if file.metadata()?.len() < self.read {
            return Err(io::Error::other("interactive tab scope observation lost"));
        }
        file.seek(SeekFrom::Start(self.read))?;
        let mut new = Vec::new();
        file.take(Self::MAX_NEW).read_to_end(&mut new)?;
        self.read += new.len() as u64;
        for byte in new {
            if byte != b'\n' {
                // Every marker is shorter. A cut line can't be mistaken for one.
                if self.line.len() <= Self::MAX_LINE {
                    self.line.push(byte);
                }
                continue;
            }
            let line = self.line.trim_ascii();
            if line == b"stack-sdk: runtime scope retired" || line.starts_with(b"stack-sdk test:") {
                return Err(io::Error::other(
                    "interactive runtime retired or automated fixture observed",
                ));
            }
            self.scoped |= line == b"stack-sdk: scoped runtime ready";
            self.line.clear();
        }
        Ok(self.scoped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const READY: &[u8] = b"stack-sdk: scoped runtime ready\n";
    const RETIRED: &[u8] = b"stack-sdk: runtime scope retired\n";

    fn append(trace: &Path, bytes: &[u8]) {
        fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(trace)
            .unwrap()
            .write_all(bytes)
            .unwrap();
    }

    #[test]
    fn scope_observation_is_not_a_qualification_or_retirement_marker() {
        let dir = tempfile::tempdir().unwrap();
        let trace = dir.path().join("trace.log");
        let mut signal = ScopeSignal::new(trace.clone());
        assert!(!signal.poll().unwrap());
        append(&trace, b"standalone: native callbacks installed\n");
        assert!(!signal.poll().unwrap());
        append(&trace, READY);
        assert!(signal.poll().unwrap());
        append(&trace, RETIRED);
        assert!(signal.poll().is_err());

        let test = dir.path().join("test.log");
        append(&test, b"stack-sdk test: live group\n");
        assert!(ScopeSignal::new(test).poll().is_err());
    }

    #[test]
    fn a_long_session_outgrows_the_startup_limit_and_still_reports_retirement() {
        let dir = tempfile::tempdir().unwrap();
        let trace = dir.path().join("trace.log");
        let mut signal = ScopeSignal::new(trace.clone());
        append(&trace, READY);
        assert!(signal.poll().unwrap());
        // About 10,000 tab clicks, up to where the adapter stops writing.
        let clicks = b"press\nsnapshot: accepted\npress: captured\n".repeat(250);
        while fs::metadata(&trace).unwrap().len() < 1024 * 1024 {
            append(&trace, &clicks);
            assert!(signal.poll().unwrap());
        }
        assert!(read_trace(&trace).is_err());
        append(&trace, RETIRED);
        assert!(signal.poll().is_err());
    }

    #[test]
    fn markers_survive_partial_writes_and_a_shortened_trace_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let trace = dir.path().join("trace.log");
        let mut signal = ScopeSignal::new(trace.clone());
        append(&trace, &READY[..12]);
        assert!(!signal.poll().unwrap());
        append(&trace, &READY[12..]);
        assert!(signal.poll().unwrap());
        // The end of an overlong line is not a marker of its own.
        append(&trace, &[b'x'; 4096]);
        append(&trace, RETIRED);
        assert!(signal.poll().unwrap());
        fs::write(&trace, b"press\n").unwrap();
        assert!(signal.poll().is_err());
    }
}
