//! Opt-in, bounded diagnostics owned by the manager.
use super::{
    recovery::{check_ancestors, checked_root, redirected},
    Package,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

const FILE: &str = "crash-log.json";
const MAX_EVENTS: usize = 64;
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Operation {
    Enable,
    Disable,
    Recover,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Failure {
    RuntimeUnavailable,
    UnsupportedBuild,
    CloseBrave,
    StartFailed,
    StopTimeout,
    ReopenFailed,
    RestartIncomplete,
    Recovery,
    Other,
}

impl From<&str> for Failure {
    fn from(key: &str) -> Self {
        match key {
            "native.runtimeUnavailable" => Self::RuntimeUnavailable,
            "native.unsupportedBuild" => Self::UnsupportedBuild,
            "native.closeBrave" => Self::CloseBrave,
            "native.startFailed" => Self::StartFailed,
            "native.stopTimeout" => Self::StopTimeout,
            "native.reopenFailed" => Self::ReopenFailed,
            "native.restartIncomplete" => Self::RestartIncomplete,
            "native.recovery" => Self::Recovery,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(
    tag = "event",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Event {
    LoggingEnabled,
    ManagerStarted {
        recovery_pending: bool,
    },
    UpdateStaged {
        brave_build: Option<[u32; 4]>,
        runtime_revision: u32,
    },
    OperationRequested {
        operation: Operation,
    },
    OperationCompleted {
        operation: Operation,
    },
    OperationFailed {
        operation: Operation,
        reason: Failure,
    },
    RuntimeSelected {
        brave_build: Option<[u32; 4]>,
        runtime_revision: u32,
    },
    ControllerStarted,
    ControllerLaunchFailed {
        os_error: Option<i32>,
    },
    ScopeReady,
    StopRequested,
    ControllerWaitFailed {
        os_error: Option<i32>,
    },
    ControllerExited {
        exit_code: Option<u32>,
        scope_observed: bool,
        stop_requested: bool,
        restoration_confirmed: bool,
        recovery_required: bool,
    },
    BrowserClosed,
    BrowserCrashed,
}

impl Event {
    pub(super) fn failed(operation: Operation, reason: &str) -> Self {
        Self::OperationFailed {
            operation,
            reason: reason.into(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Entry {
    unix_seconds: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) package: Option<Package>,
    detail: Event,
}

fn package_is_valid(package: &Package) -> bool {
    !package.id.is_empty()
        && package.id.len() <= 128
        && package
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-_".contains(&b))
        && package.version.len() <= 128
        && semver::Version::parse(&package.version).is_ok()
}

pub(crate) fn build_number(value: &str) -> Option<[u32; 4]> {
    let mut parts = value.split('.');
    let build = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(build)
}

pub(super) fn enabled(root: &Path) -> bool {
    root.is_absolute()
        && fs::symlink_metadata(root.join(FILE))
            .is_ok_and(|meta| meta.is_file() && !redirected(&meta))
}

pub(super) fn set_enabled(root: &Path, on: bool) -> io::Result<()> {
    checked_root(root)?;
    let path = root.join(FILE);
    if !on {
        return match fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    }
    if enabled(root) {
        return Ok(());
    }
    let mut file = NamedTempFile::new_in(root)?;
    file.write_all(b"[]")?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}

fn open_unfollowed(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_FLAG_OPEN_REPARSE_POINT or O_NOFOLLOW: a link is never followed.
    let flag = if cfg!(windows) {
        0x0020_0000
    } else {
        0o400_000
    };
    OpenOptions::new().read(true).custom_flags(flag).open(path)
}

fn open_log(root: &Path) -> io::Result<File> {
    check_ancestors(root)?;
    let file = open_unfollowed(&root.join(FILE))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || redirected(&metadata) || metadata.len() > MAX_BYTES {
        return Err(io::Error::other("invalid crash log"));
    }
    Ok(file)
}

pub(super) fn entries(root: &Path) -> io::Result<Vec<Entry>> {
    let file = open_log(root)?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("crash log exceeds bound"));
    }
    let entries: Vec<Entry> = serde_json::from_slice(&bytes)?;
    if entries.len() > MAX_EVENTS
        || entries
            .iter()
            .any(|entry| entry.package.as_ref().is_some_and(|p| !package_is_valid(p)))
    {
        return Err(io::Error::other("invalid crash log entries"));
    }
    Ok(entries)
}

/// Only the manager holding the preview-store writer lock may change this file.
pub(super) fn record(root: &Path, package: Option<&Package>, event: Event) -> io::Result<()> {
    if !enabled(root) {
        return Ok(());
    }
    if package.is_some_and(|p| !package_is_valid(p)) {
        return Err(io::Error::other("invalid crash log package"));
    }
    let mut history = entries(root)?;
    if history.len() == MAX_EVENTS {
        history.remove(0);
    }
    let unix_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    history.push(Entry {
        unix_seconds,
        package: package.cloned(),
        detail: event,
    });
    let bytes = serde_json::to_vec(&history)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("crash log exceeds bound"));
    }
    let mut replacement = NamedTempFile::new_in(root)?;
    replacement.write_all(&bytes)?;
    replacement.as_file().sync_all()?;
    replacement
        .persist(root.join(FILE))
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests;
