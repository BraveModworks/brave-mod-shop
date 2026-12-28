//! Preflight for replacing a running manager. Prefer normal shutdown.

use super::ops::{self, Failure};
mod process;
use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    UI::WindowsAndMessaging::{
        EnumWindows, FlashWindow, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        PostMessageW, SetForegroundWindow, ShowWindowAsync, GW_OWNER, SW_RESTORE, WM_CLOSE,
    },
};

// A closed WebView window does not mean Windows has released its executable.
const RETRIES: usize = 120;
const POLL: Duration = Duration::from_millis(250);

struct MatchingWindows {
    exe: PathBuf,
    windows: Vec<(HWND, u32)>,
}

fn matches_image(pid: u32, exe: &Path) -> bool {
    process::matches(pid, exe)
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
    /// Open in a window or in the notification area, and able to close normally.
    Window,
    Background,
    NativeBusy,
    Locked,
}

fn occupancy(exe: &Path) -> io::Result<Occupancy> {
    let windows = matching_windows(exe);
    if matches!(&windows, Ok(Some(state)) if !state.windows.is_empty()) {
        return Ok(Occupancy::Window);
    }
    let locked = ops::in_use(exe)?;
    match windows {
        Ok(Some(_)) if process::can_quit(exe)? => Ok(Occupancy::Window),
        Ok(Some(_)) if process::has_matching(exe)? => Ok(Occupancy::Background),
        Ok(_) if locked => Ok(Occupancy::Locked),
        Ok(_) => Ok(Occupancy::Ready),
        // An exclusive file lock may also prevent canonicalizing the path.
        Err(e) if locked && ops::is_sharing_violation(&e) => Ok(Occupancy::Locked),
        Err(e) => Err(e),
    }
}

fn request_close(exe: &Path) -> io::Result<()> {
    if process::request_quit(exe)? {
        return Ok(());
    }
    close_matching_windows(exe, false)
}

/// The browser can display its own close-tabs confirmation. Bring only a
/// verified browser window forward, after the manager's restart consent.
/// Never accept or dismiss the browser's confirmation on the user's behalf.
#[cfg(feature = "regular-profile-dev")]
pub(crate) fn request_browser_close(exe: &Path) -> io::Result<()> {
    close_matching_windows(exe, true)
}

fn close_matching_windows(exe: &Path, attention: bool) -> io::Result<()> {
    let Some(state) = matching_windows(exe)? else {
        return Ok(());
    };
    for (hwnd, expected_pid) in state.windows {
        // SAFETY: recheck the owner immediately before sending a normal close request.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == expected_pid && matches_image(pid, &state.exe) {
                if attention {
                    // Best effort: Windows may deny foreground activation.
                    // Restore only a minimized window; do not resize others.
                    if IsIconic(hwnd) != 0 {
                        let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                    }
                    if SetForegroundWindow(hwnd) == 0 {
                        let _ = FlashWindow(hwnd, 1);
                    }
                }
                // Recheck identity after the attention request as well.
                let mut current_pid = 0;
                GetWindowThreadProcessId(hwnd, &mut current_pid);
                if current_pid == expected_pid && matches_image(current_pid, &state.exe) {
                    // A failed post is handled by the bounded wait and manual retry.
                    let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
            }
        }
    }
    Ok(())
}

/// Only the exact registered, non-redirected per-user executable may be ended.
pub(super) fn verify_end_target(
    target: &Path,
    source: &Path,
    filename: &str,
    registered: Option<&Path>,
    consent: bool,
) -> Result<(), Failure> {
    use std::os::windows::fs::MetadataExt;
    let fail = || Failure::new("check", "installer.closeCheckFailed", "");
    if !consent || registered.is_none() {
        return Err(fail());
    }
    // No junction or symbolic link can redirect end-process authority.
    for path in target.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let metadata = fs::symlink_metadata(path).map_err(|_| fail())?;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(fail());
        }
    }
    let canonical = fs::canonicalize(target).map_err(|_| fail())?;
    let registered =
        fs::canonicalize(registered.ok_or_else(fail)?.join(filename)).map_err(|_| fail())?;
    let source = fs::canonicalize(source).map_err(|_| fail())?;
    if !ops::same_path(&canonical, &registered)
        || ops::same_path(&canonical, &source)
        || !canonical
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(filename))
        || !canonical.is_file()
    {
        return Err(fail());
    }
    Ok(())
}

pub fn prepare_update(exe: &Path, close_running: bool, force_close: bool) -> Result<(), Failure> {
    if force_close {
        process::end_matching(exe)?;
        return wait_after_end(|| occupancy(exe), || thread::sleep(POLL), RETRIES);
    }
    prepare(
        close_running,
        || {
            let state = occupancy(exe)?;
            if cfg!(feature = "regular-profile-dev")
                && matches!(state, Occupancy::Window | Occupancy::Background)
                && process::native_preview_active()?
            {
                return Ok(Occupancy::NativeBusy);
            }
            Ok(state)
        },
        || request_close(exe),
        || thread::sleep(POLL),
        RETRIES,
    )
}

fn wait_after_end(
    mut probe: impl FnMut() -> io::Result<Occupancy>,
    mut wait: impl FnMut(),
    retries: usize,
) -> Result<(), Failure> {
    for _ in 0..retries {
        if probe().map_err(|e| Failure::new("check", "installer.closeCheckFailed", e))?
            == Occupancy::Ready
        {
            return Ok(());
        }
        wait();
    }
    match probe().map_err(|e| Failure::new("check", "installer.closeCheckFailed", e))? {
        Occupancy::Ready => Ok(()),
        Occupancy::Locked => Err(Failure::new("check", "installer.fileBusy", "")),
        _ => Err(Failure::new("check", "installer.closeFailed", "")),
    }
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
        Occupancy::NativeBusy => return Err(native_busy()),
        Occupancy::Background => {
            return Err(Failure::new("check", "installer.forceCloseRequired", ""))
        }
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
            Occupancy::NativeBusy => return Err(native_busy()),
            // Do not close a newly appeared window without a fresh choice.
            Occupancy::Window if !requested => {
                return Err(Failure::new("check", "installer.running", ""));
            }
            Occupancy::Background if !requested => {
                return Err(Failure::new("check", "installer.forceCloseRequired", ""));
            }
            _ => wait(),
        }
    }
    match probe().map_err(check_error)? {
        Occupancy::Ready => Ok(()),
        Occupancy::NativeBusy => Err(native_busy()),
        Occupancy::Window if requested => {
            Err(Failure::new("check", "installer.forceCloseRequired", ""))
        }
        Occupancy::Background => Err(Failure::new("check", "installer.forceCloseRequired", "")),
        Occupancy::Window => Err(Failure::new("check", "installer.running", "")),
        Occupancy::Locked => Err(Failure::new("check", "installer.fileBusy", "")),
    }
}

fn native_busy() -> Failure {
    Failure::new("check", "installer.nativeBusy", "")
}

#[cfg(test)]
mod tests;
