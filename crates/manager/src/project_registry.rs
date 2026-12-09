//! Persistent Studio folder selections. Only the native host registers paths.
use crate::{
    digest, fail, lock_store, read_bounded, regular_directory, regular_file, stage_file,
    sync_directory, verify_snapshot, Result, Snapshot, StoreLock,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path, PathBuf},
};

const FILE: &str = "projects.json";
const MAX_PROJECTS: usize = 128;
const MAX_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    version: u32,
    folders: Vec<PathBuf>,
}

pub struct ProjectRegistry {
    root: PathBuf,
    _lock: StoreLock,
    registry: Registry,
}

fn validate(registry: &Registry) -> Result<()> {
    if registry.version != 1 || registry.folders.len() > MAX_PROJECTS {
        return Err(fail("invalid Studio project registry"));
    }
    let mut unique = BTreeSet::new();
    for folder in &registry.folders {
        if !folder.is_absolute()
            || folder
                .components()
                .any(|part| matches!(part, Component::ParentDir))
            || !unique.insert(folder)
        {
            return Err(fail("invalid registered Studio project folder"));
        }
    }
    Ok(())
}

fn read(root: &Path) -> Result<Registry> {
    let bytes = read_bounded(&root.join(FILE), MAX_BYTES)?;
    let snapshot: Snapshot<Registry> =
        serde_json::from_slice(&bytes).map_err(|_| fail("invalid Studio project registry"))?;
    verify_snapshot(&snapshot)?;
    validate(&snapshot.state)?;
    Ok(snapshot.state)
}

fn write(root: &Path, registry: &Registry, initial: bool) -> Result<()> {
    validate(registry)?;
    let payload =
        serde_json::to_vec(registry).map_err(|_| fail("cannot encode project folders"))?;
    let bytes = serde_json::to_vec(&Snapshot {
        state: registry,
        sha256: digest(&payload),
    })
    .map_err(|_| fail("cannot encode Studio project registry"))?;
    if bytes.len() > MAX_BYTES {
        return Err(fail("Studio project registry is full"));
    }
    let pending = stage_file(root, &bytes)?;
    let target = root.join(FILE);
    if initial {
        fs::hard_link(&pending.0, &target)
            .map_err(|_| fail("cannot initialize project registry"))?;
    } else {
        regular_file(&target)?;
        let result = fs::rename(&pending.0, &target);
        #[cfg(windows)]
        crate::windows_snapshot::finish_replace(root, &pending.0, &target, result)
            .map_err(|_| fail("cannot commit project registry"))?;
        #[cfg(not(windows))]
        result.map_err(|_| fail("cannot commit project registry"))?;
    }
    sync_directory(root)
}

impl ProjectRegistry {
    pub fn initialize(root: &Path) -> Result<Self> {
        regular_directory(root)?;
        if fs::read_dir(root)
            .map_err(|_| fail("cannot inspect project registry folder"))?
            .next()
            .is_some()
        {
            return Err(fail("new project registry folder must be empty"));
        }
        let lock = lock_store(root, true)?;
        let registry = Registry {
            version: 1,
            folders: Vec::new(),
        };
        write(root, &registry, true)?;
        Ok(Self {
            root: root.into(),
            _lock: lock,
            registry,
        })
    }

    pub fn open(root: &Path) -> Result<Self> {
        regular_directory(root)?;
        let lock = lock_store(root, false)?;
        let registry = read(root)?;
        Ok(Self {
            root: root.into(),
            _lock: lock,
            registry,
        })
    }

    /// A missing project stays in the list so Studio can show its lint error.
    pub fn folders(&self) -> Result<&[PathBuf]> {
        regular_directory(&self.root)?;
        if read(&self.root)? != self.registry {
            return Err(fail("Studio project registry changed outside this writer"));
        }
        Ok(&self.registry.folders)
    }

    /// Resolve the native selection again at use time, rejecting linked ancestors.
    pub fn folder(&self, index: usize) -> Result<&Path> {
        let path = self
            .folders()?
            .get(index)
            .ok_or_else(|| fail("unknown Studio project"))?;
        regular_directory(path)?;
        Ok(path)
    }

    pub fn add(&mut self, selection: &Path) -> Result<usize> {
        regular_directory(selection)?;
        let folder =
            fs::canonicalize(selection).map_err(|_| fail("cannot resolve project folder"))?;
        regular_directory(&folder)?;
        if let Some(index) = self.folders()?.iter().position(|item| item == &folder) {
            return Ok(index);
        }
        let mut next = self.registry.clone();
        let index = next.folders.len();
        if index >= MAX_PROJECTS {
            return Err(fail("Studio project registry is full"));
        }
        next.folders.push(folder);
        write(&self.root, &next, false)?;
        self.registry = next;
        Ok(index)
    }
}
