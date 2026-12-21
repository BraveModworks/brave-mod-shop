//! Install and uninstall steps. Setup records every change it makes, so a
//! failed step puts the previous files, shortcuts and Apps entry back.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// Lists the files setup wrote, so uninstall removes those and nothing else.
pub const MARKER: &str = ".bravemodworks-install.json";
/// Staged copies and backups live inside the install folder so every move is a rename.
const STAGING: &str = ".bravemodworks-setup";
/// The uninstaller an earlier NSIS-based installer left in the same folder.
const LEGACY_UNINSTALLER: &str = "uninstall.exe";

const LICENSES: [(&str, &[u8]); 2] = [
    (
        "licenses/BraveModworks/LICENSE",
        include_bytes!("../../../../../LICENSE"),
    ),
    (
        "licenses/BraveModworks/NOTICE",
        include_bytes!("../../../../../NOTICE"),
    ),
];

#[derive(Clone, Debug)]
pub struct Product {
    pub name: String,
    pub version: String,
    pub publisher: String,
    /// File name of the installed manager, for example `BraveModworks Manager.exe`.
    pub exe: String,
}

#[derive(Serialize, Deserialize)]
struct Marker {
    product: String,
    version: String,
    files: Vec<String>,
}

/// What Windows knows about an installed copy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub location: Option<PathBuf>,
    pub version: Option<String>,
}

pub enum EntryValue {
    Text(String),
    Number(u32),
}

/// Shortcuts and the Apps entry, behind a trait so tests never touch the real ones.
pub trait System {
    type Snapshot;
    fn remove_startup(&self, product: &Product, target: &Path) -> io::Result<bool>;
    fn shortcut(&self, link: &Path, target: &Path, description: &str) -> io::Result<()>;
    fn entry(&self, key: &str) -> io::Result<Option<Entry>>;
    fn snapshot(&self, key: &str) -> io::Result<Self::Snapshot>;
    fn write_entry(&self, key: &str, values: &[(&str, EntryValue)]) -> io::Result<()>;
    fn restore(&self, key: &str, snapshot: Self::Snapshot) -> io::Result<()>;
    fn delete_entry(&self, key: &str) -> io::Result<()>;
}

/// One progress update for the window. `key` names a catalog message.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub task: &'static str,
    pub state: &'static str,
    pub key: Option<&'static str>,
    pub values: Value,
    pub fraction: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub task: &'static str,
    pub key: &'static str,
    /// The operating system's own error text, shown in the details log.
    pub error: String,
    pub rolled_back: bool,
}

impl Failure {
    pub fn new(task: &'static str, key: &'static str, error: impl ToString) -> Self {
        Failure {
            task,
            key,
            error: error.to_string(),
            rolled_back: false,
        }
    }
}

type Step<T> = Result<T, Failure>;

fn fail(task: &'static str, key: &'static str) -> impl Fn(io::Error) -> Failure {
    move |e| Failure::new(task, key, e)
}

/// Reports steps and keeps each one on screen long enough to read.
struct Progress<'a> {
    emit: &'a mut dyn FnMut(Event),
    pace: Duration,
    started: Instant,
}

impl Progress<'_> {
    fn start(&mut self, task: &'static str) {
        self.started = Instant::now();
        self.send(task, "active", None, json!({}), 0.0);
    }
    fn fraction(&mut self, task: &'static str, fraction: f64) {
        self.send(task, "active", None, json!({}), fraction);
    }
    fn done(&mut self, task: &'static str, key: &'static str, values: Value) {
        if let Some(rest) = self.pace.checked_sub(self.started.elapsed()) {
            thread::sleep(rest);
        }
        self.send(task, "done", Some(key), values, 1.0);
    }
    fn send(
        &mut self,
        task: &'static str,
        state: &'static str,
        key: Option<&'static str>,
        values: Value,
        fraction: f64,
    ) {
        (self.emit)(Event {
            task,
            state,
            key,
            values,
            fraction,
        });
    }
}

