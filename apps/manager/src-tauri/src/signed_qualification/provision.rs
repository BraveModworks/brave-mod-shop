//! Host-only provisioning. The independently supplied pin and mirror never
//! originate in a webview request, marketplace listing or catalog.
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, Metadata},
    io::Read,
    path::{Component, Path, PathBuf},
};

const MAX_FILE: u64 = 1024 * 1024;
const MAX_MIRROR: u64 = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;

type Res<T> = Result<T, String>;

fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn regular(path: &Path, directory: bool) -> Res<()> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if linked(&meta) || (directory && !meta.is_dir()) || (!directory && !meta.is_file()) {
        return Err("Qualification requires regular files and directories.".into());
    }
    Ok(())
}

fn checked_path(path: &Path, directory: bool) -> Res<PathBuf> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return Err("Qualification requires explicit absolute host paths.".into());
    }
    regular(path, directory)?;
    for parent in path.ancestors().skip(1) {
        regular(parent, true)?;
    }
    fs::canonicalize(path).map_err(|e| e.to_string())
}

fn read_bounded(path: &Path, limit: u64) -> Res<Vec<u8>> {
    regular(path, false)?;
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return Err("Qualification file outside byte budget.".into());
    }
    Ok(bytes)
}

pub(super) fn root_pin(path: &Path, expected_sha256: &str) -> Res<Vec<u8>> {
    let path = checked_path(path, false)?;
    let bytes = read_bounded(&path, MAX_FILE)?;
    if format!("{:x}", Sha256::digest(&bytes)) != expected_sha256 {
        return Err("Independent test-root SHA-256 does not match.".into());
    }
    Ok(bytes)
}

pub(super) fn check_locations(store: &Path, pin: &Path, mirror: &Path) -> Res<()> {
    let store = checked_path(store, true)?;
    let pin = checked_path(pin, false)?;
    let mirror = checked_path(mirror, true)?;
    if store.file_name().and_then(|name| name.to_str()) != Some("signed-test-store") {
        return Err("Use a dedicated directory named signed-test-store.".into());
    }
    if pin.starts_with(&store)
        || mirror.starts_with(&store)
        || store.starts_with(&mirror)
        || pin.starts_with(&mirror)
    {
        return Err("Keep the dedicated signed store, root pin and mirror separate.".into());
    }
    Ok(())
}

/// Read only bounded regular files from the native host's mirror directory.
/// The existing catalog verifier owns all target/path/signature validation.
pub(super) fn mirror_files(path: &Path) -> Res<BTreeMap<String, Vec<u8>>> {
    let root = checked_path(path, true)?;
    let mut pending = vec![root.clone()];
    let mut files = BTreeMap::new();
    let mut seen = 0;
    let mut total = 0;
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            seen += 1;
            if seen > MAX_ENTRIES {
                return Err("Qualification mirror exceeds entry budget.".into());
            }
            let path = item.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if linked(&meta) {
                return Err("Qualification mirror contains a link.".into());
            }
            if meta.is_dir() {
                pending.push(path);
                continue;
            }
            let bytes = read_bounded(&path, MAX_FILE)?;
            total += bytes.len() as u64;
            if total > MAX_MIRROR {
                return Err("Qualification mirror exceeds byte budget.".into());
            }
            let name = path
                .strip_prefix(&root)
                .map_err(|e| e.to_string())?
                .to_str()
                .ok_or("Qualification mirror path is not UTF-8.")?
                .replace('\\', "/");
            if files.insert(name, bytes).is_some() {
                return Err("Duplicate qualification mirror path.".into());
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_digest_and_dedicated_mirror_locations_are_host_bound() {
        let dir = crate::tests::scratch("signed-qualification-provision");
        let store = dir.join("signed-test-store");
        let mirror = dir.join("mirror");
        let pin = dir.join("root.json");
        fs::create_dir(&store).unwrap();
        fs::create_dir_all(mirror.join("metadata")).unwrap();
        fs::write(&pin, b"independent root bytes").unwrap();
        fs::write(mirror.join("metadata/timestamp.json"), b"fixture metadata").unwrap();
        let digest = format!("{:x}", Sha256::digest(b"independent root bytes"));

        assert_eq!(
            root_pin(&pin, &digest).unwrap().as_slice(),
            b"independent root bytes"
        );
        assert!(root_pin(&pin, &"0".repeat(64)).is_err());
        assert!(check_locations(&store, &pin, &mirror).is_ok());
        assert!(check_locations(&mirror, &pin, &store).is_err());
        assert!(check_locations(&store, &mirror.join("metadata/timestamp.json"), &mirror).is_err());
        assert_eq!(
            mirror_files(&mirror).unwrap()["metadata/timestamp.json"].as_slice(),
            b"fixture metadata"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
