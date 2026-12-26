//! Observe the supported install location without reading a browser profile.
//! File metadata triggers revalidation. It never authorizes activation.
use bms_supervisor::RuntimeTabPreview;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Installation {
    #[default]
    Checking,
    Missing,
    Updating(Option<String>),
    Present(InstalledBuild),
}

impl Installation {
    pub(super) fn build(&self) -> Option<&str> {
        match self {
            Self::Present(installed) => Some(&installed.version),
            Self::Updating(version) => version.as_deref(),
            Self::Checking | Self::Missing => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InstalledBuild {
    pub(super) version: String,
    exe: FileStamp,
    image: FileStamp,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct FileStamp {
    path: PathBuf,
    size: u64,
    created: u64,
    modified: u64,
}

impl FileStamp {
    fn read(path: PathBuf) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("expected a regular Brave image"));
        }
        Ok(Self {
            path,
            size: metadata.file_size(),
            created: metadata.creation_time(),
            modified: metadata.last_write_time(),
        })
    }
}

pub(super) fn observe(previous: &Installation) -> Installation {
    let Ok(application) = RuntimeTabPreview::installed_regular_application() else {
        return Installation::Missing;
    };
    observe_in(&application, previous, executable_version)
}

pub(super) fn observe_in(
    application: &Path,
    previous: &Installation,
    executable_version: impl FnOnce(&Path) -> Option<String>,
) -> Installation {
    let Ok(exe) = FileStamp::read(application.join("brave.exe")) else {
        return Installation::Updating(None);
    };
    let version = match previous {
        Installation::Present(previous) if previous.exe == exe => previous.version.clone(),
        _ => match executable_version(&exe.path) {
            Some(version) => version,
            None => return Installation::Updating(None),
        },
    };
    // Installers can leave old and newly created version directories behind.
    // Follow the executable's version and wait for its matching image only.
    let Ok(image) = FileStamp::read(application.join(&version).join("chrome.dll")) else {
        return Installation::Updating(Some(version));
    };
    if FileStamp::read(exe.path.clone()).ok().as_ref() != Some(&exe) {
        return Installation::Updating(None);
    }
    Installation::Present(InstalledBuild {
        version,
        exe,
        image,
    })
}

fn executable_version(path: &Path) -> Option<String> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let root = [b'\\' as u16, 0];
    let mut buffer_ptr = ptr::null_mut();
    let mut length = 0;
    // SAFETY: pathname and query are NUL-terminated. Windows writes within
    // the allocated buffer and returns a pointer valid while it is alive.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), ptr::null_mut());
        if size == 0 || size > 1024 * 1024 {
            return None;
        }
        let mut buffer = vec![0_u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, buffer.as_mut_ptr().cast()) == 0
            || VerQueryValueW(
                buffer.as_ptr().cast(),
                root.as_ptr(),
                &mut buffer_ptr,
                &mut length,
            ) == 0
            || buffer_ptr.is_null()
            || length < size_of::<VS_FIXEDFILEINFO>() as u32
        {
            return None;
        }
        let fixed: VS_FIXEDFILEINFO = ptr::read_unaligned(buffer_ptr.cast());
        if fixed.dwSignature != 0xfeef04bd {
            return None;
        }
        let (high, low) = (fixed.dwFileVersionMS, fixed.dwFileVersionLS);
        Some(format!(
            "{}.{}.{}.{}",
            high >> 16,
            high & 0xffff,
            low >> 16,
            low & 0xffff
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observes_executable_version_instead_of_newest_directory() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        fs::create_dir(dir.join("159.1.101.63")).unwrap();
        fs::create_dir(dir.join("160.1.102.1")).unwrap();
        fs::write(dir.join("brave.exe"), b"MZ exe").unwrap();
        let observed = observe_in(dir, &Installation::Checking, |_| {
            Some("159.1.101.63".into())
        });
        assert_eq!(
            observed,
            Installation::Updating(Some("159.1.101.63".into()))
        );
        fs::write(dir.join("159.1.101.63/chrome.dll"), b"MZ image").unwrap();
        let observed = observe_in(dir, &observed, |_| Some("159.1.101.63".into()));
        assert_eq!(observed.build(), Some("159.1.101.63"));
        assert_eq!(
            observe_in(dir, &observed, |_| panic!("unchanged executable")),
            observed
        );

        fs::write(dir.join("brave.exe"), b"MZ new executable").unwrap();
        let observed = observe_in(dir, &observed, |_| Some("160.1.102.1".into()));
        assert_eq!(observed, Installation::Updating(Some("160.1.102.1".into())));
    }
}