/// Checks a folder before anything is written: a full local path that is
/// new, empty or already holds this product. Returns a catalog message key.
pub fn check_location(dir: &Path, exe: &str) -> Result<(), &'static str> {
    let local_disk = matches!(dir.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)));
    if !local_disk || !dir.is_absolute() || dir.parent().is_none() {
        return Err("installer.locationInvalid");
    }
    if dir.components().any(|c| c == Component::ParentDir) {
        return Err("installer.locationInvalid");
    }
    match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("installer.locationUnreadable"),
        Ok(m) if !m.is_dir() => Err("installer.locationFile"),
        Ok(_) => {
            let mut entries = fs::read_dir(dir).map_err(|_| "installer.locationUnreadable")?;
            let ours = dir.join(exe).is_file() || dir.join(MARKER).is_file();
            if ours || entries.next().is_none() {
                Ok(())
            } else {
                Err("installer.locationNotEmpty")
            }
        }
    }
}

pub(super) fn is_sharing_violation(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32 | 33 | 1224))
}

fn is_transient_lock(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

/// Retries file moves/deletes briefly when Windows Defender or an indexer
/// transiently holds a newly written executable open.
fn retry_fs<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    const DELAYS_MS: [u64; 7] = [25, 50, 100, 150, 250, 400, 500];
    let mut attempt = 0;
    loop {
        match op() {
            Ok(value) => return Ok(value),
            Err(err) if is_transient_lock(&err) && attempt < DELAYS_MS.len() => {
                thread::sleep(Duration::from_millis(DELAYS_MS[attempt]));
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

/// Probe the executable without modifying it. A sharing or lock violation
/// can outlive the manager window; other errors must not authorize replacement.
pub fn in_use(path: &Path) -> io::Result<bool> {
    match fs::OpenOptions::new().write(true).open(path) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) if is_sharing_violation(&e) => Ok(true),
        Err(e) => Err(e),
    }
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let raw = p.to_string_lossy().replace('/', "\\");
        let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        stripped.trim_end_matches('\\').to_lowercase()
    };
    norm(a) == norm(b)
}

pub(super) fn link_name(product: &Product) -> String {
    format!("{}.lnk", product.name)
}

pub(super) fn installed_manager(dir: &Path, product: &Product) -> bool {
    read_marker(dir).is_some_and(|marker| {
        marker.product == product.name
            && marker.version == product.version
            && marker.files.contains(&product.exe)
    })
}

fn read_marker(dir: &Path) -> Option<Marker> {
    serde_json::from_slice(&fs::read(dir.join(MARKER)).ok()?).ok()
}

/// Removes `path` and then each empty parent, stopping at `stop`.
fn remove_empty_dirs(mut path: &Path, stop: &Path) {
    while path.starts_with(stop) && path != stop {
        if fs::remove_dir(path).is_err() {
            return;
        }
        match path.parent() {
            Some(parent) => path = parent,
            None => return,
        }
    }
}

fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn megabytes(bytes: u64) -> f64 {
    (bytes as f64 / 1_048_576.0 * 10.0).round() / 10.0
}

enum Undo<S> {
    Remove(PathBuf),
    Restore { backup: PathBuf, target: PathBuf },
    Write { path: PathBuf, bytes: Vec<u8> },
    Entry(S),
}

pub struct InstallRequest<'a> {
    pub product: &'a Product,
    /// The running setup EXE: it is the manager, so it installs a copy of itself.
    pub source: &'a Path,
    pub dir: &'a Path,
    pub start_menu: &'a Path,
    pub desktop: Option<&'a Path>,
    pub pace: Duration,
}

struct Install<'a, S: System> {
    sys: &'a S,
    req: &'a InstallRequest<'a>,
    staging: PathBuf,
    undo: Vec<Undo<S::Snapshot>>,
    /// Folders setup created, removed again on rollback when empty.
    created: Vec<PathBuf>,
    previous: Option<Marker>,
}

/// Installs the manager. Returns the installed EXE. On failure every change
/// is undone and the failure says whether that rollback completed.
pub fn install<S: System>(
    sys: &S,
    req: &InstallRequest,
    emit: &mut dyn FnMut(Event),
) -> Result<PathBuf, Failure> {
    let mut progress = Progress {
        emit,
        pace: req.pace,
        started: Instant::now(),
    };
    let mut run = Install {
        sys,
        req,
        staging: req.dir.join(STAGING),
        undo: Vec::new(),
        created: Vec::new(),
        previous: None,
    };
    match run.steps(&mut progress) {
        Ok(exe) => {
            run.finish();
            Ok(exe)
        }
        Err(mut failure) => {
            progress.send(failure.task, "failed", Some(failure.key), json!({}), 0.0);
            failure.rolled_back = run.rollback();
            Err(failure)
        }
    }
}

