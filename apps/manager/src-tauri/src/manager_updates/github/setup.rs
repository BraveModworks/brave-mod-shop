//! Stage a verified setup under a fresh per-user cache directory. No path or
//! executable content is accepted from IPC.
use super::super::release::{Update, MAX_INSTALLER};
use crate::Res;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    process::Command,
};
use tauri::{AppHandle, Manager};

const REPARSE_POINT: u32 = 0x400;
const SHARE_READ: u32 = 1;
const OPEN_REPARSE_POINT: u32 = 0x00200000;

pub(super) struct Staged {
    dir: tempfile::TempDir,
}

fn check_parents(path: &Path) -> Res<()> {
    for parent in path.ancestors() {
        match fs::symlink_metadata(parent) {
            Ok(m) if m.is_dir() && m.file_attributes() & REPARSE_POINT == 0 => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err("appUpdate.failed".into()),
        }
    }
    Ok(())
}

pub(super) fn stage(app: &AppHandle, update: &Update, bytes: &[u8]) -> Res<Staged> {
    let cache = app.path().app_cache_dir().map_err(|_| "appUpdate.failed")?;
    stage_in(&cache, update, bytes)
}

fn stage_in(cache: &Path, update: &Update, bytes: &[u8]) -> Res<Staged> {
    let fail = "appUpdate.failed";
    update.verify(bytes)?;
    check_parents(cache)?;
    fs::create_dir_all(cache).map_err(|_| fail)?;
    check_parents(cache)?;
    let dir = tempfile::Builder::new()
        .prefix("manager-update-")
        .tempdir_in(cache)
        .map_err(|_| fail)?;
    check_parents(dir.path())?;
    let path = dir.path().join(update.asset_name());
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(&path)
        .map_err(|_| fail)?;
    file.write_all(bytes).map_err(|_| fail)?;
    file.sync_all().map_err(|_| fail)?;
    drop(file);
    Ok(Staged { dir })
}

impl Staged {
    fn open_verified(&self, update: &Update) -> Res<fs::File> {
        let fail = "appUpdate.failed";
        check_parents(self.dir.path())?;
        let path = self.dir.path().join(update.asset_name());
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&path)
            .map_err(|_| fail)?;
        let metadata = file.metadata().map_err(|_| fail)?;
        if !metadata.is_file()
            || metadata.file_attributes() & REPARSE_POINT != 0
            || metadata.len() != update.size() as u64
        {
            return Err(fail.into());
        }
        let mut bytes = Vec::new();
        (&mut file)
            .take(MAX_INSTALLER as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| fail)?;
        update.verify(&bytes)?;
        Ok(file)
    }

    pub(super) fn launch(self, update: &Update) -> Res<()> {
        let fail = "appUpdate.failed";
        let path = self.dir.path().join(update.asset_name());
        let file = self.open_verified(update)?;
        // Keep the read handle open through CreateProcess so the verified
        // installer cannot be replaced or modified during handoff.
        Command::new(&path)
            .arg("--install")
            .current_dir(self.dir.path())
            .spawn()
            .map_err(|_| fail)?;
        drop(file);
        // Setup needs its source EXE until it finishes. Preserve this unique
        // cache directory; failure paths above delete only their own stage.
        let _ = self.dir.keep();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manager_updates::release::test_update;

    #[test]
    fn staged_bytes_are_checked_again_and_locked_until_handoff() {
        let root = tempfile::tempdir().unwrap();
        let bytes = b"MZ synthetic setup";
        let update = test_update(bytes);
        let stage = stage_in(root.path(), &update, bytes).unwrap();
        let path = stage.dir.path().join(update.asset_name());
        let file = stage.open_verified(&update).unwrap();
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        drop(file);
        fs::write(&path, b"MZ modified! setup").unwrap();
        assert!(stage.open_verified(&update).is_err());
    }

    #[test]
    fn invalid_download_never_creates_setup() {
        let root = tempfile::tempdir().unwrap();
        let update = test_update(b"MZ expected");
        assert!(stage_in(root.path(), &update, b"MZ tampered").is_err());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }
}
