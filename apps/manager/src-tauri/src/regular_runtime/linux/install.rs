//! Which Brave the Linux packages installed. File metadata triggers another
//! look at the program; it never authorizes a change to it.
use super::measure::Measured;
use bms_compatibility::inspect_linux_file;
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// Program and launcher of each package. The AUR package's launcher also
/// reads the person's own `brave-flags.conf`.
const PACKAGES: [(&str, &str); 2] = [
    (
        "opt/brave.com/brave/brave",
        "opt/brave.com/brave/brave-browser",
    ),
    ("opt/brave-bin/brave", "usr/bin/brave"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Installation {
    #[default]
    Checking,
    Missing,
    /// Only a Flatpak or Snap, which keep other programs out of Brave.
    Sandboxed,
    Updating(Option<String>),
    Present(InstalledBuild),
}

impl Installation {
    pub(super) fn build(&self) -> Option<&str> {
        match self {
            Self::Present(installed) => Some(&installed.version),
            Self::Updating(version) => version.as_deref(),
            Self::Checking | Self::Missing | Self::Sandboxed => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InstalledBuild {
    pub(super) version: String,
    pub(super) measured: Measured,
    pub(super) launcher: PathBuf,
    program: FileStamp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileStamp {
    path: PathBuf,
    size: u64,
    inode: (u64, u64),
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    fn read(path: &Path) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() {
            return Err(io::Error::other("expected a regular Brave program"));
        }
        Ok(Self {
            path: path.to_owned(),
            size: metadata.size(),
            inode: (metadata.dev(), metadata.ino()),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

pub(super) fn programs() -> Vec<PathBuf> {
    PACKAGES
        .iter()
        .map(|(program, _)| Path::new("/").join(program))
        .collect()
}

fn package(root: &Path) -> Option<(PathBuf, PathBuf)> {
    PACKAGES
        .iter()
        .map(|(program, launcher)| (root.join(program), root.join(launcher)))
        .find(|(program, _)| program.is_file())
        .map(|(program, launcher)| {
            let launcher = if launcher.is_file() {
                launcher
            } else {
                program.clone()
            };
            (program, launcher)
        })
}

pub(super) fn launcher() -> Option<PathBuf> {
    package(Path::new("/")).map(|(_, launcher)| launcher)
}

pub(super) fn observe(previous: &Installation) -> Installation {
    observe_in(
        Path::new("/"),
        previous,
        crate::linux::brave::sandboxed(),
        |program| {
            let image = inspect_linux_file(program).ok()?;
            (image.arch == "x64").then_some(Measured {
                version: image.brave,
                build_id: image.build_id,
            })
        },
    )
}

pub(super) fn observe_in(
    root: &Path,
    previous: &Installation,
    sandboxed: bool,
    measure: impl FnOnce(&Path) -> Option<Measured>,
) -> Installation {
    let Some((path, launcher)) = package(root) else {
        return if sandboxed {
            Installation::Sandboxed
        } else {
            Installation::Missing
        };
    };
    let Ok(program) = FileStamp::read(&path) else {
        return Installation::Updating(None);
    };
    let measured = match previous {
        Installation::Present(known) if known.program == program => known.measured.clone(),
        _ => match measure(&path) {
            Some(measured) => measured,
            None => return Installation::Updating(None),
        },
    };
    // A package manager may have replaced the file while it was read.
    if FileStamp::read(&path).ok().as_ref() != Some(&program) {
        return Installation::Updating(Some(measured.version));
    }
    Installation::Present(InstalledBuild {
        version: measured.version.clone(),
        measured,
        launcher,
        program,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in super::super) fn measured(version: &str) -> Measured {
        Measured {
            version: version.into(),
            build_id: "47518e174e71fb41d63df8013dbe192ee96e93b7".into(),
        }
    }

    pub(in super::super) fn package_in(root: &Path, bytes: &[u8]) {
        let folder = root.join("opt/brave.com/brave");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("brave"), bytes).unwrap();
        fs::write(folder.join("brave-browser"), b"#!/bin/bash").unwrap();
    }

    #[test]
    fn an_unchanged_program_is_read_once_and_a_replaced_one_again() {
        let root = tempfile::tempdir().unwrap();
        let look = |previous: &Installation, version: Option<&str>| {
            observe_in(root.path(), previous, false, |_| {
                Some(measured(version.expect("unexpected inspection")))
            })
        };
        assert_eq!(look(&Installation::Checking, None), Installation::Missing);
        package_in(root.path(), b"first");
        let first = look(&Installation::Checking, Some("159.1.101.68"));
        assert_eq!(first.build(), Some("159.1.101.68"));
        assert_eq!(look(&first, None), first);
        package_in(root.path(), b"replaced");
        let next = look(&first, Some("159.1.101.70"));
        assert_eq!(next.build(), Some("159.1.101.70"));
        // The package manager is still writing the program.
        assert_eq!(
            observe_in(root.path(), &Installation::Checking, false, |_| None),
            Installation::Updating(None)
        );
        assert_eq!(
            observe_in(root.path(), &Installation::Checking, false, |program| {
                fs::write(program, b"replaced meanwhile").unwrap();
                Some(measured("159.1.101.70"))
            }),
            Installation::Updating(Some("159.1.101.70".into()))
        );
    }

    #[test]
    fn each_package_uses_its_own_launcher_and_a_sandboxed_brave_is_named() {
        let root = tempfile::tempdir().unwrap();
        let look = |sandboxed| {
            observe_in(root.path(), &Installation::Checking, sandboxed, |_| {
                Some(measured("159.1.101.68"))
            })
        };
        assert_eq!(look(true), Installation::Sandboxed);
        let arch = root.path().join("opt/brave-bin");
        fs::create_dir_all(&arch).unwrap();
        fs::write(arch.join("brave"), b"program").unwrap();
        let launcher = |installation| match installation {
            Installation::Present(build) => build.launcher,
            other => panic!("unexpected installation {other:?}"),
        };
        assert_eq!(launcher(look(true)), arch.join("brave"));
        fs::create_dir_all(root.path().join("usr/bin")).unwrap();
        fs::write(root.path().join("usr/bin/brave"), b"#!/usr/bin/env bash").unwrap();
        assert_eq!(launcher(look(false)), root.path().join("usr/bin/brave"));
        package_in(root.path(), b"program");
        assert!(launcher(look(false)).ends_with("brave.com/brave/brave-browser"));
    }
}
