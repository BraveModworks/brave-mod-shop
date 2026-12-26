//! Opt-in start at sign-in through the XDG autostart folder, which GNOME, KDE,
//! Xfce and other desktops read. Only an entry this manager wrote is changed.
use super::Install;
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const MARKER: &str = "X-BraveModworks-Autostart=1";
const MAX_ENTRY: u64 = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Disabled,
    Enabled,
    /// Written by something else; left alone.
    Foreign,
}

pub(crate) struct Entry {
    file: PathBuf,
    exec: String,
}

impl Entry {
    /// `None` when this copy isn't installed, or its path can't be written to
    /// a desktop entry without escaping rules desktops disagree on.
    pub(crate) fn new(config: &Path, identifier: &str, install: Install) -> Option<Self> {
        let (Install::Package(program) | Install::AppImage(program)) = install else {
            return None;
        };
        let program = program.to_str()?;
        if program
            .chars()
            .any(|c| c.is_control() || "\"`$\\%".contains(c))
        {
            return None;
        }
        Some(Self {
            file: config
                .join("autostart")
                .join(format!("{identifier}.desktop")),
            exec: format!("Exec=\"{program}\""),
        })
    }

    pub(crate) fn mode(&self) -> io::Result<Mode> {
        let info = match fs::symlink_metadata(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Mode::Disabled),
            info => info?,
        };
        if !info.is_file() || info.len() > MAX_ENTRY {
            return Ok(Mode::Foreign);
        }
        let mut text = Vec::new();
        fs::File::open(&self.file)?
            .take(MAX_ENTRY)
            .read_to_end(&mut text)?;
        let text = String::from_utf8_lossy(&text);
        let has = |wanted: &str| text.lines().any(|line| line.trim_end() == wanted);
        Ok(if !has(MARKER) {
            Mode::Foreign
        } else if has(&self.exec)
            && !has("Hidden=true")
            // Desktop settings switch an entry off by adding this line.
            && !has("X-GNOME-Autostart-enabled=false")
        {
            Mode::Enabled
        } else {
            Mode::Disabled
        })
    }

    pub(crate) fn set(&self, enabled: bool) -> io::Result<()> {
        if self.mode()? == Mode::Foreign {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if !enabled {
            return match fs::remove_file(&self.file) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        let folder = self.file.parent().ok_or(io::ErrorKind::NotFound)?;
        fs::create_dir_all(folder)?;
        let pending = self
            .file
            .with_extension(format!("{}.tmp", std::process::id()));
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending)
            .and_then(|mut file| {
                write!(
                    file,
                    "[Desktop Entry]\nType=Application\nName=BraveModworks\n{}\nIcon=BraveModworks\nTerminal=false\n{MARKER}\n",
                    self.exec
                )?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&pending, &self.file));
        if written.is_err() {
            let _ = fs::remove_file(&pending);
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(root: &Path, program: &str) -> Entry {
        Entry::new(
            root,
            "org.example.manager",
            Install::Package(program.into()),
        )
        .unwrap()
    }

    #[test]
    fn turns_on_and_off_without_leaving_files() {
        let root = crate::tests::scratch("autostart");
        let ours = entry(&root, "/usr/bin/Brave Modworks");
        assert_eq!(ours.mode().unwrap(), Mode::Disabled);
        ours.set(false).unwrap();
        for _ in 0..2 {
            ours.set(true).unwrap();
            assert_eq!(ours.mode().unwrap(), Mode::Enabled);
        }
        let text = fs::read_to_string(&ours.file).unwrap();
        assert!(text.contains("\nExec=\"/usr/bin/Brave Modworks\"\n"));
        assert_eq!(fs::read_dir(root.join("autostart")).unwrap().count(), 1);
        // The desktop's own settings switched it off, and an AppImage moved.
        fs::write(
            &ours.file,
            format!("{text}X-GNOME-Autostart-enabled=false\n"),
        )
        .unwrap();
        assert_eq!(ours.mode().unwrap(), Mode::Disabled);
        ours.set(true).unwrap();
        let moved = entry(&root, "/opt/manager");
        assert_eq!(moved.mode().unwrap(), Mode::Disabled);
        moved.set(true).unwrap();
        assert_eq!(moved.mode().unwrap(), Mode::Enabled);
        moved.set(false).unwrap();
        assert_eq!(fs::read_dir(root.join("autostart")).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn never_replaces_an_entry_it_did_not_write() {
        let root = crate::tests::scratch("autostart-foreign");
        let ours = entry(&root, "/usr/bin/manager");
        fs::create_dir(root.join("autostart")).unwrap();
        fs::write(&ours.file, b"[Desktop Entry]\nExec=other\n").unwrap();
        assert_eq!(ours.mode().unwrap(), Mode::Foreign);
        assert!(ours.set(true).is_err() && ours.set(false).is_err());
        assert!(fs::read_to_string(&ours.file).unwrap().contains("other"));
        fs::remove_file(&ours.file).unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), &ours.file).unwrap();
        assert_eq!(ours.mode().unwrap(), Mode::Foreign);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn needs_an_installed_copy_with_a_plain_path() {
        let new = |install| Entry::new(Path::new("/tmp"), "org.example", install);
        assert!(new(Install::Development).is_none());
        for path in ["/opt/a\"b", "/opt/a\nExec=b", "/opt/%u", "/opt/$HOME"] {
            assert!(new(Install::AppImage(path.into())).is_none());
        }
        assert!(new(Install::AppImage("/home/a b/M.AppImage".into())).is_some());
    }
}
