//! One manager window per session. A second start asks the first to come
//! forward and ends; the stores' own locks still guard every write.
use std::{
    env, fs,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
};
use tauri::{AppHandle, Manager};

/// Held for the life of the process, or until an update hands over.
static OWNER: Mutex<Option<fs::File>> = Mutex::new(None);

pub(crate) enum Claim {
    First(Option<UnixListener>),
    Running,
}

/// The session's private runtime folder. Without one there is no safe shared
/// place to meet, so every start opens a window.
pub(crate) fn claim(identifier: &str) -> Claim {
    let folder = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute() && folder.is_dir());
    let Some(folder) = folder else {
        return Claim::First(None);
    };
    match claim_in(&folder, identifier) {
        Some((lock, listener)) => {
            *OWNER.lock().unwrap_or_else(|e| e.into_inner()) = lock;
            Claim::First(listener)
        }
        None => Claim::Running,
    }
}

/// `None` only when another process holds the lock. A folder that can't hold
/// one never keeps the manager from starting.
fn claim_in(folder: &Path, identifier: &str) -> Option<(Option<fs::File>, Option<UnixListener>)> {
    let socket = folder.join(format!("{identifier}.sock"));
    let Ok(lock) = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(format!("{identifier}.lock")))
    else {
        return Some((None, None));
    };
    if matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)) {
        // Connecting is the whole message: show your window.
        let _ = UnixStream::connect(&socket);
        return None;
    }
    // Only the lock's owner gets here, so a socket left by a crash is stale.
    let _ = fs::remove_file(&socket);
    Some((Some(lock), UnixListener::bind(&socket).ok()))
}

pub(crate) fn listen(app: AppHandle, listener: UnixListener) {
    thread::spawn(move || {
        while listener.accept().is_ok() {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
    });
}

/// Lets the next version start while this process ends.
pub(crate) fn release() {
    OWNER.lock().unwrap_or_else(|e| e.into_inner()).take();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_reaches_the_first_and_a_crash_leaves_no_block() {
        let root = crate::tests::scratch("instance");
        let (lock, listener) = claim_in(&root, "org.example").unwrap();
        let listener = listener.unwrap();
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err());
        assert!(claim_in(&root, "org.example").is_none());
        assert!(listener.accept().is_ok());
        assert!(claim_in(&root, "org.example.preview").is_some());
        // The process ended; its lock went with it and its socket stayed.
        drop((lock, listener));
        assert!(root.join("org.example.sock").exists());
        assert!(claim_in(&root, "org.example").unwrap().1.is_some());
        assert!(claim_in(&root.join("missing"), "org.example").is_some());
        fs::remove_dir_all(root).unwrap();
    }
}
