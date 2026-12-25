//! Native, user-operated image picker; no source paths or bytes are accepted
//! through IPC. The manager verifies the exact bundle and revision again.
use super::{status, with, Res, Status, Store};
#[cfg(any(not(windows), test))]
use std::fs;
use std::{io::Read, path::Path};
use tauri::State;
use tauri_plugin_dialog::DialogExt;

fn read_selected_image(path: &Path, limit: usize) -> Res<Vec<u8>> {
    if !path.is_absolute() {
        return Err("Choose a local image file.".into());
    }
    #[cfg(windows)]
    let file = win_file::open_regular(path, limit)?;
    #[cfg(not(windows))]
    let file = open_regular_unix(path, limit)?;

    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read selected image.")?;
    if bytes.len() > limit {
        return Err("Selected image exceeds the size limit.".into());
    }
    Ok(bytes)
}

#[cfg(not(windows))]
fn open_regular_unix(path: &Path, limit: usize) -> Res<fs::File> {
    let metadata = fs::symlink_metadata(path).map_err(|_| "Cannot read selected image.")?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > limit as u64 {
        return Err("Choose a regular image file within the size limit.".into());
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .open(path)
        .map_err(|_| "Cannot open selected image.")?;
    let metadata = file
        .metadata()
        .map_err(|_| "Cannot inspect selected image.")?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > limit as u64 {
        return Err("Choose a regular image file within the size limit.".into());
    }
    Ok(file)
}

#[cfg(windows)]
mod win_file {
    use super::Res;
    use std::{
        fs::{self, OpenOptions},
        mem::{size_of, zeroed},
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        path::{Component, Path, Prefix},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FileAttributeTagInfo, FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
    };

    const REPARSE_TAG_NAME_SURROGATE: u32 = 0x2000_0000;
    const IO_REPARSE_TAG_APPEXECLINK: u32 = 0x8000_001B;

    #[derive(PartialEq, Eq)]
    enum FileId {
        Extended { volume: u64, id: [u8; 16] },
        Legacy { volume: u32, high: u32, low: u32 },
    }

    fn is_redirect_tag(tag: u32) -> bool {
        tag == 0 || (tag & REPARSE_TAG_NAME_SURROGATE) != 0 || tag == IO_REPARSE_TAG_APPEXECLINK
    }

    fn attr_tag(file: &fs::File) -> Option<FILE_ATTRIBUTE_TAG_INFO> {
        let mut info: FILE_ATTRIBUTE_TAG_INFO = unsafe { zeroed() };
        // SAFETY: info is a valid FILE_ATTRIBUTE_TAG_INFO buffer for this live handle.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileAttributeTagInfo,
                &mut info as *mut _ as *mut _,
                size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
            )
        };
        (ok != 0).then_some(info)
    }

    fn file_id(file: &fs::File) -> Option<FileId> {
        let mut ext: FILE_ID_INFO = unsafe { zeroed() };
        // SAFETY: ext is a valid FILE_ID_INFO buffer for this live handle.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                &mut ext as *mut _ as *mut _,
                size_of::<FILE_ID_INFO>() as u32,
            )
        };
        if ok != 0 {
            return Some(FileId::Extended {
                volume: ext.VolumeSerialNumber,
                id: ext.FileId.Identifier,
            });
        }
        let mut legacy: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
        // SAFETY: legacy is a valid BY_HANDLE_FILE_INFORMATION buffer for this live handle.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut legacy) };
        (ok != 0).then_some(FileId::Legacy {
            volume: legacy.dwVolumeSerialNumber,
            high: legacy.nFileIndexHigh,
            low: legacy.nFileIndexLow,
        })
    }

    /// Opens a local regular file without following symlinks/junctions, while
    /// still allowing transparent Windows storage filters (OneDrive Cloud Files,
    /// Compact OS WOF, NTFS deduplication).
    pub(super) fn open_regular(path: &Path, limit: usize) -> Res<fs::File> {
        if !matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err("Choose a local image file.".into());
        }
        let raw = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|_| "Cannot open selected image.")?;
        let tag = attr_tag(&raw).ok_or("Cannot inspect selected image.")?;
        if tag.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return Err("Choose a regular image file within the size limit.".into());
        }
        let is_reparse = tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        if is_reparse && is_redirect_tag(tag.ReparseTag) {
            return Err("Choose a regular image file within the size limit.".into());
        }
        let meta = raw
            .metadata()
            .map_err(|_| "Cannot inspect selected image.")?;
        if !meta.is_file() || meta.len() > limit as u64 {
            return Err("Choose a regular image file within the size limit.".into());
        }
        if !is_reparse {
            return Ok(raw);
        }
        // Transparent filter reparse point (e.g. OneDrive placeholder or WOF):
        // re-open normally so the filter can hydrate/decompress, and confirm via
        // FileId while `raw` stays open that the path was not swapped to a link.
        let expected_id = file_id(&raw).ok_or("Cannot inspect selected image.")?;
        let hydrated = OpenOptions::new()
            .read(true)
            .open(path)
            .map_err(|_| "Cannot open selected image.")?;
        let hydrated_id = file_id(&hydrated).ok_or("Cannot inspect selected image.")?;
        if hydrated_id != expected_id {
            return Err("Choose a regular image file within the size limit.".into());
        }
        let hydrated_meta = hydrated
            .metadata()
            .map_err(|_| "Cannot inspect selected image.")?;
        if !hydrated_meta.is_file() || hydrated_meta.len() > limit as u64 {
            return Err("Choose a regular image file within the size limit.".into());
        }
        Ok(hydrated)
    }
}

#[tauri::command]
pub(super) async fn select_preview_image(
    app: tauri::AppHandle,
    s: State<'_, Store>,
    id: String,
    sha256: String,
    expected_revision: u64,
    key: String,
) -> Res<Option<Status>> {
    let limit = with(&s, |manager| {
        manager
            .form_image_limit(&id, &sha256, expected_revision, &key)
            .map_err(|error| error.to_string())
    })?;
    let Some(picked) = app
        .dialog()
        .file()
        .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|_| "Choose a local image file.")?;
    let source = read_selected_image(&path, limit)?;
    with(&s, |manager| {
        manager
            .configure_form_image(&id, &sha256, expected_revision, &key, &source)
            .map_err(|error| error.to_string())?;
        status(manager).map(Some)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_reads_bounded_regular_files_only() {
        let root = crate::tests::scratch("image-picker");
        let source = root.join("sample.png");
        fs::write(&source, b"synthetic").unwrap();
        assert_eq!(read_selected_image(&source, 9).unwrap(), b"synthetic");
        assert!(read_selected_image(&source, 8).is_err());
        assert!(read_selected_image(&root, 100).is_err());
        assert!(read_selected_image(Path::new("relative.png"), 100).is_err());
        fs::remove_file(source).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
