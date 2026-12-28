//! Match installed manager processes independently of their windows.
//! Hold the verified process handle through termination to avoid PID reuse.
use super::{ops, Failure};
use crate::signal;
use std::{
    fs, io,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Security::{EqualSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            GetCurrentProcess, GetProcessId, OpenProcess, OpenProcessToken,
            QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
        },
    },
};

fn snapshot() -> io::Result<Vec<PROCESSENTRY32W>> {
    // SAFETY: the snapshot and entry are owned; the entry size is required by Win32.
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let handle = OwnedHandle::from_raw_handle(handle);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut entries = Vec::new();
        let mut ok = Process32FirstW(handle.as_raw_handle(), &mut entry);
        while ok != 0 {
            entries.push(entry);
            ok = Process32NextW(handle.as_raw_handle(), &mut entry);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
            return Err(error);
        }
        Ok(entries)
    }
}

fn name(entry: &PROCESSENTRY32W) -> String {
    let end = entry
        .szExeFile
        .iter()
        .position(|&n| n == 0)
        .unwrap_or(entry.szExeFile.len());
    String::from_utf16_lossy(&entry.szExeFile[..end])
}

fn open(pid: u32, rights: u32) -> io::Result<OwnedHandle> {
    // SAFETY: a successful OpenProcess returns a new owned handle.
    unsafe {
        let handle = OpenProcess(rights, 0, pid);
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(OwnedHandle::from_raw_handle(handle))
        }
    }
}

fn image(handle: HANDLE) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let mut len = buffer.len() as u32;
    // SAFETY: the buffer is writable, and the handle remains valid.
    if unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error());
    }
    fs::canonicalize(PathBuf::from(std::ffi::OsString::from_wide(
        &buffer[..len as usize],
    )))
}

fn token_user(process: HANDLE) -> io::Result<Vec<usize>> {
    // SAFETY: the token is owned and the aligned buffer lives through the SID comparison.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut bytes = 0;
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            std::ptr::null_mut(),
            0,
            &mut bytes,
        );
        if bytes < std::mem::size_of::<TOKEN_USER>() as u32 || bytes > 65536 {
            return Err(io::Error::other("invalid process user information"));
        }
        let mut buffer = vec![0usize; (bytes as usize).div_ceil(std::mem::size_of::<usize>())];
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            bytes,
            &mut bytes,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(buffer)
    }
}

fn same_user(handle: HANDLE) -> io::Result<bool> {
    // SAFETY: successful token queries populate TOKEN_USER and SIDs in their live buffers.
    unsafe {
        let ours = token_user(GetCurrentProcess())?;
        let theirs = token_user(handle)?;
        let a = &*ours.as_ptr().cast::<TOKEN_USER>();
        let b = &*theirs.as_ptr().cast::<TOKEN_USER>();
        Ok(EqualSid(a.User.Sid, b.User.Sid) != 0)
    }
}

fn matching(pid: u32, exe: &Path, terminate: bool) -> Option<OwnedHandle> {
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    let rights = PROCESS_QUERY_LIMITED_INFORMATION
        | PROCESS_SYNCHRONIZE
        | if terminate { PROCESS_TERMINATE } else { 0 };
    let handle = open(pid, rights).ok()?;
    let actual = image(handle.as_raw_handle()).ok()?;
    if !ops::same_path(&actual, exe) || !same_user(handle.as_raw_handle()).ok()? {
        return None;
    }
    Some(handle)
}

pub(super) fn matches(pid: u32, exe: &Path) -> bool {
    matching(pid, exe, false).is_some()
}

fn candidates(exe: &Path, entries: &[PROCESSENTRY32W], terminate: bool) -> Vec<OwnedHandle> {
    let Some(file) = exe.file_name() else {
        return Vec::new();
    };
    entries
        .iter()
        .filter(|entry| file.eq_ignore_ascii_case(std::ffi::OsStr::new(&name(entry))))
        .filter_map(|entry| matching(entry.th32ProcessID, exe, terminate))
        .collect()
}

pub(super) fn has_matching(exe: &Path) -> io::Result<bool> {
    let exe = fs::canonicalize(exe)?;
    Ok(!candidates(&exe, &snapshot()?, false).is_empty())
}

fn quit_signals(exe: &Path, act: fn(&str) -> bool) -> io::Result<bool> {
    let exe = fs::canonicalize(exe)?;
    let answered = candidates(&exe, &snapshot()?, false)
        .iter()
        // SAFETY: the verified process handle stays open during the call.
        .map(|process| unsafe { GetProcessId(process.as_raw_handle()) })
        .filter(|&pid| act(&signal::quit_name(pid)))
        .count();
    Ok(answered > 0)
}

/// Whether a manager is open, with or without its window, and can quit itself.
pub(super) fn can_quit(exe: &Path) -> io::Result<bool> {
    quit_signals(exe, signal::heard)
}

/// Asks it to. Returns `false` for managers from before the notification area,
/// which quit when their window closes.
pub(super) fn request_quit(exe: &Path) -> io::Result<bool> {
    quit_signals(exe, signal::raise)
}

fn runtime_worker_running(entries: &[PROCESSENTRY32W]) -> bool {
    entries.iter().any(|entry| {
        let name = name(entry);
        ["bms-regular-host.exe", "Brave Stack Tabs Preview.exe"]
            .iter()
            .any(|worker| name.eq_ignore_ascii_case(worker))
    })
}

pub(super) fn native_preview_active() -> io::Result<bool> {
    Ok(runtime_worker_running(&snapshot()?))
}

/// The caller must have checked the registered installation and explicit
/// consent. Never terminate a browser, a runtime worker, or another edition.
pub(super) fn end_matching(exe: &Path) -> Result<(), Failure> {
    let fail = |e| Failure::new("check", "installer.closeFailed", e);
    let exe = fs::canonicalize(exe).map_err(fail)?;
    let entries = snapshot().map_err(fail)?;
    let handles = candidates(&exe, &entries, true);
    if handles.is_empty() {
        return Ok(());
    }
    // A native session must restore normally; recovery markers are never modified here.
    if native_preview_active().map_err(fail)? {
        return Err(super::native_busy());
    }
    terminate_verified(handles)
}

fn terminate_verified(handles: Vec<OwnedHandle>) -> Result<(), Failure> {
    let fail = |e| Failure::new("check", "installer.closeFailed", e);
    for handle in handles {
        // SAFETY: this live handle is bound to the verified process (not a reused PID).
        unsafe {
            let raw = handle.as_raw_handle();
            if WaitForSingleObject(raw, 0) != WAIT_OBJECT_0 && TerminateProcess(raw, 1) == 0 {
                let error = io::Error::last_os_error();
                if WaitForSingleObject(raw, 0) != WAIT_OBJECT_0 {
                    return Err(fail(error));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
