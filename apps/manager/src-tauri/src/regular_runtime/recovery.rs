use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

/// A link or, on Windows, any other reparse point.
pub(super) fn redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

/// The session directory named by the recovery marker.
pub(super) fn pending_session(root: &Path) -> Option<PathBuf> {
    let name = bounded_text(&root.join("pending"), 128).ok()?;
    is_session_name(&name).then(|| root.join(name))
}

/// `session-<pid>-<stamp>`. Nothing else in the runtime directory matches.
pub(super) fn is_session_name(name: &str) -> bool {
    session_stamp(name).is_some()
}

fn session_stamp(name: &str) -> Option<u128> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let (pid, stamp) = name.strip_prefix("session-")?.split_once('-')?;
    (digits(pid) && digits(stamp)).then(|| stamp.parse().ok())?
}

const EXPIRED: &str = "expired-";
/// Enough to look into a problem that was noticed a few sessions later.
const KEPT_SESSIONS: usize = 3;

/// Remove old sessions, each of which holds its own copy of the runtime.
/// The recovery marker's session and the newest few always stay.
pub(super) fn prune_sessions(root: &Path) -> io::Result<()> {
    check_ancestors(root)?;
    let marker = root.join("pending");
    let pending = pending_session(root);
    if pending.is_none() && fs::symlink_metadata(&marker).is_ok() {
        return Err(io::Error::other("unreadable recovery marker"));
    }
    let mut sessions = Vec::new();
    for entry in fs::read_dir(root)?.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        if name.strip_prefix(EXPIRED).is_some_and(is_session_name) {
            // Left over from an earlier removal that was interrupted.
            let _ = fs::remove_dir_all(entry.path());
        } else if let Some(stamp) = session_stamp(name) {
            sessions.push((stamp, entry.path()));
        }
    }
    sessions.sort_unstable_by(|a, b| b.cmp(a));
    for (_, session) in sessions.into_iter().skip(KEPT_SESSIONS) {
        let Some(name) = session.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if pending.as_ref() == Some(&session) {
            continue;
        }
        // Windows refuses to rename a folder whose files are in use, so a
        // session that is somehow still running keeps all of its files.
        let expired = root.join(format!("{EXPIRED}{name}"));
        if fs::rename(&session, &expired).is_ok() {
            let _ = fs::remove_dir_all(expired);
        }
    }
    Ok(())
}

/// Written into the session directory once stock behavior is confirmed.
pub(super) const COMPLETE: &str = "runtime-complete";
pub(super) const RESTORED: &str = "authenticated-stock-restoration-v1";

// A successful authenticated Stop remains observable even if the
// manager closed before it could reap the controller.
pub(super) fn completed_previous(root: &Path) -> bool {
    pending_session(root).is_some_and(|session| {
        check_ancestors(&session).is_ok()
            && bounded_text(&session.join(COMPLETE), 128).is_ok_and(|text| text == RESTORED)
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

pub(super) fn bounded_text(path: &Path, max: u64) -> io::Result<String> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || redirected(&meta) || meta.len() > max {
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

pub(super) fn checked_root(path: &Path) -> io::Result<()> {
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

pub(super) fn check_ancestors(path: &Path) -> io::Result<()> {
    for part in path.ancestors().filter(|part| !part.as_os_str().is_empty()) {
        let meta = fs::symlink_metadata(part)?;
        if !meta.is_dir() || redirected(&meta) {
            return Err(io::Error::other("redirected runtime directory"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(root: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn only_old_finished_sessions_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in [
            "session-9-1",
            "session-8-2",
            "session-7-3",
            "session-6-10",
            "session-5-11",
            "session-4-12",
            "expired-session-1-0",
            "updates",
            "session-notes",
        ] {
            fs::create_dir_all(root.join(name).join("host")).unwrap();
            fs::write(root.join(name).join("host").join("adapter.dll"), b"MZ").unwrap();
        }
        fs::write(root.join("measured-build.json"), b"{}").unwrap();
        fs::write(root.join("session-1-1"), b"not a folder").unwrap();
        fs::write(root.join("pending"), "session-9-1").unwrap();
        // Windows keeps a file that a program still uses.
        #[cfg(windows)]
        let in_use =
            std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 1)
                .open(root.join("session-8-2").join("host").join("adapter.dll"))
                .unwrap();

        prune_sessions(root).unwrap();
        let mut expected = vec![
            "measured-build.json",
            "pending",
            "session-1-1",
            "session-4-12",
            "session-5-11",
            "session-6-10",
            "session-9-1",
            "session-notes",
            "updates",
        ];
        // Wine may rename a folder with open files. Windows never does.
        let left: Vec<_> = names(root)
            .into_iter()
            .filter(|name| cfg!(not(windows)) || !name.ends_with("session-8-2"))
            .collect();
        assert_eq!(left, expected);
        #[cfg(windows)]
        drop(in_use);

        // A marker that can't be read may name any of them.
        fs::write(root.join("pending"), "somewhere else").unwrap();
        fs::create_dir(root.join("session-3-4")).unwrap();
        assert!(prune_sessions(root).is_err());
        assert!(root.join("session-3-4").is_dir());

        fs::remove_file(root.join("pending")).unwrap();
        prune_sessions(root).unwrap();
        expected.retain(|name| !["pending", "session-9-1"].contains(name));
        assert_eq!(names(root), expected);
    }
}
