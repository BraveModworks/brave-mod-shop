//! The current user's Startup shortcut is the preference. Never resolve a
//! link, edit Brave's startup configuration or overwrite a foreign shortcut.
use super::{
    ops::{self, System},
    product, win,
};
use std::{
    io,
    os::windows::{ffi::OsStringExt, fs::MetadataExt},
    path::{Path, PathBuf},
};
use windows::{
    core::{Interface, HSTRING},
    Win32::{
        Storage::FileSystem::{MoveFileW, FILE_ATTRIBUTE_REPARSE_POINT},
        System::Com::{IPersistFile, STGM_READ},
        UI::Shell::{FOLDERID_Startup, SLGP_RAWPATH},
    },
};

const DESCRIPTION: &str = "BraveModworks Manager (Windows sign-in)";
const MANAGER: &str = "--start-at-sign-in";
pub(crate) const ORDERED: &str = "--open-brave-at-sign-in";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mode {
    Disabled,
    Manager,
    Ordered,
    Foreign,
}

pub(crate) struct Shortcut {
    path: PathBuf,
    target: PathBuf,
}

fn path(product: &ops::Product) -> io::Result<PathBuf> {
    Ok(win::known_folder(&FOLDERID_Startup)?.join(ops::link_name(product)))
}

pub(crate) fn installed(config: &tauri::Config) -> io::Result<Option<Shortcut>> {
    let product = product(config);
    let Some(dir) = win::Windows
        .entry(&product.name)?
        .and_then(|entry| entry.location)
    else {
        return Ok(None);
    };
    let target = std::env::current_exe()?;
    if !ops::same_path(&dir.join(&product.exe), &target) || !ops::installed_manager(&dir, &product)
    {
        return Ok(None);
    }
    Ok(Some(Shortcut {
        path: path(&product)?,
        target,
    }))
}

pub(crate) fn remove(product: &ops::Product, target: &Path) -> io::Result<bool> {
    let shortcut = Shortcut {
        path: path(product)?,
        target: target.to_owned(),
    };
    if matches!(shortcut.mode()?, Mode::Manager | Mode::Ordered) {
        shortcut.set(Mode::Disabled)?;
        return Ok(true);
    }
    Ok(false)
}

fn wide(text: &[u16]) -> std::ffi::OsString {
    std::ffi::OsString::from_wide(text.split(|c| *c == 0).next().unwrap_or_default())
}

fn inspect(link: &Path, target: &Path) -> io::Result<Mode> {
    let metadata = match link.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Mode::Disabled),
        Err(e) => return Err(e),
    };
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Ok(Mode::Foreign);
    }
    // SAFETY: all buffers are writable and scoped to the calls. GetPath
    // returns the stored target without invoking ShellLink::Resolve.
    win::with_shell_link(|shell| unsafe {
        if shell
            .cast::<IPersistFile>()?
            .Load(&HSTRING::from(link.as_os_str()), STGM_READ)
            .is_err()
        {
            return Ok(Mode::Foreign);
        }
        let mut stored = vec![0u16; 32768];
        let mut description = [0u16; 256];
        let mut args = [0u16; 256];
        shell.GetPath(&mut stored, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        shell.GetDescription(&mut description)?;
        shell.GetArguments(&mut args)?;
        if wide(&description) != DESCRIPTION || !ops::same_path(Path::new(&wide(&stored)), target) {
            return Ok(Mode::Foreign);
        }
        Ok(match wide(&args).to_str() {
            Some(MANAGER) => Mode::Manager,
            Some(ORDERED) => Mode::Ordered,
            _ => Mode::Foreign,
        })
    })
}

fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    // SAFETY: MoveFileW does not replace an existing destination.
    unsafe {
        MoveFileW(
            &HSTRING::from(from.as_os_str()),
            &HSTRING::from(to.as_os_str()),
        )
    }
    .map_err(win::io_error)
}

impl Shortcut {
    pub(crate) fn mode(&self) -> io::Result<Mode> {
        inspect(&self.path, &self.target)
    }

    pub(crate) fn set(&self, desired: Mode) -> io::Result<()> {
        let current = self.mode()?;
        if current == Mode::Foreign || desired == Mode::Foreign {
            return Err(io::Error::other(
                "Startup shortcut belongs to another application",
            ));
        }
        if current == desired {
            return Ok(());
        }
        let stage = tempfile::tempdir_in(self.path.parent().unwrap())?;
        let new = stage.path().join("new.lnk");
        if desired != Mode::Disabled {
            let args = if desired == Mode::Ordered {
                ORDERED
            } else {
                MANAGER
            };
            win::save_link(&new, &self.target, DESCRIPTION, args)?;
            if inspect(&new, &self.target)? != desired {
                return Err(io::Error::other("Unexpected shortcut"));
            }
        }
        let previous = stage.path().join("previous.lnk");
        if current != Mode::Disabled {
            move_new(&self.path, &previous)?;
        }
        let change = (|| {
            if current != Mode::Disabled && inspect(&previous, &self.target)? != current {
                return Err(io::Error::other("Startup shortcut changed"));
            }
            if desired != Mode::Disabled {
                move_new(&new, &self.path)?;
            }
            Ok(())
        })();
        if change.is_err() && current != Mode::Disabled && move_new(&previous, &self.path).is_err()
        {
            // A new occupant won the race. Preserve both files.
            let _ = stage.keep();
        }
        change
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    const NAME: &str = "test-manager.lnk";

    #[test]
    fn shortcut_round_trips_in_a_private_test_folder() {
        let root = tempfile::tempdir().unwrap();
        let link = Shortcut {
            path: root.path().join(NAME),
            target: std::env::current_exe().unwrap(),
        };
        assert_eq!(link.mode().unwrap(), Mode::Disabled);
        for mode in [Mode::Manager, Mode::Ordered, Mode::Disabled] {
            link.set(mode).unwrap();
            assert_eq!(link.mode().unwrap(), mode);
        }
    }

    #[test]
    fn foreign_shortcuts_survive_registration_and_removal() {
        let root = tempfile::tempdir().unwrap();
        let link = Shortcut {
            path: root.path().join(NAME),
            target: std::env::current_exe().unwrap(),
        };
        fs::write(&link.path, b"unrelated file").unwrap();
        assert!(link.set(Mode::Manager).is_err());
        assert_eq!(fs::read(&link.path).unwrap(), b"unrelated file");
        let other = root.path().join("another-manager.exe");
        for (target, description, args) in [
            (&link.target, DESCRIPTION, "--other"),
            (&link.target, DESCRIPTION, ""),
            (&other, DESCRIPTION, ORDERED),
            (&link.target, "Unrelated link", MANAGER),
        ] {
            win::save_link(&link.path, target, description, args).unwrap();
            let original = fs::read(&link.path).unwrap();
            assert_eq!(link.mode().unwrap(), Mode::Foreign);
            assert!(link.set(Mode::Manager).is_err());
            assert!(link.set(Mode::Disabled).is_err());
            assert_eq!(fs::read(&link.path).unwrap(), original);
        }
    }
}