impl<S: System> Install<'_, S> {
    fn steps(&mut self, p: &mut Progress) -> Step<PathBuf> {
        let product = self.req.product;
        let dir = self.req.dir;
        let exe = dir.join(&product.exe);

        p.start("check");
        check_location(dir, &product.exe).map_err(|key| Failure::new("check", key, ""))?;
        if in_use(&exe).map_err(fail("check", "installer.closeCheckFailed"))? {
            return Err(Failure::new("check", "installer.fileBusy", ""));
        }
        self.previous = read_marker(dir);
        if !dir.exists() {
            fs::create_dir_all(dir).map_err(fail("check", "installer.createFailed"))?;
            self.created.push(dir.to_path_buf());
        }
        let _ = fs::remove_dir_all(&self.staging);
        fs::create_dir_all(self.staging.join("files"))
            .map_err(fail("check", "installer.createFailed"))?;
        p.done("check", "installer.checkDone", json!({}));

        p.start("copy");
        let staged = self.staging.join("files");
        let size = self.copy(&staged.join(&product.exe), p)?;
        for (rel, bytes) in LICENSES {
            let path = staged.join(rel);
            fs::create_dir_all(path.parent().unwrap_or(&staged))
                .and_then(|_| fs::write(&path, bytes))
                .map_err(fail("copy", "installer.copyFailed"))?;
        }
        p.done(
            "copy",
            "installer.copyDone",
            json!({ "mb": megabytes(size) }),
        );

        p.start("verify");
        let source =
            hash_file(self.req.source).map_err(fail("verify", "installer.verifyFailed"))?;
        let copy = hash_file(&staged.join(&product.exe))
            .map_err(fail("verify", "installer.verifyFailed"))?;
        let licenses_match = LICENSES
            .iter()
            .all(|(rel, bytes)| fs::read(staged.join(rel)).is_ok_and(|b| b == *bytes));
        if source != copy || !licenses_match {
            return Err(Failure::new(
                "verify",
                "installer.verifyFailed",
                "SHA-256 mismatch",
            ));
        }
        p.done(
            "verify",
            "installer.verifyDone",
            json!({ "hash": &copy[..12] }),
        );

        p.start("apply");
        let files: Vec<String> = std::iter::once(product.exe.clone())
            .chain(LICENSES.iter().map(|(rel, _)| rel.to_string()))
            .collect();
        for rel in &files {
            self.place(&staged.join(rel), &dir.join(rel), rel)
                .map_err(fail("apply", "installer.applyFailed"))?;
        }
        let marker = serde_json::to_vec_pretty(&Marker {
            product: product.name.clone(),
            version: product.version.clone(),
            files: files.clone(),
        })
        .map_err(|e| Failure::new("apply", "installer.applyFailed", e))?;
        self.write(&dir.join(MARKER), &marker)
            .map_err(fail("apply", "installer.applyFailed"))?;
        p.done(
            "apply",
            "installer.applyDone",
            json!({ "count": files.len() }),
        );

        p.start("shortcuts");
        let mut links = vec![self.req.start_menu.join(link_name(product))];
        if let Some(desktop) = self.req.desktop {
            links.push(desktop.join(link_name(product)));
        }
        for link in &links {
            self.shortcut(link, &exe)
                .map_err(fail("shortcuts", "installer.shortcutFailed"))?;
        }
        p.done(
            "shortcuts",
            "installer.shortcutsDone",
            json!({ "count": links.len() }),
        );

        p.start("register");
        let snapshot = self
            .sys
            .snapshot(&product.name)
            .map_err(fail("register", "installer.registerFailed"))?;
        self.undo.push(Undo::Entry(snapshot));
        let kb = (size + LICENSES.iter().map(|(_, b)| b.len() as u64).sum::<u64>()) / 1024;
        self.sys
            .write_entry(
                &product.name,
                &[
                    ("DisplayName", EntryValue::Text(product.name.clone())),
                    ("DisplayVersion", EntryValue::Text(product.version.clone())),
                    ("Publisher", EntryValue::Text(product.publisher.clone())),
                    (
                        "InstallLocation",
                        EntryValue::Text(dir.display().to_string()),
                    ),
                    (
                        "DisplayIcon",
                        EntryValue::Text(format!("{},0", exe.display())),
                    ),
                    (
                        "UninstallString",
                        EntryValue::Text(format!("\"{}\" --uninstall", exe.display())),
                    ),
                    (
                        "EstimatedSize",
                        EntryValue::Number(u32::try_from(kb).unwrap_or(u32::MAX)),
                    ),
                    ("NoModify", EntryValue::Number(1)),
                    ("NoRepair", EntryValue::Number(1)),
                ],
            )
            .map_err(fail("register", "installer.registerFailed"))?;
        p.done("register", "installer.registerDone", json!({}));
        Ok(exe)
    }

    /// Copies the running EXE in chunks so the window can show real progress.
    fn copy(&self, to: &Path, p: &mut Progress) -> Step<u64> {
        let err = fail("copy", "installer.copyFailed");
        let mut from = fs::File::open(self.req.source).map_err(&err)?;
        let total = from.metadata().map_err(&err)?.len().max(1);
        let mut out = fs::File::create(to).map_err(&err)?;
        let mut buf = vec![0; 512 * 1024];
        let mut copied = 0u64;
        loop {
            let n = match from.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => return Err(err(e)),
            };
            if let Err(e) = out.write_all(&buf[..n]) {
                return Err(err(e));
            }
            copied += n as u64;
            p.fraction("copy", copied as f64 / total as f64);
        }
        out.sync_all().map_err(err)?;
        Ok(copied)
    }

    /// Moves a staged file into place, keeping any file it replaces as a backup.
    fn place(&mut self, from: &Path, target: &Path, rel: &str) -> io::Result<()> {
        if let Some(parent) = target.parent() {
            if !parent.exists() {
                fs::create_dir_all(parent)?;
                self.created.push(parent.to_path_buf());
            }
        }
        if target.exists() {
            let backup = self.staging.join("backup").join(rel);
            fs::create_dir_all(backup.parent().unwrap_or(&self.staging))?;
            retry_fs(|| fs::rename(target, &backup))?;
            self.undo.push(Undo::Restore {
                backup,
                target: target.to_path_buf(),
            });
        }
        retry_fs(|| fs::rename(from, target))?;
        self.undo.push(Undo::Remove(target.to_path_buf()));
        Ok(())
    }

    /// Writes a small file, keeping the old bytes so rollback can put them back.
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.keep(path);
        fs::write(path, bytes)
    }

    fn shortcut(&mut self, link: &Path, exe: &Path) -> io::Result<()> {
        if let Some(parent) = link.parent() {
            fs::create_dir_all(parent)?;
        }
        self.keep(link);
        self.sys.shortcut(link, exe, &self.req.product.name)
    }

    fn keep(&mut self, path: &Path) {
        self.undo.push(match fs::read(path) {
            Ok(bytes) => Undo::Write {
                path: path.to_path_buf(),
                bytes,
            },
            Err(_) => Undo::Remove(path.to_path_buf()),
        });
    }

    /// Undoes every recorded change, newest first. Returns false if any undo failed.
    fn rollback(&mut self) -> bool {
        let mut ok = true;
        while let Some(step) = self.undo.pop() {
            ok &= match step {
                Undo::Remove(path) => {
                    !matches!(retry_fs(|| fs::remove_file(&path)), Err(e) if e.kind() != io::ErrorKind::NotFound)
                }
                Undo::Restore { backup, target } => {
                    retry_fs(|| fs::rename(&backup, &target)).is_ok()
                }
                Undo::Write { path, bytes } => retry_fs(|| fs::write(&path, &bytes)).is_ok(),
                Undo::Entry(snapshot) => self.sys.restore(&self.req.product.name, snapshot).is_ok(),
            };
        }
        let _ = fs::remove_dir_all(&self.staging);
        let dir = self.req.dir;
        for created in self.created.iter().rev() {
            remove_empty_dirs(created, dir);
        }
        if self.created.iter().any(|c| c == dir) {
            let _ = fs::remove_dir(dir);
        }
        ok
    }

    /// Drops the backups and any file the previous version had that this one doesn't.
    fn finish(&mut self) {
        let _ = fs::remove_dir_all(&self.staging);
        let dir = self.req.dir;
        match &self.previous {
            Some(old) => {
                let current = read_marker(dir).map(|m| m.files).unwrap_or_default();
                for rel in old.files.iter().filter(|f| !current.contains(f)) {
                    let path = dir.join(rel);
                    if path.starts_with(dir) && fs::remove_file(&path).is_ok() {
                        remove_empty_dirs(path.parent().unwrap_or(dir), dir);
                    }
                }
            }
            None => {
                let _ = fs::remove_file(dir.join(LEGACY_UNINSTALLER));
            }
        }
    }
}

