//! Native, user-operated image picker; no source paths or bytes are accepted
//! through IPC. The manager verifies the exact bundle and revision again.
use super::{status, with, Res, Status, Store};
use std::{
    fs::{self, OpenOptions},
    io::Read,
    path::Path,
};
use tauri::State;
use tauri_plugin_dialog::DialogExt;

fn read_selected_image(path: &Path, limit: usize) -> Res<Vec<u8>> {
    if !path.is_absolute() {
        return Err("Choose a local image file.".into());
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err("Choose a local image file.".into());
        }
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| "Cannot read selected image.")?;
    if !regular(&metadata) || metadata.len() > limit as u64 {
        return Err("Choose a regular image file within the size limit.".into());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options
        .open(path)
        .map_err(|_| "Cannot open selected image.")?;
    let metadata = file
        .metadata()
        .map_err(|_| "Cannot inspect selected image.")?;
    if !regular(&metadata) || metadata.len() > limit as u64 {
        return Err("Choose a regular image file within the size limit.".into());
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read selected image.")?;
    if bytes.len() > limit {
        return Err("Selected image exceeds the size limit.".into());
    }
    Ok(bytes)
}

fn regular(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    metadata.is_file() && !metadata.file_type().is_symlink()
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
