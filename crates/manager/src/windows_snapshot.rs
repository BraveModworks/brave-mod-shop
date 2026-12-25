use crate::{fail, regular_directory, regular_file, Result};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::Path,
    thread,
    time::Duration,
};

const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;
const RETRY_DELAYS_MS: [u64; 10] = [10, 20, 40, 80, 100, 150, 200, 300, 400, 600];

fn is_transient_sharing_error(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
    )
}

pub(super) fn finish_replace(
    root: &Path,
    staged: &Path,
    target: &Path,
    mut result: io::Result<()>,
) -> Result<()> {
    // A Windows reader that omits delete sharing can block an atomic rename
    // with either code. Retry with up to 1.9 seconds of scheduled backoff.
    for delay in RETRY_DELAYS_MS {
        if !result
            .as_ref()
            .err()
            .is_some_and(is_transient_sharing_error)
        {
            break;
        }
        thread::sleep(Duration::from_millis(delay));
        regular_directory(root)?;
        regular_file(staged)?;
        regular_file(target)?;
        result = fs::rename(staged, target);
    }
    result.map_err(|_| fail("cannot commit store snapshot"))
}

pub(super) fn open_for_sync(path: &Path) -> io::Result<File> {
    let mut result = OpenOptions::new().read(true).write(true).open(path);
    for delay in RETRY_DELAYS_MS {
        if !result
            .as_ref()
            .err()
            .is_some_and(is_transient_sharing_error)
        {
            break;
        }
        thread::sleep(Duration::from_millis(delay));
        result = OpenOptions::new().read(true).write(true).open(path);
    }
    result
}

pub(super) fn remove_file_with_retry(path: &Path) -> io::Result<()> {
    let mut result = fs::remove_file(path);
    for delay in RETRY_DELAYS_MS {
        if !result
            .as_ref()
            .err()
            .is_some_and(is_transient_sharing_error)
        {
            break;
        }
        thread::sleep(Duration::from_millis(delay));
        result = fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{stage_file, PreviewManager};
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};

    fn reader_without_delete_sharing(path: &Path) -> fs::File {
        const FILE_SHARE_READ_WRITE: u32 = 1 | 2;
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ_WRITE)
            .open(path)
            .unwrap()
    }

    #[test]
    fn retries_atomic_rename_after_temporary_sharing_failure() {
        for (lock_target, hold_ms) in [(true, 550), (false, 50)] {
            let directory = tempfile::tempdir().unwrap();
            let target = directory.path().join("state.json");
            fs::write(&target, b"old snapshot").unwrap();
            let staged = stage_file(directory.path(), b"new snapshot").unwrap();
            let reader =
                reader_without_delete_sharing(if lock_target { &target } else { &staged.0 });
            let error = fs::rename(&staged.0, &target).unwrap_err();
            assert!(matches!(
                error.raw_os_error(),
                Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
            ));
            assert_eq!(fs::read(&target).unwrap(), b"old snapshot");
            assert_eq!(fs::read(&staged.0).unwrap(), b"new snapshot");

            let release = thread::spawn(move || {
                thread::sleep(Duration::from_millis(hold_ms));
                drop(reader);
            });
            let result = finish_replace(directory.path(), &staged.0, &target, Err(error));
            release.join().unwrap();
            result.unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"new snapshot");
            assert!(!staged.0.exists());
        }
    }

    #[test]
    fn persistent_sharing_failure_preserves_snapshot_and_faults_writer() {
        let directory = tempfile::tempdir().unwrap();
        let mut manager = PreviewManager::initialize(directory.path()).unwrap();
        let target = directory.path().join("state.json");
        let original = fs::read(&target).unwrap();
        let revision = manager.revision();
        let reader = reader_without_delete_sharing(&target);

        assert_eq!(
            manager.set_safe_mode(true).unwrap_err().to_string(),
            "cannot commit store snapshot"
        );
        assert_eq!(fs::read(&target).unwrap(), original);
        assert!(manager.safe_mode());
        assert_eq!(manager.revision(), revision);
        assert!(fs::read_dir(directory.path()).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".pending-")));

        drop(reader);
        drop(manager);
        let reopened = PreviewManager::open(directory.path()).unwrap();
        assert!(!reopened.safe_mode());
        assert_eq!(reopened.revision(), revision);
    }
}
