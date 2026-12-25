//! Durable local checkpoint and recovery latch for a trusted host.
//! Atomic replacement protects against interrupted writes, not a same-user
//! attacker able to replace the directory or restore an old backup.
use crate::{Checkpoint, RegistryError, Supervisor, VerifiedRegistry};
use ring::digest;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const MAX_STATE: u64 = 4096;
const STATE_FILE: &str = "state.json";
const LOCK_FILE: &str = "state.lock";

#[derive(Debug)]
pub enum StateError {
    Io(io::Error),
    InvalidState,
    UnsafePath,
    Locked,
    KeyMismatch,
    ClockRollback,
    Registry(RegistryError),
    Poisoned,
}
impl From<io::Error> for StateError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}
impl std::fmt::Display for StateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Host state I/O: {error}"),
            Self::Registry(error) => write!(f, "Registry rejected: {error:?}"),
            other => write!(f, "Host state: {other:?}"),
        }
    }
}
impl std::error::Error for StateError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredCheckpoint {
    sequence: u64,
    payload_sha256: [u8; 32],
}
impl From<Checkpoint> for StoredCheckpoint {
    fn from(value: Checkpoint) -> Self {
        Self {
            sequence: value.sequence,
            payload_sha256: value.payload_sha256,
        }
    }
}
impl From<&StoredCheckpoint> for Checkpoint {
    fn from(value: &StoredCheckpoint) -> Self {
        Self {
            sequence: value.sequence,
            payload_sha256: value.payload_sha256,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    schema_version: u32,
    key_sha256: [u8; 32],
    checkpoint: Option<StoredCheckpoint>,
    last_seen_unix: u64,
    recovery_latched: bool,
}

fn key_digest(key: &[u8; 32]) -> [u8; 32] {
    digest::digest(&digest::SHA256, key)
        .as_ref()
        .try_into()
        .expect("SHA-256 length")
}

#[cfg(windows)]
fn is_redirect_path(path: &Path, meta: &fs::Metadata) -> bool {
    use std::{
        mem::size_of,
        os::windows::{ffi::OsStrExt, fs::MetadataExt},
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{
            CreateFileW, FileAttributeTagInfo, GetFileInformationByHandleEx,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            OPEN_EXISTING,
        },
    };
    const REPARSE_TAG_NAME_SURROGATE: u32 = 0x2000_0000;
    const IO_REPARSE_TAG_APPEXECLINK: u32 = 0x8000_001B;

    if meta.file_type().is_symlink() {
        return true;
    }
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return false;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: NUL-terminated path; zero desired access only queries metadata.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return true;
    }
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: valid handle and initialized output buffer.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileAttributeTagInfo,
            (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    // SAFETY: handle came from CreateFileW and is closed once.
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 {
        return true;
    }
    // Fail closed on unknown zero tags, name-surrogate redirects (symlinks,
    // junctions, mount points, WSL links), and app execution aliases, while
    // allowing non-surrogate Windows filters (OneDrive Cloud Files, Compact OS
    // WOF compression, NTFS deduplication).
    info.ReparseTag == 0
        || (info.ReparseTag & REPARSE_TAG_NAME_SURROGATE) != 0
        || info.ReparseTag == IO_REPARSE_TAG_APPEXECLINK
}

#[cfg(not(windows))]
fn is_redirect_path(_path: &Path, meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Reject redirects in all existing ancestors. The caller must supply a trusted
/// directory not writable by an adversary; this is not race-proof path sandboxing.
pub(crate) fn checked_directory(path: &Path) -> Result<PathBuf, StateError> {
    use std::path::Component;
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(StateError::UnsafePath);
    }
    #[cfg(windows)]
    if !matches!(
        path.components().next(),
        Some(Component::Prefix(p))
            if matches!(
                p.kind(),
                std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
            )
    ) {
        return Err(StateError::UnsafePath);
    }
    for parent in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let meta = fs::symlink_metadata(parent)?;
        if !meta.is_dir() || is_redirect_path(parent, &meta) {
            return Err(StateError::UnsafePath);
        }
    }
    Ok(path.to_path_buf())
}

pub(crate) fn checked_regular_file(path: &Path) -> Result<(), StateError> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || is_redirect_path(path, &meta) {
        return Err(StateError::UnsafePath);
    }
    Ok(())
}

