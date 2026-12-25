use std::{
    fs,
    io::{self, Read},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

const REPARSE: u32 = 0x400;

/// The session directory named by the recovery marker.
pub(super) fn pending_session(root: &Path) -> Option<PathBuf> {
    let name = bounded_text(&root.join("pending"), 128).ok()?;
    is_session_name(&name).then(|| root.join(name))
}

/// `session-<pid>-<stamp>`. Nothing else in the runtime directory matches.
pub(super) fn is_session_name(name: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    name.strip_prefix("session-")
        .and_then(|suffix| suffix.split_once('-'))
        .is_some_and(|(pid, stamp)| digits(pid) && digits(stamp))
}

// A successful authenticated Stop remains observable even if the
// manager closed before it could reap the controller.
pub(super) fn completed_previous(root: &Path) -> bool {
    pending_session(root).is_some_and(|session| {
        check_ancestors(&session).is_ok()
            && bounded_text(&session.join("runtime-complete"), 128)
                .is_ok_and(|text| text == "authenticated-stock-restoration-v1")
    })
}

// Explicit recovery is permitted only after the caller has verified the
// browser and workers are closed and validated the root. Missing pending
// state is not automatic proof of restoration, but may be acknowledged.
pub(super) fn remove_acknowledged_pending(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub(in crate::regular_runtime) fn bounded_text(path: &Path, max: u64) -> io::Result<String> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.file_attributes() & REPARSE != 0 || meta.len() > max {
        return Err(io::Error::other("invalid runtime state marker"));
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(max + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > max {
        return Err(io::Error::other("runtime marker exceeds bound"));
    }
    Ok(text)
}

pub(in crate::regular_runtime) fn checked_root(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(io::Error::other("relative runtime directory"));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing runtime parent"))?;
    check_ancestors(parent)?;
    match fs::create_dir(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    check_ancestors(path)
}

pub(in crate::regular_runtime) fn check_ancestors(path: &Path) -> io::Result<()> {
    for part in path.ancestors().filter(|part| !part.as_os_str().is_empty()) {
        let meta = fs::symlink_metadata(part)?;
        if !meta.is_dir() || meta.file_attributes() & REPARSE != 0 {
            return Err(io::Error::other("redirected runtime directory"));
        }
    }
    Ok(())
}