pub struct UninstallRequest<'a> {
    pub product: &'a Product,
    pub dir: &'a Path,
    pub start_menu: &'a Path,
    pub desktop: Option<&'a Path>,
    /// The manager's data folders, removed only when the person asked for that.
    pub data: &'a [PathBuf],
    pub pace: Duration,
}

/// Removes what setup installed. Returns how many unknown files were left in place.
pub fn uninstall<S: System>(
    sys: &S,
    req: &UninstallRequest,
    emit: &mut dyn FnMut(Event),
) -> Result<usize, Failure> {
    let mut p = Progress {
        emit,
        pace: req.pace,
        started: Instant::now(),
    };
    let result = uninstall_steps(sys, req, &mut p);
    if let Err(failure) = &result {
        p.send(failure.task, "failed", Some(failure.key), json!({}), 0.0);
    }
    result
}

fn uninstall_steps<S: System>(sys: &S, req: &UninstallRequest, p: &mut Progress) -> Step<usize> {
    let product = req.product;
    let dir = req.dir;
    let exe = dir.join(&product.exe);

    p.start("check");
    let marker = read_marker(dir);
    if !exe.is_file() && marker.is_none() {
        return Err(Failure::new(
            "check",
            "installer.notInstalled",
            dir.display(),
        ));
    }
    if in_use(&exe).map_err(fail("check", "installer.closeCheckFailed"))? {
        return Err(Failure::new("check", "installer.fileBusy", ""));
    }
    p.done("check", "installer.checkDone", json!({}));

    p.start("shortcuts");
    let mut removed = usize::from(
        sys.remove_startup(product, &exe)
            .map_err(fail("shortcuts", "installer.removeFailed"))?,
    );
    for folder in std::iter::once(req.start_menu).chain(req.desktop) {
        let link = folder.join(link_name(product));
        if link.is_file() {
            retry_fs(|| fs::remove_file(&link))
                .map_err(fail("shortcuts", "installer.removeFailed"))?;
            removed += 1;
        }
    }
    p.done(
        "shortcuts",
        "installer.shortcutsRemoved",
        json!({ "count": removed }),
    );

    p.start("files");
    let mut files = marker.map(|m| m.files).unwrap_or_else(|| {
        std::iter::once(product.exe.clone())
            .chain(LICENSES.iter().map(|(rel, _)| rel.to_string()))
            .collect()
    });
    files.push(MARKER.into());
    files.push(LEGACY_UNINSTALLER.into());
    for rel in &files {
        let path = dir.join(rel);
        if !path.starts_with(dir) || path.components().any(|c| c == Component::ParentDir) {
            continue;
        }
        match retry_fs(|| fs::remove_file(&path)) {
            Ok(()) => remove_empty_dirs(path.parent().unwrap_or(dir), dir),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(Failure::new("files", "installer.removeFailed", e)),
        }
    }
    let _ = fs::remove_dir_all(dir.join(STAGING));
    let kept = fs::read_dir(dir).map(|d| d.count()).unwrap_or(0);
    if kept == 0 {
        let _ = fs::remove_dir(dir);
    }
    p.done("files", "installer.filesRemoved", json!({ "kept": kept }));

    p.start("register");
    let entry = sys
        .entry(&product.name)
        .map_err(fail("register", "installer.registerFailed"))?;
    let ours = entry.is_some_and(|e| e.location.is_none_or(|l| same_path(&l, dir)));
    if ours {
        sys.delete_entry(&product.name)
            .map_err(fail("register", "installer.registerFailed"))?;
    }
    p.done("register", "installer.unregistered", json!({}));

    if !req.data.is_empty() {
        p.start("data");
        for folder in req.data {
            match fs::remove_dir_all(folder) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(Failure::new("data", "installer.dataFailed", e));
                }
                _ => {}
            }
        }
        p.done("data", "installer.dataRemoved", json!({}));
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::BTreeMap};

    type Values = BTreeMap<String, String>;

    /// Shortcuts are plain files and the Apps entry is a map.
    #[derive(Default)]
    struct Fake {
        entries: RefCell<BTreeMap<String, Values>>,
        fail_register: bool,
    }

    impl System for Fake {
        type Snapshot = Option<Values>;
        fn remove_startup(&self, product: &Product, target: &Path) -> io::Result<bool> {
            assert_eq!(target.file_name().unwrap(), product.exe.as_str());
            Ok(false)
        }
        fn shortcut(&self, link: &Path, target: &Path, _: &str) -> io::Result<()> {
            fs::write(link, target.display().to_string())
        }
        fn entry(&self, key: &str) -> io::Result<Option<Entry>> {
            Ok(self.entries.borrow().get(key).map(|v| Entry {
                location: v.get("InstallLocation").map(PathBuf::from),
                version: v.get("DisplayVersion").cloned(),
            }))
        }
        fn snapshot(&self, key: &str) -> io::Result<Self::Snapshot> {
            Ok(self.entries.borrow().get(key).cloned())
        }
        fn write_entry(&self, key: &str, values: &[(&str, EntryValue)]) -> io::Result<()> {
            if self.fail_register {
                return Err(io::Error::other("registry refused"));
            }
            let map = values
                .iter()
                .map(|(k, v)| {
                    let v = match v {
                        EntryValue::Text(s) => s.clone(),
                        EntryValue::Number(n) => n.to_string(),
                    };
                    (k.to_string(), v)
                })
                .collect();
            self.entries.borrow_mut().insert(key.into(), map);
            Ok(())
        }
        fn restore(&self, key: &str, snapshot: Self::Snapshot) -> io::Result<()> {
            let mut entries = self.entries.borrow_mut();
            match snapshot {
                Some(v) => entries.insert(key.into(), v),
                None => entries.remove(key),
            };
            Ok(())
        }
        fn delete_entry(&self, key: &str) -> io::Result<()> {
            self.entries.borrow_mut().remove(key);
            Ok(())
        }
    }

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("bms-installer-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            for sub in ["src", "start", "desktop"] {
                fs::create_dir_all(dir.join(sub)).unwrap();
            }
            fs::write(dir.join("src/setup.exe"), b"manager build 2").unwrap();
            Scratch(dir)
        }
        fn path(&self, rel: &str) -> PathBuf {
            self.0.join(rel)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn product() -> Product {
        Product {
            name: "BraveModworks Manager".into(),
            version: "0.2.0".into(),
            publisher: "BraveModworks".into(),
            exe: "BraveModworks Manager.exe".into(),
        }
    }

    fn run_install(
        sys: &Fake,
        s: &Scratch,
        desktop: bool,
    ) -> (Result<PathBuf, Failure>, Vec<Event>) {
        let (product, source, dir) = (product(), s.path("src/setup.exe"), s.path("app"));
        let (start, desk) = (s.path("start"), s.path("desktop"));
        let req = InstallRequest {
            product: &product,
            source: &source,
            dir: &dir,
            start_menu: &start,
            desktop: desktop.then_some(desk.as_path()),
            pace: Duration::ZERO,
        };
        let mut events = Vec::new();
        let result = install(sys, &req, &mut |e| events.push(e));
        (result, events)
    }

    #[test]
    fn install_copies_itself_adds_shortcuts_and_the_apps_entry() {
        let s = Scratch::new("fresh");
        let sys = Fake::default();
        let (result, events) = run_install(&sys, &s, true);
        let exe = result.unwrap();
        assert!(installed_manager(&s.path("app"), &product()));
        let mut other = product();
        other.exe = "other.exe".into();
        assert!(!installed_manager(&s.path("app"), &other));
        assert_eq!(fs::read(&exe).unwrap(), b"manager build 2");
        assert!(s.path("app/licenses/BraveModworks/LICENSE").is_file());
        assert!(s.path("start/BraveModworks Manager.lnk").is_file());
        assert!(s.path("desktop/BraveModworks Manager.lnk").is_file());
        assert!(
            !s.path("app").join(STAGING).exists(),
            "staging is cleaned up"
        );
        let entry = sys.entries.borrow()["BraveModworks Manager"].clone();
        assert_eq!(
            entry["UninstallString"],
            format!("\"{}\" --uninstall", exe.display())
        );
        assert_eq!(entry["DisplayVersion"], "0.2.0");
        let done: Vec<_> = events
            .iter()
            .filter(|e| e.state == "done")
            .map(|e| e.task)
            .collect();
        assert_eq!(
            done,
            ["check", "copy", "verify", "apply", "shortcuts", "register"]
        );
    }

    #[test]
    fn a_failed_step_restores_the_previous_install() {
        let s = Scratch::new("rollback");
        let app = s.path("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("BraveModworks Manager.exe"), b"manager build 1").unwrap();
        fs::write(app.join(LEGACY_UNINSTALLER), b"nsis").unwrap();
        fs::write(s.path("start/BraveModworks Manager.lnk"), b"old link").unwrap();
        let sys = Fake {
            fail_register: true,
            ..Fake::default()
        };
        sys.entries.borrow_mut().insert(
            "BraveModworks Manager".into(),
            Values::from([("DisplayVersion".into(), "0.1.0".into())]),
        );

        let (result, events) = run_install(&sys, &s, true);
        let failure = result.unwrap_err();
        assert_eq!(
            (failure.task, failure.key, failure.rolled_back),
            ("register", "installer.registerFailed", true)
        );
        assert_eq!(
            fs::read(app.join("BraveModworks Manager.exe")).unwrap(),
            b"manager build 1"
        );
        assert_eq!(
            fs::read(s.path("start/BraveModworks Manager.lnk")).unwrap(),
            b"old link"
        );
        assert!(!s.path("desktop/BraveModworks Manager.lnk").exists());
        assert!(
            app.join(LEGACY_UNINSTALLER).is_file(),
            "nothing removed on failure"
        );
        assert!(
            !app.join(MARKER).exists()
                && !app.join("licenses").exists()
                && !app.join(STAGING).exists()
        );
        assert_eq!(
            sys.entries.borrow()["BraveModworks Manager"]["DisplayVersion"],
            "0.1.0"
        );
        assert_eq!(events.last().unwrap().state, "failed");
    }

    #[test]
    fn a_failed_fresh_install_leaves_no_folder_behind() {
        let s = Scratch::new("fresh-fail");
        let sys = Fake {
            fail_register: true,
            ..Fake::default()
        };
        assert!(run_install(&sys, &s, false).0.unwrap_err().rolled_back);
        assert!(!s.path("app").exists());
        assert!(!s.path("start/BraveModworks Manager.lnk").exists());
        assert!(sys.entries.borrow().is_empty());
    }

    #[test]
    fn updating_over_an_nsis_install_replaces_it_and_drops_its_uninstaller() {
        let s = Scratch::new("update");
        let app = s.path("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("BraveModworks Manager.exe"), b"manager build 1").unwrap();
        fs::write(app.join(LEGACY_UNINSTALLER), b"nsis").unwrap();
        let sys = Fake::default();
        run_install(&sys, &s, false).0.unwrap();
        assert_eq!(
            fs::read(app.join("BraveModworks Manager.exe")).unwrap(),
            b"manager build 2"
        );
        assert!(!app.join(LEGACY_UNINSTALLER).exists());
    }

    #[test]
    fn uninstall_removes_only_what_setup_wrote() {
        let s = Scratch::new("uninstall");
        let sys = Fake::default();
        run_install(&sys, &s, true).0.unwrap();
        fs::write(s.path("app/notes.txt"), b"mine").unwrap();
        let data = s.path("data");
        fs::create_dir_all(data.join("preview-store")).unwrap();
        let (product, dir, start, desk) =
            (product(), s.path("app"), s.path("start"), s.path("desktop"));
        let req = UninstallRequest {
            product: &product,
            dir: &dir,
            start_menu: &start,
            desktop: Some(&desk),
            data: &[],
            pace: Duration::ZERO,
        };
        let kept = uninstall(&sys, &req, &mut |_| {}).unwrap();
        assert_eq!(kept, 1);
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["notes.txt"]);
        assert!(!s.path("start/BraveModworks Manager.lnk").exists());
        assert!(!s.path("desktop/BraveModworks Manager.lnk").exists());
        assert!(sys.entries.borrow().is_empty());
        assert!(data.exists(), "data stays unless asked");

        fs::remove_file(dir.join("notes.txt")).unwrap();
        run_install(&sys, &s, false).0.unwrap();
        let data_dirs = [data.clone()];
        let req = UninstallRequest {
            data: &data_dirs,
            ..req
        };
        assert_eq!(uninstall(&sys, &req, &mut |_| {}).unwrap(), 0);
        assert!(!dir.exists() && !data.exists());
    }

    #[test]
    fn uninstall_refuses_a_folder_without_the_manager() {
        let s = Scratch::new("not-installed");
        let (product, dir, start, desk) =
            (product(), s.path("src"), s.path("start"), s.path("desktop"));
        let req = UninstallRequest {
            product: &product,
            dir: &dir,
            start_menu: &start,
            desktop: Some(&desk),
            data: &[],
            pace: Duration::ZERO,
        };
        assert_eq!(
            uninstall(&Fake::default(), &req, &mut |_| {})
                .unwrap_err()
                .key,
            "installer.notInstalled"
        );
        assert!(s.path("src/setup.exe").is_file());
    }

    #[test]
    fn locations_must_be_new_empty_or_ours_on_a_local_disk() {
        let s = Scratch::new("locations");
        let exe = "BraveModworks Manager.exe";
        assert_eq!(check_location(&s.path("new/folder"), exe), Ok(()));
        assert_eq!(check_location(&s.path("start"), exe), Ok(()));
        assert_eq!(
            check_location(&s.path("src"), exe),
            Err("installer.locationNotEmpty")
        );
        assert_eq!(
            check_location(&s.path("src/setup.exe"), exe),
            Err("installer.locationFile")
        );
        assert_eq!(
            check_location(Path::new("relative\\dir"), exe),
            Err("installer.locationInvalid")
        );
        assert_eq!(
            check_location(Path::new("C:\\"), exe),
            Err("installer.locationInvalid")
        );
        assert_eq!(
            check_location(Path::new("\\\\server\\share\\app"), exe),
            Err("installer.locationInvalid")
        );
        assert_eq!(
            check_location(&s.path("start\\..\\src"), exe),
            Err("installer.locationInvalid")
        );
        fs::write(s.path("src").join(exe), b"old").unwrap();
        assert_eq!(check_location(&s.path("src"), exe), Ok(()));
    }

    #[test]
    fn paths_compare_without_case_or_trailing_separators() {
        assert!(same_path(
            Path::new("C:\\Apps\\BMW\\"),
            Path::new("c:/apps/bmw")
        ));
        assert!(same_path(
            Path::new(r"\\?\C:\Apps\BMW\"),
            Path::new("c:/apps/bmw")
        ));
        assert!(!same_path(
            Path::new("C:\\Apps\\BMW"),
            Path::new("C:\\Apps\\BMW2")
        ));
    }

    #[test]
    fn check_location_accepts_verbatim_disk_paths() {
        let s = Scratch::new("verbatim");
        let exe = "BraveModworks Manager.exe";
        let canonical = fs::canonicalize(s.path("start")).unwrap();
        assert_eq!(check_location(&canonical, exe), Ok(()));
    }

    #[test]
    fn uninstall_succeeds_without_a_desktop_folder() {
        let s = Scratch::new("no-desktop");
        let sys = Fake::default();
        run_install(&sys, &s, false).0.unwrap();
        let (product, dir, start) = (product(), s.path("app"), s.path("start"));
        let req = UninstallRequest {
            product: &product,
            dir: &dir,
            start_menu: &start,
            desktop: None,
            data: &[],
            pace: Duration::ZERO,
        };
        assert_eq!(uninstall(&sys, &req, &mut |_| {}).unwrap(), 0);
        assert!(!dir.exists());
        assert!(!s.path("start/BraveModworks Manager.lnk").exists());
        assert!(sys.entries.borrow().is_empty());
    }

    #[test]
    fn retry_fs_recovers_from_transient_sharing_violations() {
        let mut attempts = 0;
        let value = retry_fs(|| {
            attempts += 1;
            if attempts < 3 {
                Err(io::Error::from_raw_os_error(32))
            } else {
                Ok("ok")
            }
        })
        .unwrap();
        assert_eq!(value, "ok");
        assert_eq!(attempts, 3);

        let mut permanent_attempts = 0;
        let err = retry_fs::<()>(|| {
            permanent_attempts += 1;
            Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert_eq!(permanent_attempts, 1);
    }
}
