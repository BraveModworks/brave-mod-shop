use super::{Lease, OwnedJob};
use crate::host_state::{checked_directory, checked_regular_file};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) fn validate_fixture(root: &Path, version: &str) -> io::Result<PathBuf> {
    if version.is_empty()
        || version.len() > 32
        || version.split('.').count() != 4
        || !version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(io::Error::other("expected an exact dotted Brave version"));
    }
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
    checked_regular_file(trace).map_err(io::Error::other)?;
    let mut log = Vec::new();
    fs::File::open(trace)?.take(262_145).read_to_end(&mut log)?;
    if log.len() > 262_144 {
        return Err(io::Error::other("preview trace exceeds limit"));
    }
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
