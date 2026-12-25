//! Read-only identity evidence for an explicitly selected stock test image.
//! Assumes a trusted local directory and independently supplied expected hashes.
//! The owned stock controller can additionally measure its executable mappings.
use crate::host_state::{checked_directory, checked_regular_file};
use bms_compatibility::{inspect_reader, ImageIdentity};
use ring::digest;
#[cfg(feature = "isolated-tab-preview")]
use std::time::Instant;
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    mem::{size_of, zeroed},
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_ID_INFO,
    },
    System::Threading::QueryFullProcessImageNameW,
};

#[derive(PartialEq, Eq)]
enum FileId {
    /// 128-bit NTFS/ReFS file identifier (safe on Windows 11 Dev Drives / ReFS).
    Extended { volume: u64, id: [u8; 16] },
    /// 64-bit fallback for filesystems without `FileIdInfo` (e.g., FAT32/exFAT).
    Legacy { volume: u32, high: u32, low: u32 },
}

fn file_id(file: &File) -> io::Result<FileId> {
    let mut ext: FILE_ID_INFO = unsafe { zeroed() };
    // SAFETY: live read-only file handle and writable initialized FILE_ID_INFO.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut ext as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    } != 0
    {
        return Ok(FileId::Extended {
            volume: ext.VolumeSerialNumber,
            id: ext.FileId.Identifier,
        });
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: live read-only file handle and writable initialized structure.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(FileId::Legacy {
        volume: info.dwVolumeSerialNumber,
        high: info.nFileIndexHigh,
        low: info.nFileIndexLow,
    })
}

fn paths_match_windows(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('/', "\\");
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        s.trim_end_matches('\\').to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn open_read_only(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).share_mode(1).open(path)
}

pub(crate) struct PinnedFile {
    path: PathBuf,
    file: File,
    id: FileId,
}
impl PinnedFile {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let parent = path
            .parent()
            .ok_or_else(|| invalid("missing image directory"))?;
        checked_directory(parent).map_err(io::Error::other)?;
        checked_regular_file(path).map_err(io::Error::other)?;
        let file = open_read_only(path)?;
        let id = file_id(&file)?;
        if !file.metadata()?.is_file() {
            return Err(invalid("expected a regular file"));
        }
        let path = fs::canonicalize(path)?;
        Ok(Self { path, file, id })
    }

    #[cfg(feature = "isolated-tab-preview")]
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(feature = "isolated-tab-preview")]
    pub(crate) fn browser_identity(&mut self) -> io::Result<ImageIdentity> {
        self.file.seek(SeekFrom::Start(0))?;
        let size = self.file.metadata()?.len();
        inspect_reader(&mut self.file, size).map_err(io::Error::other)
    }

    #[cfg(feature = "isolated-tab-preview")]
    pub(crate) fn adapter_bytes(&mut self) -> io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(0))?;
        let size = self.file.metadata()?.len();
        if !(1..=64 * 1024 * 1024).contains(&size) {
            return Err(invalid("adapter image exceeds supported size"));
        }
        let mut bytes = vec![0; size as usize];
        self.file.read_exact(&mut bytes)?;
        let mut trailing = [0];
        if self.file.read(&mut trailing)? != 0 {
            return Err(invalid("adapter image changed during inspection"));
        }
        Ok(bytes)
    }

    pub(crate) fn verify_observed(&self, observed: &Path) -> io::Result<()> {
        if fs::canonicalize(observed)? != self.path {
            return Err(invalid("observed image path differs"));
        }
        let current = open_read_only(observed)?;
        if file_id(&current)? != self.id {
            return Err(invalid("observed file identity differs"));
        }
        Ok(())
    }

    pub(crate) fn verify_sha256(path: &Path, expected: [u8; 32]) -> io::Result<Self> {
        let mut image = Self::open(path)?;
        if sha256(&mut image.file)? != expected {
            return Err(invalid("executable SHA-256 mismatch"));
        }
        Ok(image)
    }

    #[cfg(feature = "regular-profile-preview")]
    pub(crate) fn sha256(&mut self) -> io::Result<[u8; 32]> {
        sha256(&mut self.file)
    }

    /// Check the pinned image against the kernel mapping and its executable bytes.
    #[cfg(feature = "isolated-tab-preview")]
    pub(crate) fn verify_mapping(
        &self,
        process: HANDLE,
        base: usize,
        deadline: Instant,
    ) -> io::Result<()> {
        let reader = open_read_only(self.path())?;
        if file_id(&reader)? != self.id {
            return Err(invalid("pinned module identity changed"));
        }
        crate::mapped_image::verify_executable(reader, process, base, deadline)
    }
}

