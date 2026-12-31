//! The real shortcuts, Apps entry and known folders for the current Windows user.

use super::ops::{Entry, EntryValue, Product, System};
use std::{
    io,
    path::{Path, PathBuf},
};
use windows::{
    core::{Interface, GUID, HSTRING},
    Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
        },
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink,
            KF_FLAG_DEFAULT,
        },
    },
};
use winreg::{enums::HKEY_CURRENT_USER, RegKey, RegValue};

/// Per-user entries here appear in Settings › Apps and Control Panel.
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

pub(super) fn io_error(e: windows::core::Error) -> io::Error {
    io::Error::other(e.message())
}

pub(super) fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    // SAFETY: the returned buffer is owned by us and freed once copied.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(io_error)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from).map_err(io::Error::other)
    }
}

/// The current user's Start menu Programs folder.
pub fn start_menu() -> io::Result<PathBuf> {
    known_folder(&FOLDERID_Programs)
}

pub fn desktop() -> io::Result<PathBuf> {
    known_folder(&FOLDERID_Desktop)
}

fn key_path(key: &str) -> String {
    format!(r"{UNINSTALL}\{key}")
}

fn not_found(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
}

pub struct Windows;

pub(super) fn with_shell_link<T>(
    action: impl FnOnce(IShellLinkW) -> windows::core::Result<T>,
) -> io::Result<T> {
    // SAFETY: the link is released before balancing COM initialization on this thread.
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).and_then(action);
        if init.is_ok() {
            CoUninitialize();
        }
        result.map_err(io_error)
    }
}

pub(super) fn save_link(
    link: &Path,
    target: &Path,
    description: &str,
    arguments: &str,
) -> io::Result<()> {
    // SAFETY: the strings live through each synchronous shell call.
    with_shell_link(|shell| unsafe {
        shell.SetArguments(&HSTRING::from(arguments))?;
        shell.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(dir) = target.parent() {
            shell.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        shell.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        shell.SetDescription(&HSTRING::from(description))?;
        shell
            .cast::<IPersistFile>()?
            .Save(&HSTRING::from(link.as_os_str()), true)
    })
}

impl System for Windows {
    /// Every value of the entry as it was, or `None` when there was no entry.
    type Snapshot = Option<Vec<(String, RegValue<'static>)>>;

    fn remove_startup(&self, product: &Product, target: &Path) -> io::Result<bool> {
        super::startup::remove(product, target)
    }

    fn shortcut(&self, link: &Path, target: &Path, description: &str) -> io::Result<()> {
        save_link(link, target, description, "")
    }

    fn entry(&self, key: &str) -> io::Result<Option<Entry>> {
        let entry = match RegKey::predef(HKEY_CURRENT_USER).open_subkey(key_path(key)) {
            Ok(k) => k,
            Err(e) if not_found(&e) => return Ok(None),
            Err(e) => return Err(e),
        };
        // Earlier NSIS builds stored the location in quotes.
        let location = entry
            .get_value::<String, _>("InstallLocation")
            .ok()
            .map(|l| PathBuf::from(l.trim_matches('"')))
            .filter(|l| !l.as_os_str().is_empty());
        Ok(Some(Entry {
            location,
            version: entry.get_value("DisplayVersion").ok(),
        }))
    }

    fn snapshot(&self, key: &str) -> io::Result<Self::Snapshot> {
        match RegKey::predef(HKEY_CURRENT_USER).open_subkey(key_path(key)) {
            Ok(k) => k.enum_values().collect::<io::Result<Vec<_>>>().map(Some),
            Err(e) if not_found(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn write_entry(&self, key: &str, values: &[(&str, EntryValue)]) -> io::Result<()> {
        // Replace the whole entry so values an earlier NSIS install wrote don't linger.
        self.delete_entry(key)?;
        let (entry, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(key_path(key))?;
        for (name, value) in values {
            match value {
                EntryValue::Text(text) => entry.set_value(name, text)?,
                EntryValue::Number(n) => entry.set_value(name, n)?,
            }
        }
        Ok(())
    }

    fn restore(&self, key: &str, snapshot: Self::Snapshot) -> io::Result<()> {
        self.delete_entry(key)?;
        if let Some(values) = snapshot {
            let (entry, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(key_path(key))?;
            for (name, value) in &values {
                entry.set_raw_value(name, value)?;
            }
        }
        Ok(())
    }

    fn delete_entry(&self, key: &str) -> io::Result<()> {
        match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(key_path(key)) {
            Err(e) if !not_found(&e) => Err(e),
            _ => Ok(()),
        }
    }
}

/// Resolves a Windows system executable under `%SystemRoot%` so `CreateProcess`
/// never falls back to searching the current directory or untrusted PATH entries.
pub fn system_exe(relative: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join(relative)
}

/// Attempts to restore and foreground an existing top-level window by title.
pub fn focus_existing_window(title: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    let wide: Vec<u16> = title.encode_utf16().chain([0]).collect();
    // SAFETY: wide is NUL-terminated and lives across FindWindowW.
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
        true
    }
}

/// A native message for problems found before the window can open.
pub fn message(title: &str, text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (title, text) = (wide(title), wide(text));
    // SAFETY: both buffers are NUL-terminated and outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
}

/// Holds a named mutex so only one setup/uninstall or manager window runs at a time.
pub struct SingleInstance(windows_sys::Win32::Foundation::HANDLE);

impl SingleInstance {
    pub fn acquire(identifier: &str) -> Option<Self> {
        Self::acquire_named(&format!("Local\\{identifier}.setup"))
    }

    pub fn acquire_named(mutex_name: &str) -> Option<Self> {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
            System::Threading::CreateMutexW,
        };
        let name: Vec<u16> = mutex_name.encode_utf16().chain([0]).collect();
        // SAFETY: the name is NUL-terminated; the handle is closed on drop or here.
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if handle.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return None;
            }
            Some(SingleInstance(handle))
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateMutexW and is closed once.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}
