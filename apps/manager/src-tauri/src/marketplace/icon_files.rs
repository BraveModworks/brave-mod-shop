//! Reviewed listing icons kept on disk, so Discover and Installed draw them
//! without asking the service again. An icon's name is the digest of its
//! contents: it never goes stale, and a damaged file is simply not used.
use super::{parse_icon_path, valid_image_magic, MAX_ICON};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_FILES: usize = 128;

/// Whether `bytes` are exactly the icon that `path` names.
pub(super) fn matches(path: &str, bytes: &[u8]) -> bool {
    parse_icon_path(path).is_some_and(|(sha256, ext)| {
        bytes.len() <= MAX_ICON
            && valid_image_magic(bytes, ext)
            && format!("{:x}", Sha256::digest(bytes)) == sha256
    })
}

fn file(dir: &Path, path: &str) -> Option<PathBuf> {
    // A parsed path is only a digest and a known extension.
    let (sha256, ext) = parse_icon_path(path)?;
    Some(dir.join(format!("{sha256}.{ext}")))
}

pub(super) fn read(dir: &Path, path: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(file(dir, path)?)
        .ok()?
        .take(MAX_ICON as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    matches(path, &bytes).then_some(bytes)
}

/// Best effort: without the file, the icon is downloaded again next time.
pub(super) fn write(dir: &Path, path: &str, bytes: &[u8]) {
    let Some(target) = file(dir, path) else {
        return;
    };
    if fs::create_dir_all(dir).is_ok() {
        make_room(dir);
        let _ = fs::write(target, bytes);
    }
}

fn make_room(dir: &Path) {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| parse_icon_path(&format!("/media/{name}")).is_some())
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    if files.len() < MAX_FILES {
        return;
    }
    files.sort_unstable();
    for (_, oldest) in files.iter().take(files.len() + 1 - MAX_FILES) {
        let _ = fs::remove_file(oldest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(n: u32) -> (String, Vec<u8>) {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend(n.to_le_bytes());
        (format!("/media/{:x}.png", Sha256::digest(&bytes)), bytes)
    }

    #[test]
    fn icons_are_reused_only_while_they_match_their_digest() {
        let root = crate::tests::scratch("icon-files");
        let dir = root.join("icons");
        let (path, bytes) = icon(1);
        assert_eq!(read(&dir, &path), None);
        write(&dir, &path, &bytes);
        assert_eq!(read(&dir, &path).as_deref(), Some(&bytes[..]));
        for damaged in [&bytes[..9], b"", b"<svg/>"] {
            fs::write(file(&dir, &path).unwrap(), damaged).unwrap();
            assert_eq!(read(&dir, &path), None);
        }
        for outside in ["/media/../secret.png", "/media/x.png", "C:\\icon.png"] {
            write(&dir, outside, &bytes);
            assert_eq!(read(&dir, outside), None);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_folder_stays_bounded_and_leaves_other_files_alone() {
        let root = crate::tests::scratch("icon-files-bound");
        fs::write(root.join("notes.txt"), b"mine").unwrap();
        for n in 0..MAX_FILES as u32 + 5 {
            let (path, bytes) = icon(n);
            write(&root, &path, &bytes);
        }
        assert_eq!(fs::read_dir(&root).unwrap().count(), MAX_FILES + 1);
        let (newest, bytes) = icon(MAX_FILES as u32 + 4);
        assert_eq!(read(&root, &newest), Some(bytes));
        assert!(root.join("notes.txt").is_file());
        fs::remove_dir_all(root).unwrap();
    }
}
