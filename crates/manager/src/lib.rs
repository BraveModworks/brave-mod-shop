//! Local developer-preview store. Neither cached bytes nor mock consent are
//! production package trust, installation authority, or native activation.
#![forbid(unsafe_code)]

pub use grouped_configuration::GroupedPreviewSettings;
mod exact_preview;
pub use exact_preview::{supports_native_tab_policy, ExactTabPreview};
mod grouped_configuration;
mod image_settings;
pub mod preferences;
mod preview_configuration;
mod profile_registry;
mod profile_settings;
use profile_registry::ProfileId;
pub use profile_registry::{ProfileContext, ProfileKey};
pub use profile_settings::ProfileSettings;
pub mod project_registry;
pub mod trust_cache;
#[cfg(windows)]
mod windows_snapshot;

use bms_sdk::{verify_package, Layout, MockHost, SettingValue, ValidatedMod};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const MIGRATION_REQUIRED: &str = "legacy preview store requires explicit migration";
const MAX_BUNDLE: usize = 512 * 1024;
const MAX_STATE: usize = 256 * 1024;
const MAX_LEGACY_STATE: usize = 128 * 1024;
const MAX_ENTRIES: usize = 128;
const MAX_FLOORS: usize = 256;
const MAX_OBJECTS: usize = 512;
const MAX_OVERRIDES: usize = 256;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagerError(&'static str);

impl fmt::Display for ManagerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for ManagerError {}

impl ManagerError {
    pub fn requires_migration(&self) -> bool {
        self.0 == MIGRATION_REQUIRED
    }
}

type Result<T> = std::result::Result<T, ManagerError>;
fn fail(message: &'static str) -> ManagerError {
    ManagerError(message)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewEntry {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    schema_version: u32,
    revision: u64,
    safe_mode: bool,
    entries: Vec<PreviewEntry>,
    // Local preview history only: these are not authenticated install floors.
    floors: Vec<PreviewEntry>,
    overrides: Vec<SavedSetting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    grouped_overrides: Vec<grouped_configuration::SavedFormSetting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    profiles: Vec<profile_registry::ProfileBinding>,
}

// Only schema-supported scalar values; no arbitrary strings, paths, tokens,
// credentials, browser content or package-controlled storage namespaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum SavedValue {
    Boolean(bool),
    Integer(i32),
}

impl From<SettingValue> for SavedValue {
    fn from(value: SettingValue) -> Self {
        match value {
            SettingValue::Boolean(v) => Self::Boolean(v),
            SettingValue::Integer(v) => Self::Integer(v),
        }
    }
}

impl From<SavedValue> for SettingValue {
    fn from(value: SavedValue) -> Self {
        match value {
            SavedValue::Boolean(v) => Self::Boolean(v),
            SavedValue::Integer(v) => Self::Integer(v),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedSetting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<ProfileId>,
    id: String,
    sha256: String,
    key: String,
    value: SavedValue,
}

impl SavedSetting {
    fn identity(&self) -> (Option<ProfileId>, &str, &str) {
        (self.profile, &self.id, &self.key)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyState {
    schema_version: u32,
    revision: u64,
    safe_mode: bool,
    entries: Vec<PreviewEntry>,
}

// The exact schema-2 field order is needed to verify its original checksum.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyStateV2 {
    schema_version: u32,
    revision: u64,
    safe_mode: bool,
    entries: Vec<PreviewEntry>,
    floors: Vec<PreviewEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot<T> {
    state: T,
    sha256: String,
}

/// Reviewable, store-bound plan for deleting only verified orphan bundles.
/// Pending files are preserved; no caller-supplied file paths are accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupPlan {
    root: PathBuf,
    revision: u64,
    state_digest: String,
    objects: Vec<PreviewEntry>,
    images: Vec<image_settings::ImageObject>,
    retained_pending: usize,
}

impl CleanupPlan {
    pub fn objects(&self) -> &[PreviewEntry] {
        &self.objects
    }

    pub fn candidate_bytes(&self) -> u64 {
        self.objects.iter().map(|entry| entry.size).sum::<u64>()
            + self.images.iter().map(|image| image.size).sum::<u64>()
    }

    pub fn unused_image_count(&self) -> usize {
        self.images.len()
    }

    pub fn retained_pending_files(&self) -> usize {
        self.retained_pending
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanupReport {
    pub removed_objects: usize,
    pub removed_images: usize,
    /// Logical file bytes removed, not a guarantee of physical disk savings.
    pub removed_bytes: u64,
    /// False on a partial deletion or directory flush failure. Replan before retry.
    pub complete: bool,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_setting_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 48
        && key.as_bytes()[0].is_ascii_lowercase()
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !key.ends_with('-')
        && !key.contains("--")
}

#[cfg(windows)]
fn is_link(info: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    info.file_type().is_symlink() || info.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_link(info: &Metadata) -> bool {
    info.file_type().is_symlink()
}

fn regular_directory(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        return Err(fail("expected an absolute host-selected store directory"));
    }
    for part in path.ancestors() {
        let info = fs::symlink_metadata(part).map_err(|_| fail("store directory unavailable"))?;
        if !info.is_dir() || is_link(&info) {
            return Err(fail(
                "store directory must not traverse links or reparse points",
            ));
        }
    }
    Ok(())
}

fn regular_file(path: &Path) -> Result<Metadata> {
    let info = fs::symlink_metadata(path).map_err(|_| fail("store file unavailable"))?;
    if !info.is_file() || is_link(&info) {
        return Err(fail("store file must be a regular file"));
    }
    Ok(info)
}

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let info = regular_file(path)?;
    if info.len() > limit as u64 {
        return Err(fail("store file exceeds size bound"));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| fail("cannot read store file"))?;
    if bytes.len() > limit {
        return Err(fail("store file exceeds size bound"));
    }
    Ok(bytes)
}

struct PendingFile(PathBuf);
impl Drop for PendingFile {
    fn drop(&mut self) {
        // This exact path was created exclusively by this process.
        #[cfg(windows)]
        let _ = windows_snapshot::remove_file_with_retry(&self.0);
        #[cfg(not(windows))]
        let _ = fs::remove_file(&self.0);
    }
}

fn stage_file(directory: &Path, bytes: &[u8]) -> Result<PendingFile> {
    regular_directory(directory)?;
    for _ in 0..32 {
        let path = directory.join(format!(
            ".pending-{}-{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let pending = PendingFile(path);
                file.write_all(bytes)
                    .and_then(|_| file.sync_all())
                    .map_err(|_| fail("cannot flush staged file"))?;
                return Ok(pending);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(fail("cannot create staged file")),
        }
    }
    Err(fail("cannot allocate unique staged file"))
}

fn sync_directory(directory: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(directory)
        .and_then(|file| file.sync_all())
        .map_err(|_| fail("cannot flush store directory"))?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

fn encode_state(state: &State) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(state).map_err(|_| fail("cannot serialize store state"))?;
    let bytes = serde_json::to_vec(&Snapshot {
        state: state.clone(),
        sha256: digest(&payload),
    })
    .map_err(|_| fail("cannot serialize store snapshot"))?;
    if bytes.len() > MAX_STATE {
        return Err(fail("store state exceeds size bound"));
    }
    Ok(bytes)
}

fn write_state(root: &Path, state: &State, initial: bool) -> Result<()> {
    let target = root.join("state.json");
    let bytes = encode_state(state)?;
    let pending = stage_file(root, &bytes)?;
    if initial {
        fs::hard_link(&pending.0, &target).map_err(|_| fail("cannot initialize store state"))?;
    } else {
        regular_file(&target)?;
        // Same-directory rename: a reader sees the previous or new complete
        // snapshot, not a partially written state file.
        let result = fs::rename(&pending.0, &target);
        #[cfg(windows)]
        windows_snapshot::finish_replace(root, &pending.0, &target, result)?;
        #[cfg(not(windows))]
        result.map_err(|_| fail("cannot commit store snapshot"))?;
    }
    sync_directory(root)
}

fn validate_entries(entries: &[PreviewEntry], limit: usize) -> Result<()> {
    if entries.len() > limit || entries.windows(2).any(|pair| pair[0].id >= pair[1].id) {
        return Err(fail("invalid or corrupt store snapshot"));
    }
    for entry in entries {
        if !valid_digest(&entry.sha256) {
            return Err(fail("invalid object digest"));
        }
        let version = Version::parse(&entry.version).map_err(|_| fail("invalid cached version"))?;
        if entry.version.len() > 40
            || !version.pre.is_empty()
            || !version.build.is_empty()
            || version.to_string() != entry.version
            || entry.size == 0
            || entry.size > MAX_BUNDLE as u64
            || entry.id.len() > 128
            || entry.id.split('.').count() < 3
            || !entry.id.split('.').all(|part| {
                !part.is_empty()
                    && part.len() <= 48
                    && part.as_bytes()[0].is_ascii_lowercase()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                    && !part.ends_with('-')
                    && !part.contains("--")
            })
        {
            return Err(fail("invalid cached package identity"));
        }
    }
    Ok(())
}

fn verify_snapshot<T: Serialize>(snapshot: &Snapshot<T>) -> Result<()> {
    let payload = serde_json::to_vec(&snapshot.state).map_err(|_| fail("invalid store state"))?;
    if snapshot.sha256 != digest(&payload) {
        return Err(fail("invalid or corrupt store snapshot"));
    }
    Ok(())
}

fn validate_state(state: &State) -> Result<()> {
    if state.schema_version != 3 || state.revision == 0 {
        return Err(fail("invalid or corrupt store snapshot"));
    }
    validate_entries(&state.entries, MAX_ENTRIES)?;
    validate_entries(&state.floors, MAX_FLOORS)?;
    for entry in &state.entries {
        let floor = state
            .floors
            .binary_search_by(|floor| floor.id.cmp(&entry.id))
            .ok()
            .map(|index| &state.floors[index]);
        if floor != Some(entry) {
            return Err(fail("indexed preview does not match its version floor"));
        }
    }
    if state.overrides.len() > MAX_OVERRIDES
        || state
            .overrides
            .windows(2)
            .any(|pair| pair[0].identity() >= pair[1].identity())
    {
        return Err(fail("invalid or oversized preview settings"));
    }
    for setting in &state.overrides {
        if !valid_setting_key(&setting.key)
            || !state
                .entries
                .iter()
                .any(|entry| entry.id == setting.id && entry.sha256 == setting.sha256)
        {
            return Err(fail("preview setting does not match indexed bundle"));
        }
    }
    profile_registry::validate(state)?;
    grouped_configuration::validate_overrides(state)
}

fn read_state(root: &Path) -> Result<State> {
    let bytes = read_bounded(&root.join("state.json"), MAX_STATE)?;
    match serde_json::from_slice::<Snapshot<State>>(&bytes) {
        Ok(snapshot) => {
            verify_snapshot(&snapshot)?;
            validate_state(&snapshot.state)?;
            Ok(snapshot.state)
        }
        Err(_) => {
            // Explicitly recognize legacy snapshots without rewriting them.
            read_legacy(&bytes, true)?;
            Err(fail(MIGRATION_REQUIRED))
        }
    }
}

fn read_legacy(bytes: &[u8], allow_missing_floors: bool) -> Result<State> {
    if bytes.len() > MAX_LEGACY_STATE {
        return Err(fail("legacy store exceeds size bound"));
    }
    let state = if let Ok(snapshot) = serde_json::from_slice::<Snapshot<LegacyStateV2>>(bytes) {
        verify_snapshot(&snapshot)?;
        if snapshot.state.schema_version != 2 {
            return Err(fail("invalid or corrupt legacy snapshot"));
        }
        let old = snapshot.state;
        State {
            schema_version: 3,
            revision: old.revision,
            safe_mode: old.safe_mode,
            entries: old.entries,
            floors: old.floors,
            overrides: Vec::new(),
            grouped_overrides: Vec::new(),
            profiles: Vec::new(),
        }
    } else {
        let snapshot: Snapshot<LegacyState> = serde_json::from_slice(bytes)
            .map_err(|_| fail("corrupt or unsupported store state"))?;
        verify_snapshot(&snapshot)?;
        if snapshot.state.schema_version != 1 || !allow_missing_floors {
            return Err(fail("invalid or unsupported legacy snapshot"));
        }
        let old = snapshot.state;
        State {
            schema_version: 3,
            revision: old.revision,
            safe_mode: old.safe_mode,
            floors: old.entries.clone(),
            entries: old.entries,
            overrides: Vec::new(),
            grouped_overrides: Vec::new(),
            profiles: Vec::new(),
        }
    };
    validate_state(&state)?;
    Ok(state)
}

// On Unix a forked child can briefly inherit a duplicate descriptor before
// exec closes it. Closing our descriptor alone can leave the flock held.
// Explicitly release only the successfully acquired lock at end of ownership.
struct StoreLock(File);
impl Drop for StoreLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn lock_store(root: &Path, initial: bool) -> Result<StoreLock> {
    let path = root.join("writer.lock");
    if !initial {
        regular_file(&path)?;
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    if initial {
        options.create_new(true);
    }
    let lock = options
        .open(path)
        .map_err(|_| fail("cannot open store lock"))?;
    lock.try_lock()
        .map_err(|_| fail("store already has a writer"))?;
    Ok(StoreLock(lock))
}

fn inspect(bytes: &[u8]) -> Result<(PreviewEntry, ValidatedMod)> {
    if bytes.len() > MAX_BUNDLE {
        return Err(fail("developer bundle exceeds size bound"));
    }
    let package = verify_package(bytes).map_err(|_| fail("invalid developer bundle"))?;
    let entry = PreviewEntry {
        id: package.id().to_owned(),
        version: package.version().to_string(),
        sha256: digest(bytes),
        size: bytes.len() as u64,
    };
    Ok((entry, package))
}

/// A single-writer offline cache. The directory is selected and protected by
/// the trusted host. It never opens browser profiles, extracts arbitrary
/// archives, accepts package-provided paths or executes package content.
pub struct PreviewManager {
    root: PathBuf,
    _lock: StoreLock,
    state: State,
    mock: MockHost,
    active: Option<String>,
    faulted: bool,
}

impl PreviewManager {
    /// Explicit first-use initialization in an existing empty directory.
    /// Opening an existing or damaged store never silently resets it.
    pub fn initialize(root: &Path) -> Result<Self> {
        regular_directory(root)?;
        if fs::read_dir(root)
            .map_err(|_| fail("cannot inspect new store"))?
            .next()
            .is_some()
        {
            return Err(fail("new store must be empty"));
        }
        let lock = lock_store(root, true)?;
        fs::create_dir(root.join("objects")).map_err(|_| fail("cannot create object store"))?;
        let state = State {
            schema_version: 3,
            revision: 1,
            safe_mode: false,
            entries: Vec::new(),
            floors: Vec::new(),
            overrides: Vec::new(),
            grouped_overrides: Vec::new(),
            profiles: Vec::new(),
        };
        write_state(root, &state, true)?;
        Ok(Self::from_state(root, lock, state))
    }

    pub fn open(root: &Path) -> Result<Self> {
        regular_directory(root)?;
        let lock = lock_store(root, false)?;
        regular_directory(&root.join("objects"))?;
        let state = read_state(root)?;
        let manager = Self::from_state(root, lock, state);
        manager.verify_indexed_state()?;
        Ok(manager)
    }

    /// Explicit one-way migration of a valid schema-1 or schema-2 preview store.
    /// Schema 2 retains its exact floors; schema 1 can only recover indexed
    /// entries. Neither legacy schema stored settings. No automatic upgrade.
    pub fn migrate_legacy(root: &Path) -> Result<Self> {
        Self::migrate_legacy_state(root, true)
    }

    /// Explicit migration for stores that require a complete version history.
    /// Only schema 2 recorded the floors of previously removed entries.
    pub fn migrate_legacy_with_history(root: &Path) -> Result<Self> {
        Self::migrate_legacy_state(root, false)
    }

    fn migrate_legacy_state(root: &Path, allow_missing_floors: bool) -> Result<Self> {
        regular_directory(root)?;
        let lock = lock_store(root, false)?;
        regular_directory(&root.join("objects"))?;
        let bytes = read_bounded(&root.join("state.json"), MAX_LEGACY_STATE)?;
        let mut state = read_legacy(&bytes, allow_missing_floors)?;
        state.revision = state
            .revision
            .checked_add(1)
            .ok_or_else(|| fail("store revision exhausted"))?;
        let manager = Self::from_state(root, lock, state);
        for entry in manager.entries() {
            manager.load_object(entry)?;
        }
        write_state(root, &manager.state, false)?;
        Ok(manager)
    }

    fn from_state(root: &Path, lock: StoreLock, state: State) -> Self {
        Self {
            root: root.to_owned(),
            _lock: lock,
            state,
            mock: MockHost::default(),
            active: None,
            faulted: false,
        }
    }

    pub fn entries(&self) -> &[PreviewEntry] {
        &self.state.entries
    }

    /// Last locally accepted preview identity, even when no longer indexed.
    /// This is not authenticated package trust or a production rollback floor.
    pub fn preview_floor(&self, id: &str) -> Option<&PreviewEntry> {
        self.state
            .floors
            .binary_search_by(|floor| floor.id.as_str().cmp(id))
            .ok()
            .map(|index| &self.state.floors[index])
    }

    /// Revalidate the current index, indexed immutable bytes and saved
    /// overrides. Package trust is checked separately by the caller.
    pub fn verify_indexed_state(&self) -> Result<()> {
        self.healthy()?;
        self.verify_current_state()?;
        for entry in self.entries() {
            self.verify_saved_settings(entry)?;
        }
        Ok(())
    }

    pub fn revision(&self) -> u64 {
        self.state.revision
    }

    pub fn safe_mode(&self) -> bool {
        self.state.safe_mode || self.faulted
    }

    pub fn active_preview(&self) -> Option<&str> {
        self.active.as_deref()
    }

    pub fn preview_layout(&self) -> Layout {
        self.mock.layout()
    }

    /// Never authorize a browser or installed community package.
    pub fn activation_authorized(&self) -> bool {
        false
    }

    fn healthy(&self) -> Result<()> {
        if self.faulted {
            return Err(fail("store faulted; reopen and inspect before continuing"));
        }
        Ok(())
    }

    fn verify_current_state(&self) -> Result<()> {
        regular_directory(&self.root)?;
        if read_state(&self.root)? != self.state {
            return Err(fail("store state changed outside the writer"));
        }
        Ok(())
    }

    fn object_path(&self, digest: &str) -> Result<PathBuf> {
        if !valid_digest(digest) {
            return Err(fail("invalid object digest"));
        }
        let directory = self.root.join("objects");
        regular_directory(&directory)?;
        Ok(directory.join(format!("{digest}.bmsdev")))
    }

    fn load_object(&self, entry: &PreviewEntry) -> Result<ValidatedMod> {
        self.read_verified_object(entry).map(|(_, package)| package)
    }

    fn read_verified_object(&self, entry: &PreviewEntry) -> Result<(Vec<u8>, ValidatedMod)> {
        let bytes = read_bounded(&self.object_path(&entry.sha256)?, MAX_BUNDLE)?;
        let (actual, package) = inspect(&bytes)?;
        if &actual != entry {
            return Err(fail("cached developer bundle identity or digest mismatch"));
        }
        Ok((bytes, package))
    }

    fn publish_object(&self, entry: &PreviewEntry, bytes: &[u8]) -> Result<()> {
        let target = self.object_path(&entry.sha256)?;
        match fs::symlink_metadata(&target) {
            Ok(_) => {
                self.load_object(entry)?;
                return Ok(());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(fail("cannot inspect object path")),
        }
        let directory = self.root.join("objects");
        if fs::read_dir(&directory)
            .map_err(|_| fail("cannot inspect object store"))?
            .take(MAX_OBJECTS)
            .count()
            >= MAX_OBJECTS
        {
            return Err(fail(
                "object store limit reached; reviewed cleanup required",
            ));
        }
        let pending = stage_file(&directory, bytes)?;
        match fs::hard_link(&pending.0, &target) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(fail("cannot publish immutable object")),
        }
        self.load_object(entry)?;
        sync_directory(&directory)
    }

    fn commit(&mut self, mut next: State) -> Result<()> {
        self.healthy()?;
        next.revision = self
            .state
            .revision
            .checked_add(1)
            .ok_or_else(|| fail("store revision exhausted"))?;
        validate_state(&next)?;
        // Any mutation stops synthetic activation. It never resumes after a
        // crash, an update, or a failed transaction without explicit consent.
        self.disable_preview();
        if let Err(error) = self
            .verify_current_state()
            .and_then(|()| write_state(&self.root, &next, false))
        {
            self.faulted = true;
            return Err(error);
        }
        self.state = next;
        Ok(())
    }

    /// Import only an unsigned, disabled developer-preview candidate. A newer
    /// version replaces the index entry; old immutable objects remain for
    /// investigation. This never marks a candidate as installed or trusted.
    pub fn import_preview(&mut self, bytes: &[u8]) -> Result<PreviewEntry> {
        self.healthy()?;
        let (entry, _) = inspect(bytes)?;
        let mut next = self.state.clone();
        match next
            .floors
            .binary_search_by(|floor| floor.id.cmp(&entry.id))
        {
            Ok(index) => {
                let floor = &next.floors[index];
                let old_version =
                    Version::parse(&floor.version).map_err(|_| fail("invalid cached version"))?;
                let new_version = Version::parse(&entry.version)
                    .map_err(|_| fail("invalid candidate version"))?;
                if new_version < old_version || (new_version == old_version && floor != &entry) {
                    return Err(fail(
                        "preview downgrade or same-version replacement refused",
                    ));
                }
                next.floors[index] = entry.clone();
            }
            Err(index) => {
                if next.floors.len() >= MAX_FLOORS {
                    return Err(fail("preview version history limit reached"));
                }
                next.floors.insert(index, entry.clone());
            }
        }
        match next.entries.binary_search_by(|old| old.id.cmp(&entry.id)) {
            Ok(index) => {
                let old = &next.entries[index];
                if old == &entry {
                    self.verify_current_state()?;
                    self.configured_mock(old)?;
                    return Ok(entry);
                }
                next.entries[index] = entry.clone();
                // Never transfer settings across an update, even when keys
                // happen to match. The new bundle requires explicit edits.
                next.overrides.retain(|setting| setting.id != entry.id);
                next.grouped_overrides
                    .retain(|setting| setting.id != entry.id);
            }
            Err(index) => {
                if next.entries.len() >= MAX_ENTRIES {
                    return Err(fail("preview entry limit reached"));
                }
                next.entries.insert(index, entry.clone());
            }
        }
        self.publish_object(&entry, bytes)?;
        self.commit(next)?;
        Ok(entry)
    }

    /// Revalidated SDK metadata (name, capabilities, settings) of one indexed
    /// candidate, for display. Read-only; not trust, consent or activation.
    pub fn inspect_preview(&self, id: &str) -> Result<ValidatedMod> {
        self.healthy()?;
        let entry = self
            .entries()
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| fail("preview not found"))?;
        self.load_object(entry)
    }

    /// Remove the same candidate the trusted host showed for confirmation.
    pub fn remove_exact_preview(&mut self, id: &str, consented_sha256: &str) -> Result<()> {
        self.exact_entry(id, consented_sha256)?;
        self.remove_preview(id)
    }

    pub fn remove_preview(&mut self, id: &str) -> Result<()> {
        self.healthy()?;
        let mut next = self.state.clone();
        let index = next
            .entries
            .binary_search_by(|entry| entry.id.as_str().cmp(id))
            .map_err(|_| fail("preview not found"))?;
        next.entries.remove(index);
        next.overrides.retain(|setting| setting.id != id);
        next.grouped_overrides.retain(|setting| setting.id != id);
        // No automatic deletion of immutable objects; orphan objects are not
        // discoverable or usable without an explicit new validated import.
        self.commit(next)
    }

    /// Enumerate only SDK-valid, hash-matching unindexed bundle objects.
    /// An unexpected entry or corruption blocks the entire plan. Interrupted
    /// pending files are retained; this operation does not repair the store.
    pub fn plan_cleanup(&self) -> Result<CleanupPlan> {
        self.verify_indexed_state()?;
        let directory = self.root.join("objects");
        regular_directory(&directory)?;
        let mut objects = Vec::new();
        let mut retained_pending = 0;
        for (index, item) in fs::read_dir(&directory)
            .map_err(|_| fail("cannot inspect object store"))?
            .enumerate()
        {
            // A crash between publishing a hard link and dropping its
            // pending name can leave one extra entry at the normal cap.
            if index > MAX_OBJECTS {
                return Err(fail("object store exceeds bounded cleanup scan"));
            }
            let item = item.map_err(|_| fail("cannot inspect object entry"))?;
            let path = item.path();
            regular_file(&path)?;
            let name = item.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| fail("unexpected object filename"))?;
            if let Some(pending) = name.strip_prefix(".pending-") {
                if pending.split_once('-').is_some_and(|(pid, seq)| {
                    !pid.is_empty()
                        && !seq.is_empty()
                        && pid.bytes().all(|b| b.is_ascii_digit())
                        && seq.bytes().all(|b| b.is_ascii_digit())
                }) {
                    retained_pending += 1;
                    continue;
                }
            }
            let hash = name
                .strip_suffix(".bmsdev")
                .filter(|value| valid_digest(value))
                .ok_or_else(|| fail("unexpected object filename"))?;
            if self.entries().iter().any(|entry| entry.sha256 == hash) {
                continue;
            }
            let (entry, _) = inspect(&read_bounded(&path, MAX_BUNDLE)?)?;
            if entry.sha256 != hash {
                return Err(fail("orphan bundle digest mismatch"));
            }
            objects.push(entry);
        }
        objects.sort_by(|a, b| a.sha256.cmp(&b.sha256));
        let (images, image_pending) = self.plan_image_cleanup()?;
        Ok(CleanupPlan {
            root: self.root.clone(),
            revision: self.state.revision,
            state_digest: digest(&encode_state(&self.state)?),
            objects,
            images,
            retained_pending: retained_pending + image_pending,
        })
    }

    /// Remove only the exact objects from a current reviewed plan while no
    /// preview is active. A stale plan is refused before any deletion. Blob
    /// deletion is retryable, not a multi-file atomic transaction; the index
    /// and version floors are never changed by cleanup.
    pub fn cleanup(&mut self, plan: &CleanupPlan) -> Result<CleanupReport> {
        self.healthy()?;
        if self.active.is_some() {
            return Err(fail("disable preview before cleanup"));
        }
        if &self.plan_cleanup()? != plan {
            return Err(fail("cleanup plan changed; review again"));
        }
        let mut report = CleanupReport {
            removed_objects: 0,
            removed_images: 0,
            removed_bytes: 0,
            complete: false,
        };
        for entry in &plan.objects {
            // Recheck each exact blob immediately before removing its name.
            let removed = self.object_path(&entry.sha256).and_then(|path| {
                self.load_object(entry)?;
                fs::remove_file(path).map_err(|_| fail("cannot remove reviewed orphan"))
            });
            if removed.is_err() {
                let _ = sync_directory(&self.root.join("objects"));
                return Ok(report);
            }
            report.removed_objects += 1;
            report.removed_bytes += entry.size;
        }
        for image in &plan.images {
            if self.remove_reviewed_image(image).is_err() {
                let _ = self.sync_image_store();
                return Ok(report);
            }
            report.removed_images += 1;
            report.removed_bytes += image.size;
        }
        report.complete =
            sync_directory(&self.root.join("objects")).is_ok() && self.sync_image_store().is_ok();
        Ok(report)
    }

    pub fn set_safe_mode(&mut self, enabled: bool) -> Result<()> {
        self.healthy()?;
        if enabled {
            self.disable_preview();
        }
        if self.state.safe_mode == enabled {
            return Ok(());
        }
        let mut next = self.state.clone();
        next.safe_mode = enabled;
        self.commit(next)
    }

    /// The trusted host must request preview of this exact digest. Consent is
    /// ephemeral, applies only to the synthetic SDK host, and never grants
    /// real browser permissions or production package trust.
    pub fn enable_preview(&mut self, id: &str, consented_sha256: &str) -> Result<()> {
        self.healthy()?;
        if self.safe_mode() || self.active.is_some() {
            return Err(fail(
                "safe mode or another exclusive preview blocks activation",
            ));
        }
        self.verify_current_state()?;
        let entry = self.exact_entry(id, consented_sha256)?;
        let mock = self.configured_mock(entry)?;
        self.mock = mock;
        self.active = Some(id.to_owned());
        Ok(())
    }

    pub fn disable_preview(&mut self) {
        self.mock = MockHost::default();
        self.active = None;
    }

    pub fn setting(&self, id: &str, key: &str) -> Result<SettingValue> {
        self.healthy()?;
        self.mock
            .setting(id, key)
            .map_err(|_| fail("unknown or inactive preview setting"))
    }

    /// Ephemeral active-mock edit; use configure_setting for saved values.
    pub fn set_setting(&mut self, id: &str, key: &str, value: SettingValue) -> Result<()> {
        self.healthy()?;
        self.mock
            .set_setting(id, key, value)
            .map_err(|_| fail("invalid or inactive preview setting"))
    }
}

#[cfg(all(test, unix))]
mod lock_tests {
    use super::*;

    #[test]
    fn explicit_release_unlocks_even_with_a_duplicated_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        let owner = lock_store(dir.path(), true).unwrap();
        let duplicate = owner.0.try_clone().unwrap();
        assert!(lock_store(dir.path(), false).is_err());
        drop(owner);
        // A duplicate open file description models the short fork/exec
        // inheritance window without relying on nondeterministic scheduling.
        let next = lock_store(dir.path(), false).unwrap();
        assert!(lock_store(dir.path(), false).is_err());
        drop(duplicate);
        drop(next);
        assert!(lock_store(dir.path(), false).is_ok());
    }
}