struct HostLock(File);
impl Drop for HostLock {
    fn drop(&mut self) {
        // Release even if another concurrent fork temporarily inherited a
        // duplicate descriptor. Failed acquisition never creates this guard.
        let _ = self.0.unlock();
    }
}

fn lock_file(dir: &Path, initialize: bool) -> Result<HostLock, StateError> {
    let path = dir.join(LOCK_FILE);
    if !initialize {
        checked_regular_file(&path)?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(initialize)
        .open(path)?;
    file.try_lock().map_err(|_| StateError::Locked)?;
    Ok(HostLock(file))
}

fn load(dir: &Path, key: &[u8; 32]) -> Result<Snapshot, StateError> {
    let path = dir.join(STATE_FILE);
    checked_regular_file(&path)?;
    let file = File::open(path)?;
    if file.metadata()?.len() > MAX_STATE {
        return Err(StateError::InvalidState);
    }
    let mut bytes = Vec::new();
    file.take(MAX_STATE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_STATE {
        return Err(StateError::InvalidState);
    }
    let state: Snapshot = serde_json::from_slice(&bytes).map_err(|_| StateError::InvalidState)?;
    if state.schema_version != 1
        || state
            .checkpoint
            .as_ref()
            .is_some_and(|c| c.sequence == 0 || state.last_seen_unix == 0)
    {
        return Err(StateError::InvalidState);
    }
    if state.key_sha256 != key_digest(key) {
        return Err(StateError::KeyMismatch);
    }
    Ok(state)
}

#[cfg(windows)]
fn persist_replace(mut temp: tempfile::NamedTempFile, path: &Path) -> Result<File, StateError> {
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const DELAYS_MS: [u64; 10] = [10, 20, 40, 80, 100, 150, 200, 300, 400, 600];

    let mut result = temp.persist(path);
    for delay in DELAYS_MS {
        let err = match result {
            Ok(file) => return Ok(file),
            Err(err) => err,
        };
        if !matches!(
            err.error.raw_os_error(),
            Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
        ) {
            return Err(err.error.into());
        }
        std::thread::sleep(std::time::Duration::from_millis(delay));
        checked_regular_file(path)?;
        temp = err.file;
        result = temp.persist(path);
    }
    result.map_err(|error| error.error.into())
}

#[cfg(not(windows))]
fn persist_replace(temp: tempfile::NamedTempFile, path: &Path) -> Result<File, StateError> {
    temp.persist(path).map_err(|error| error.error.into())
}

fn write_snapshot(dir: &Path, state: &Snapshot, initial: bool) -> Result<(), StateError> {
    let path = dir.join(STATE_FILE);
    if !initial {
        checked_regular_file(&path)?;
    }
    let bytes = serde_json::to_vec(state).map_err(|_| StateError::InvalidState)?;
    if bytes.len() as u64 > MAX_STATE {
        return Err(StateError::InvalidState);
    }
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    let installed = if initial {
        temp.persist_noclobber(&path).map_err(|error| error.error)?
    } else {
        persist_replace(temp, &path)?
    };
    installed.sync_all()?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}

/// Single writer. A missing or unreadable previously initialized state never
/// silently creates a new trust floor.
pub struct HostStore {
    dir: PathBuf,
    _lock: HostLock,
    key: [u8; 32],
    snapshot: Snapshot,
    poisoned: bool,
}

impl HostStore {
    /// Explicit first-run provisioning only. Directory must not already exist.
    pub fn initialize_new(dir: &Path, key: [u8; 32]) -> Result<Self, StateError> {
        if !dir.is_absolute()
            || dir.file_name().is_none()
            || dir.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir | std::path::Component::CurDir
                )
            })
        {
            return Err(StateError::UnsafePath);
        }
        let parent = dir.parent().ok_or(StateError::UnsafePath)?;
        checked_directory(parent)?;
        fs::create_dir(dir)?;
        let provisioned = (|| -> Result<Self, StateError> {
            let dir = checked_directory(dir)?;
            let lock = lock_file(&dir, true)?;
            let snapshot = Snapshot {
                schema_version: 1,
                key_sha256: key_digest(&key),
                checkpoint: None,
                last_seen_unix: 0,
                recovery_latched: false,
            };
            write_snapshot(&dir, &snapshot, true)?;
            Ok(Self {
                dir,
                _lock: lock,
                key,
                snapshot,
                poisoned: false,
            })
        })();
        if provisioned.is_err() {
            // Only clean up the directory and lock we just created on a failed
            // first-run provisioning; never remove pre-existing state.
            let _ = fs::remove_file(dir.join(LOCK_FILE));
            let _ = fs::remove_dir(dir);
        }
        provisioned
    }

    pub fn open_existing(dir: &Path, key: [u8; 32]) -> Result<Self, StateError> {
        let dir = checked_directory(dir)?;
        let lock = lock_file(&dir, false)?;
        let snapshot = load(&dir, &key)?;
        Ok(Self {
            dir,
            _lock: lock,
            key,
            snapshot,
            poisoned: false,
        })
    }

    fn healthy(&self) -> Result<(), StateError> {
        if self.poisoned {
            Err(StateError::Poisoned)
        } else {
            Ok(())
        }
    }

    fn commit(&mut self, next: Snapshot) -> Result<(), StateError> {
        self.healthy()?;
        if let Err(error) = write_snapshot(&self.dir, &next, false) {
            self.poisoned = true;
            return Err(error);
        }
        self.snapshot = next;
        Ok(())
    }

    pub fn checkpoint(&self) -> Result<Option<Checkpoint>, StateError> {
        self.healthy()?;
        Ok(self.snapshot.checkpoint.as_ref().map(Checkpoint::from))
    }

    pub fn recovery_latched(&self) -> bool {
        self.poisoned || self.snapshot.recovery_latched
    }

    pub fn clock_floor(&self) -> Result<u64, StateError> {
        self.healthy()?;
        Ok(self.snapshot.last_seen_unix)
    }

    /// Restore only the in-memory simulation. No registry or adapter is
    /// implicitly loaded, and no native process can be started by this model.
    pub fn restore_supervisor(&self) -> Result<Supervisor, StateError> {
        Ok(Supervisor::new(
            self.key,
            self.checkpoint()?,
            self.recovery_latched(),
        ))
    }

    /// Advance the observed clock floor on explicit lifecycle transitions.
    /// Never write on an equal timestamp. This is not a trusted time source.
    pub(crate) fn observe_time(&mut self, now: u64) -> Result<(), StateError> {
        self.healthy()?;
        if now == 0 || now < self.snapshot.last_seen_unix {
            return Err(StateError::ClockRollback);
        }
        if now == self.snapshot.last_seen_unix {
            return Ok(());
        }
        let mut next = self.snapshot.clone();
        next.last_seen_unix = now;
        self.commit(next)
    }

    /// Record the monotonic wall-clock floor on accepted metadata. Host must
    /// supply a trustworthy clock; this does not make system time trustworthy.
    pub fn accept_registry(
        &mut self,
        payload: &[u8],
        signature: &[u8],
        now: u64,
    ) -> Result<VerifiedRegistry, StateError> {
        self.healthy()?;
        if now == 0 || now < self.snapshot.last_seen_unix {
            return Err(StateError::ClockRollback);
        }
        let registry =
            VerifiedRegistry::verify(payload, signature, &self.key, now, self.checkpoint()?)
                .map_err(StateError::Registry)?;
        let mut next = self.snapshot.clone();
        next.checkpoint = Some(registry.checkpoint().into());
        next.last_seen_unix = now;
        self.commit(next)?;
        Ok(registry)
    }

    /// Write before any future native process start. Survives host termination.
    pub fn arm_recovery(&mut self) -> Result<(), StateError> {
        let mut next = self.snapshot.clone();
        next.recovery_latched = true;
        self.commit(next)
    }

    /// An explicit trusted host decision after confirming no owned modified
    /// processes remain. Not callable from guest code; no native launcher exists.
    pub fn acknowledge_stopped_recovery(&mut self) -> Result<(), StateError> {
        let mut next = self.snapshot.clone();
        next.recovery_latched = false;
        self.commit(next)
    }
}

#[cfg(all(test, unix))]
mod lock_tests {
    use super::*;

    #[test]
    fn explicit_release_unlocks_even_with_a_duplicated_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        let owner = lock_file(dir.path(), true).unwrap();
        let duplicate = owner.0.try_clone().unwrap();
        assert!(matches!(
            lock_file(dir.path(), false),
            Err(StateError::Locked)
        ));
        drop(owner);
        let next = lock_file(dir.path(), false).unwrap();
        assert!(matches!(
            lock_file(dir.path(), false),
            Err(StateError::Locked)
        ));
        drop(duplicate);
        drop(next);
        assert!(lock_file(dir.path(), false).is_ok());
    }
}
