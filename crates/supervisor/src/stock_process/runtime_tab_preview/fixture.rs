use super::{Lease, OwnedJob};
use crate::host_state::{checked_directory, checked_regular_file};
use std::{
    fs,
    io::{self, Read},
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

pub(super) fn interactive_signal(trace: &Path) -> io::Result<bool> {
    if !trace.try_exists()? {
        return Ok(false);
    }
    let log = read_trace(trace)?;
    let mut scoped = false;
    for line in log.split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii) {
        if line == b"stack-sdk: scoped runtime ready" {
            scoped = true;
        }
        if line == b"stack-sdk: runtime scope retired" || line.starts_with(b"stack-sdk test:") {
            return Err(io::Error::other(
                "interactive runtime retired or automated fixture observed",
            ));
        }
    }
    Ok(scoped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_observation_is_not_a_qualification_or_retirement_marker() {
        let dir = tempfile::tempdir().unwrap();
        let trace = dir.path().join("trace.log");
        assert!(!interactive_signal(&trace).unwrap());
        fs::write(&trace, b"standalone: native callbacks installed\n").unwrap();
        assert!(!interactive_signal(&trace).unwrap());
        fs::write(&trace, b"stack-sdk: scoped runtime ready\n").unwrap();
        assert!(interactive_signal(&trace).unwrap());
        fs::write(
            &trace,
            b"stack-sdk: scoped runtime ready\nstack-sdk: runtime scope retired\n",
        )
        .unwrap();
        assert!(interactive_signal(&trace).is_err());
        fs::write(&trace, b"stack-sdk test: live group\n").unwrap();
        assert!(interactive_signal(&trace).is_err());
    }
}
