//! Fixed, purpose-bound offline installation namespace. Never repair or
//! silently reinitialize a damaged or incomplete store.
use crate::{digest, refuse, release_profile::Profile, Result};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{Read, Write},
    path::{Component, Path},
};

pub(super) const TRUST: &str = "trust";
pub(super) const PACKAGES: &str = "packages";
const BINDING: &str = "store-binding";

fn is_link(info: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        info.file_type().is_symlink() || info.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        info.file_type().is_symlink()
    }
}

fn regular(path: &Path, directory: bool) -> Result<()> {
    let info = fs::symlink_metadata(path).map_err(|_| refuse("install store path unavailable"))?;
    let expected_type = if directory {
        info.is_dir()
    } else {
        info.is_file()
    };
    if is_link(&info) || !expected_type {
        return Err(refuse("install store path is not regular"));
    }
    Ok(())
}

fn check_root(root: &Path) -> Result<()> {
    if !root.is_absolute()
        || root
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(refuse(
            "install store requires an absolute host-selected directory",
        ));
    }
    for path in root.ancestors() {
        regular(path, true)?;
    }
    Ok(())
}

fn binding(pin: &[u8], profile: Profile) -> Vec<u8> {
    format!("{}\n{}\n", profile.store_purpose(), digest(pin)).into_bytes()
}

pub(super) fn prepare(root: &Path) -> Result<()> {
    check_root(root)?;
    if fs::read_dir(root)
        .map_err(|_| refuse("cannot inspect install store"))?
        .next()
        .is_some()
    {
        return Err(refuse("new install store must be empty"));
    }
    for name in [TRUST, PACKAGES] {
        fs::create_dir(root.join(name)).map_err(|_| refuse("cannot initialize install store"))?;
    }
    Ok(())
}

pub(super) fn seal(root: &Path, pin: &[u8], profile: Profile) -> Result<()> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(root.join(BINDING))
        .and_then(|mut file| {
            file.write_all(&binding(pin, profile))?;
            file.sync_all()
        })
        .map_err(|_| refuse("cannot bind install store to root"))?;
    #[cfg(unix)]
    File::open(root)
        .and_then(|directory| directory.sync_all())
        .map_err(|_| refuse("cannot flush install store directory"))?;
    Ok(())
}

pub(super) fn validate(root: &Path, pin: &[u8], profile: Profile) -> Result<()> {
    check_root(root)?;
    for name in [TRUST, PACKAGES] {
        regular(&root.join(name), true)?;
    }
    let path = root.join(BINDING);
    regular(&path, false)?;
    let expected = binding(pin, profile);
    let mut actual = Vec::new();
    File::open(path)
        .and_then(|file| {
            file.take(expected.len() as u64 + 1)
                .read_to_end(&mut actual)
        })
        .map_err(|_| refuse("cannot read install store binding"))?;
    if actual != expected {
        return Err(refuse("install store purpose or pinned root mismatch"));
    }
    Ok(())
}
