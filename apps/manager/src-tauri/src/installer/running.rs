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

// A closed WebView window does not mean Windows has released its executable.
const RETRIES: usize = 120;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Occupancy {
    Ready,
    Window,
    Locked,
}

fn occupancy(exe: &Path) -> io::Result<Occupancy> {
    let windows = matching_windows(exe);
    if matches!(&windows, Ok(Some(state)) if !state.windows.is_empty()) {
        return Ok(Occupancy::Window);
    }
    let locked = ops::in_use(exe)?;
    match windows {
        Ok(_) if locked => Ok(Occupancy::Locked),
        Ok(_) => Ok(Occupancy::Ready),
        // An exclusive file lock may also prevent canonicalizing the path.
        Err(e) if locked && ops::is_sharing_violation(&e) => Ok(Occupancy::Locked),
        Err(e) => Err(e),
    }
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
        || occupancy(exe),
        || request_close(exe),
        || thread::sleep(POLL),
        RETRIES,
    )
}

fn prepare(
    close_running: bool,
    mut probe: impl FnMut() -> io::Result<Occupancy>,
    close: impl FnOnce() -> io::Result<()>,
    mut wait: impl FnMut(),
    retries: usize,
) -> Result<(), Failure> {
    let check_error = |e| Failure::new("check", "installer.closeCheckFailed", e);
    let initial = probe().map_err(check_error)?;
    let requested = match initial {
        Occupancy::Ready => return Ok(()),
        Occupancy::Window if !close_running => {
            return Err(Failure::new("check", "installer.running", ""));
        }
        Occupancy::Window => {
            close().map_err(|e| Failure::new("check", "installer.closeFailed", e))?;
            true
        }
        Occupancy::Locked => false,
    };

    for _ in 0..retries {
        match probe().map_err(check_error)? {
            Occupancy::Ready => return Ok(()),
            // Do not close a newly appeared window without a fresh choice.
            Occupancy::Window if !requested => {
                return Err(Failure::new("check", "installer.running", ""));
            }
            _ => wait(),
        }
    }
    match probe().map_err(check_error)? {
        Occupancy::Ready => Ok(()),
        Occupancy::Window if requested => Err(Failure::new("check", "installer.closeFailed", "")),
        Occupancy::Window => Err(Failure::new("check", "installer.running", "")),
        Occupancy::Locked => Err(Failure::new("check", "installer.fileBusy", "")),
    }
}

#[cfg(test)]
mod tests;