fn sha256(file: &mut File) -> io::Result<[u8; 32]> {
    file.seek(SeekFrom::Start(0))?;
    let size = file.metadata()?.len();
    if size == 0 || size > 64 * 1024 * 1024 {
        return Err(invalid("launcher image exceeds supported size"));
    }
    let mut remaining = size;
    let mut context = digest::Context::new(&digest::SHA256);
    let mut buffer = [0u8; 64 * 1024];
    while remaining != 0 {
        let count = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..count])?;
        context.update(&buffer[..count]);
        remaining -= count as u64;
    }
    if file.read(&mut buffer[..1])? != 0 {
        return Err(invalid("launcher size changed during inspection"));
    }
    Ok(context
        .finish()
        .as_ref()
        .try_into()
        .expect("SHA-256 length"))
}

/// Expected identities are supplied by the trusted host, not mod metadata.
/// This pins two selected local files, not the entire Brave distribution.
pub struct StockImages {
    exe: PinnedFile,
    dll: PinnedFile,
}
impl StockImages {
    pub fn verify(
        exe: &Path,
        expected_exe_sha256: [u8; 32],
        dll: &Path,
        expected_dll: &ImageIdentity,
    ) -> io::Result<Self> {
        let same_parent = match (dll.parent().and_then(Path::parent), exe.parent()) {
            (Some(a), Some(b)) => paths_match_windows(a, b),
            _ => false,
        };
        if !exe
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("brave.exe"))
            || !dll
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("chrome.dll"))
            || !same_parent
        {
            return Err(invalid(
                "expected brave.exe and chrome.dll in its version directory",
            ));
        }
        let mut exe = PinnedFile::open(exe)?;
        if sha256(&mut exe.file)? != expected_exe_sha256 {
            return Err(invalid("launcher SHA-256 mismatch"));
        }
        let mut dll = PinnedFile::open(dll)?;
        if dll.path.parent().and_then(Path::parent) != exe.path.parent() {
            return Err(invalid(
                "expected brave.exe and chrome.dll in its version directory",
            ));
        }
        let size = dll.file.metadata()?.len();
        if size != expected_dll.size {
            return Err(invalid("browser DLL size mismatch"));
        }
        let identity = inspect_reader(&mut dll.file, size).map_err(io::Error::other)?;
        if &identity != expected_dll {
            return Err(invalid("browser DLL identity mismatch"));
        }
        Ok(Self { exe, dll })
    }

    pub(crate) fn verify_exe(&self, path: &Path) -> io::Result<()> {
        self.exe.verify_observed(path)
    }
    pub(crate) fn verify_dll(&self, path: &Path) -> io::Result<()> {
        self.dll.verify_observed(path)
    }
}

pub(crate) fn process_image_path(process: HANDLE) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 32_768];
    let mut len = buffer.len() as u32;
    // SAFETY: caller owns a live process handle; buffer is writable.
    if unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if len == 0 || len as usize >= buffer.len() {
        return Err(invalid("invalid process image path length"));
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..len as usize])))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_file_rejects_other_file_even_with_same_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("a");
        let b = temp.path().join("b");
        fs::write(&a, b"fixture").unwrap();
        fs::write(&b, b"fixture").unwrap();
        let pinned = PinnedFile::open(&a).unwrap();
        pinned.verify_observed(&a).unwrap();
        assert!(pinned.verify_observed(&b).is_err());
        assert!(fs::write(&a, b"changed").is_err());
    }

    #[cfg(feature = "isolated-tab-preview")]
    #[test]
    fn pinned_adapter_reads_are_repeatable() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("adapter.dll");
        let bytes = b"synthetic adapter fixture";
        fs::write(&path, bytes).unwrap();
        let expected = digest::digest(&digest::SHA256, bytes);
        let mut pinned =
            PinnedFile::verify_sha256(&path, expected.as_ref().try_into().unwrap()).unwrap();
        assert_eq!(pinned.adapter_bytes().unwrap(), bytes);
        assert_eq!(pinned.adapter_bytes().unwrap(), bytes);
    }

    #[test]
    fn rejects_wrong_launcher_hash_before_reading_dll() {
        let temp = tempfile::tempdir().unwrap();
        let exe = temp.path().join("brave.exe");
        fs::write(&exe, b"fixture").unwrap();
        let dll = temp.path().join("version").join("chrome.dll");
        let expected = ImageIdentity {
            codeview: bms_compatibility::CodeView {
                machine: 0x8664,
                pdb: "chrome.dll.pdb".into(),
                guid: "AB".repeat(16),
                age: 1,
            },
            size: 1,
            sha256: "CD".repeat(32),
        };
        assert_eq!(
            StockImages::verify(&exe, [0; 32], &dll, &expected)
                .err()
                .unwrap()
                .to_string(),
            "launcher SHA-256 mismatch"
        );
    }
}
