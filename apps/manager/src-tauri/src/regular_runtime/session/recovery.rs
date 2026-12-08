use std::{
    fs,
    io::{self, Read},
    os::windows::fs::MetadataExt,
    path::Path,
};

const REPARSE: u32 = 0x400;

// A successful authenticated Stop remains observable even if the
// manager closed before it could reap the controller.
pub(super) fn completed_previous(root: &Path) -> bool {
    let Ok(name) = bounded_text(&root.join("pending"), 128) else {
        return false;
    };
    let Some(suffix) = name.strip_prefix("session-") else {
        return false;
    };
    let Some((pid, stamp)) = suffix.split_once('-') else {
        return false;
    };
    if pid.is_empty()
        || stamp.is_empty()
        || !pid.bytes().all(|b| b.is_ascii_digit())
        || !stamp.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    let session = root.join(name);
    check_ancestors(&session).is_ok()
        && bounded_text(&session.join("runtime-complete"), 128)
            .is_ok_and(|text| text == "authenticated-stock-restoration-v1")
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

fn bounded_text(path: &Path, max: u64) -> io::Result<String> {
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
