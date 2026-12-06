//! Preflight for replacing a running manager. Never terminate a process.

use super::ops::{self, Failure};
use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM},
    System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, GW_OWNER,
        WM_CLOSE,
    },
};

const RETRIES: usize = 40;
const POLL: Duration = Duration::from_millis(250);

struct MatchingWindows {
    exe: PathBuf,
    windows: Vec<(HWND, u32)>,
}

fn process_image(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    // SAFETY: the query buffer is writable, and the handle is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = vec![0u16; 32768];
        let mut len = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut len);
        CloseHandle(process);
        (ok != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len as usize])))
    }
}

fn matches_image(pid: u32, exe: &Path) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    process_image(pid)
        .and_then(|image| fs::canonicalize(image).ok())
        .is_some_and(|image| image == exe)
}

unsafe extern "system" fn collect_window(hwnd: HWND, data: LPARAM) -> i32 {
    // SAFETY: EnumWindows calls synchronously with a pointer to our live state.
    unsafe {
        let state = &mut *(data as *mut MatchingWindows);
        if IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if matches_image(pid, &state.exe) {
                state.windows.push((hwnd, pid));
            }
        }
    }
    1
}

fn matching_windows(exe: &Path) -> io::Result<Option<MatchingWindows>> {
    let exe = match fs::canonicalize(exe) {
        Ok(path) => path,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut state = MatchingWindows {
        exe,
        windows: Vec::new(),
    };
    // SAFETY: the callback borrows state only during this synchronous call.
    let ok = unsafe { EnumWindows(Some(collect_window), &mut state as *mut _ as LPARAM) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Some(state))
}

fn is_running(exe: &Path) -> io::Result<bool> {
    // The lock also detects headless instances or other processes holding the EXE.
    Ok(ops::in_use(exe) || matching_windows(exe)?.is_some_and(|s| !s.windows.is_empty()))
}

fn request_close(exe: &Path) -> io::Result<()> {
    let Some(state) = matching_windows(exe)? else {
        return Ok(());
    };
    for (hwnd, expected_pid) in state.windows {
        // SAFETY: recheck the owner immediately before sending a normal close request.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == expected_pid && matches_image(pid, &state.exe) {
                // A failed post is handled by the bounded wait and manual retry.
                let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
    Ok(())
}

pub fn prepare_update(exe: &Path, close_running: bool) -> Result<(), Failure> {
    prepare(
        close_running,
        || is_running(exe),
        || request_close(exe),
        || thread::sleep(POLL),
        RETRIES,
    )
}

fn prepare(
    close_running: bool,
    mut running: impl FnMut() -> io::Result<bool>,
    close: impl FnOnce() -> io::Result<()>,
    mut wait: impl FnMut(),
    retries: usize,
) -> Result<(), Failure> {
    let check_error = |e| Failure::new("check", "installer.closeCheckFailed", e);
    if !running().map_err(check_error)? {
        return Ok(());
    }
    if !close_running {
        return Err(Failure::new("check", "installer.running", ""));
    }
    close().map_err(|e| Failure::new("check", "installer.closeFailed", e))?;
    for _ in 0..retries {
        if !running().map_err(check_error)? {
            return Ok(());
        }
        wait();
    }
    if running().map_err(check_error)? {
        return Err(Failure::new("check", "installer.closeFailed", ""));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn closed_app_needs_no_prompt_or_close_request() {
        assert!(prepare(
            false,
            || Ok(false),
            || panic!("unexpected close"),
            || panic!("unexpected wait"),
            3
        )
        .is_ok());
    }

    #[test]
    fn running_app_requires_explicit_consent() {
        let error = prepare(
            false,
            || Ok(true),
            || panic!("unexpected close"),
            || panic!("unexpected wait"),
            3,
        )
        .unwrap_err();
        assert_eq!(error.key, "installer.running");
    }

    #[test]
    fn consent_requests_close_once_and_waits_until_exit() {
        let closed = Cell::new(false);
        let requests = Cell::new(0);
        let result = prepare(
            true,
            || Ok(!closed.get()),
            || {
                requests.set(requests.get() + 1);
                Ok(())
            },
            || closed.set(true),
            3,
        );
        assert!(result.is_ok());
        assert_eq!(requests.get(), 1);
    }

    #[test]
    fn refusal_or_unresponsive_app_stops_after_bounded_wait() {
        let waits = Cell::new(0);
        let error = prepare(
            true,
            || Ok(true),
            || Ok(()),
            || waits.set(waits.get() + 1),
            3,
        )
        .unwrap_err();
        assert_eq!(error.key, "installer.closeFailed");
        assert_eq!(waits.get(), 3);
    }

    #[test]
    fn inability_to_check_is_not_permission_to_update() {
        let error = prepare(
            true,
            || Err(io::Error::other("cannot check")),
            || panic!("unexpected close"),
            || panic!("unexpected wait"),
            3,
        )
        .unwrap_err();
        assert_eq!(error.key, "installer.closeCheckFailed");
    }

    #[test]
    fn windows_sharing_violation_blocks_install_even_without_a_window() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir =
            std::env::temp_dir().join(format!("bms-installer-lock-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let exe = dir.join("test-manager.exe");
        let file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(&exe)
            .unwrap();
        let blocked = prepare_update(&exe, false);
        drop(file);
        let after_close = prepare_update(&exe, false);
        fs::remove_file(exe).unwrap();
        fs::remove_dir(dir).unwrap();
        assert_eq!(blocked.unwrap_err().key, "installer.running");
        assert!(after_close.is_ok());
    }
}
