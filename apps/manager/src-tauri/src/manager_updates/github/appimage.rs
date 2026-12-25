//! Replace the running AppImage with a verified one. The new file is written
//! beside the old one and renamed over it, so there is always a complete copy.
use super::super::release::{Update, MAX_INSTALLER};
use crate::Res;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const FAIL: &str = "appUpdate.failed";

pub(super) struct Staged {
    pending: PathBuf,
    image: PathBuf,
}

impl Drop for Staged {
    fn drop(&mut self) {
        // Gone already once it replaced the old image.
        let _ = fs::remove_file(&self.pending);
    }
}

pub(super) fn stage(image: &Path, update: &Update, bytes: &[u8]) -> Res<Staged> {
    update.verify(bytes)?;
    let name = image.file_name().ok_or(FAIL)?.to_string_lossy();
    let staged = Staged {
        pending: image.with_file_name(format!(".{name}.{}.part", std::process::id())),
        image: image.to_owned(),
    };
    // Keep who may run it, and always let the owner.
    let mode = fs::metadata(image).map_err(|_| FAIL)?.permissions().mode() & 0o777;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&staged.pending)
        .map_err(|_| FAIL)?;
    file.write_all(bytes)
        .and_then(|()| file.set_permissions(fs::Permissions::from_mode(mode | 0o700)))
        .and_then(|()| file.sync_all())
        .map_err(|_| FAIL)?;
    Ok(staged)
}

impl Staged {
    fn replace(&self, update: &Update) -> Res<()> {
        let mut bytes = Vec::new();
        fs::File::open(&self.pending)
            .and_then(|file| file.take(MAX_INSTALLER as u64 + 1).read_to_end(&mut bytes))
            .map_err(|_| FAIL)?;
        update.verify(&bytes)?;
        fs::rename(&self.pending, &self.image).map_err(|_| FAIL.into())
    }

    pub(super) fn launch(self, update: &Update) -> Res<()> {
        self.replace(update)?;
        crate::linux::instance::release();
        let mut command = Command::new(&self.image);
        // The new image sets its own; these name this one's mount.
        for name in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
            command.env_remove(name);
        }
        command
            .stdin(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|_| FAIL.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manager_updates::release::test_update;

    const NEW: &[u8] = b"\x7fELF\x02\x01\x01\0AI\x02 new image";

    #[test]
    fn a_verified_image_replaces_the_old_one_and_can_run() {
        let root = crate::tests::scratch("appimage-update");
        let image = root.join("Brave Modworks.AppImage");
        fs::write(&image, b"old").unwrap();
        fs::set_permissions(&image, fs::Permissions::from_mode(0o755)).unwrap();
        let update = test_update(NEW);
        let staged = stage(&image, &update, NEW).unwrap();
        assert_eq!(fs::read(&image).unwrap(), b"old");
        staged.replace(&update).unwrap();
        drop(staged);
        assert_eq!(fs::read(&image).unwrap(), NEW);
        assert_eq!(
            fs::metadata(&image).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn anything_else_keeps_the_old_image() {
        let root = crate::tests::scratch("appimage-refused");
        let image = root.join("BraveModworks.AppImage");
        fs::write(&image, b"old").unwrap();
        let update = test_update(NEW);
        assert!(stage(&image, &update, b"\x7fELF\x02\x01\x01\0AI\x02 bad image").is_err());
        let staged = stage(&image, &update, NEW).unwrap();
        fs::write(&staged.pending, b"changed after the check").unwrap();
        assert!(staged.replace(&update).is_err());
        drop(staged);
        assert_eq!(fs::read(&image).unwrap(), b"old");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
