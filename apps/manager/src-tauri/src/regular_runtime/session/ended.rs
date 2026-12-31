//! How a browser session ended. Observation only: no process is signalled,
//! closed or attached to here.
//!
//! Native changes live in the memory of the browser the launcher started, so
//! they cannot outlive it. The launcher waits for that exact browser. Holding
//! both process handles separates "Brave was closed" from a crash or from a
//! controller that was lost while Brave is still open.
use super::super::recovery::{bounded_text, check_ancestors, pending_session};
use bms_supervisor::RuntimeTabPreview;
use std::{
    ffi::OsString,
    fs, io,
    mem::size_of,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::Child,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, FILETIME, HWND, INVALID_HANDLE_VALUE, LPARAM,
        WAIT_OBJECT_0,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            GetExitCodeProcess, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW,
            WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        },
    },
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
        },
    },
};

const LAUNCHER: &str = "Brave Stack Tabs Preview.exe";
const BROWSER: &str = "brave.exe";
const RECORD: &str = "browser-session";
const CRASHED: &str = "browser-crashed";
const HEADER: &str = "bmw-browser-session-v1";
const TRACE: &str = "native-drag-trace.log";
/// The adapter stops writing at 1 MiB, after a complete line.
const TRACE_LIMIT: u64 = 1024 * 1024 + 1024;
const SCOPE_READY: &str = "stack-sdk: scoped runtime ready";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Browser {
    Open,
    /// Closed by the user, by Windows signing out, or by a relaunch.
    Closed,
    /// Ended with an exception code.
    Crashed,
}

/// A process ID alone can be reused. Its creation time makes it exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    pid: u32,
    created: u64,
}

struct Process {
    handle: OwnedHandle,
    identity: Identity,
}

impl Process {
    fn open(pid: u32) -> io::Result<Self> {
        // SAFETY: query and wait rights only; success returns a new owned handle.
        let handle = unsafe {
            let raw = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            );
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(raw)
        };
        let mut times = [FILETIME::default(); 4];
        let [created, exit, kernel, user] = &mut times;
        // SAFETY: live handle and four writable FILETIME outputs.
        if unsafe { GetProcessTimes(handle.as_raw_handle(), created, exit, kernel, user) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let created = u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime);
        Ok(Self {
            handle,
            identity: Identity { pid, created },
        })
    }

    fn image(&self) -> io::Result<PathBuf> {
        let mut buffer = vec![0u16; 32_768];
        let mut len = buffer.len() as u32;
        // SAFETY: live handle and a writable buffer of the stated length.
        if unsafe {
            QueryFullProcessImageNameW(
                self.handle.as_raw_handle(),
                0,
                buffer.as_mut_ptr(),
                &mut len,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(OsString::from_wide(&buffer[..len as usize]).into())
    }

    /// `None` while the process runs.
    fn exit_code(&self) -> Option<u32> {
        let raw = self.handle.as_raw_handle();
        let mut code = 0;
        // SAFETY: live handle; zero-timeout query and a writable output.
        unsafe {
            (WaitForSingleObject(raw, 0) == WAIT_OBJECT_0
                && GetExitCodeProcess(raw, &mut code) != 0)
                .then_some(code)
        }
    }
}

/// Windows reports an unhandled exception as an NTSTATUS error, which has the
/// top bit set. Ordinary exits, relaunches and Task Manager use small codes.
fn is_crash(code: u32) -> bool {
    code & 0x8000_0000 != 0
}

fn children(parent: u32, name: &str) -> io::Result<Vec<u32>> {
    // SAFETY: a successful snapshot is a new owned handle; the entry size is
    // initialized as Win32 requires and the entry stays writable.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Vec::new();
        let mut more = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
        while more != 0 {
            let end = entry.szExeFile.iter().position(|&word| word == 0);
            let image = OsString::from_wide(&entry.szExeFile[..end.unwrap_or(0)]);
            if entry.th32ParentProcessID == parent && image.eq_ignore_ascii_case(name) {
                found.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot.as_raw_handle(), &mut entry);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
            return Err(error);
        }
        Ok(found)
    }
}

/// The only live child with this name. Windows keeps a dead parent's ID on its
/// children, so the parent must also be the older of the two.
fn only_child(parent: Identity, name: &str) -> io::Result<Process> {
    let mut matches = children(parent.pid, name)?
        .into_iter()
        .filter_map(|pid| Process::open(pid).ok())
        .filter(|child| child.identity.created >= parent.created);
    match (matches.next(), matches.next()) {
        (Some(child), None) => Ok(child),
        _ => Err(io::Error::other("expected one session process")),
    }
}

/// Both processes of a session. Neither is ever signalled.
pub(super) struct Watch {
    launcher: Process,
    browser: Process,
}

impl Watch {
    /// Find the launcher this session's controller started, and its browser.
    pub(super) fn attach(controller: &Child, directory: &Path) -> io::Result<Self> {
        let controller = Process::open(controller.id())?;
        let launcher = only_child(controller.identity, LAUNCHER)?;
        let expected = directory.join("host").join(LAUNCHER);
        if fs::canonicalize(launcher.image()?)? != fs::canonicalize(expected)? {
            return Err(io::Error::other("unexpected session launcher"));
        }
        let browser = only_child(launcher.identity, BROWSER)?;
        Ok(Self { launcher, browser })
    }

    pub(super) fn browser(&self) -> Browser {
        match (self.launcher.exit_code(), self.browser.exit_code()) {
            (Some(_), Some(code)) if is_crash(code) => Browser::Crashed,
            (Some(_), Some(_)) => Browser::Closed,
            _ => Browser::Open,
        }
    }

    /// Whether an open browser has only windows that the native layout refuses
    /// because of their screen's scaling.
    pub(super) fn scaled(&self) -> bool {
        let mut windows = Windows {
            pid: self.browser.identity.pid,
            dpi: Vec::new(),
        };
        // SAFETY: the callback borrows `windows` only during this synchronous call.
        unsafe { EnumWindows(Some(collect_dpi), &mut windows as *mut _ as LPARAM) };
        unsupported_scaling(&windows.dpi)
    }

    /// Lets the next manager start tell that this session is over, including
    /// after Windows shut down with mods turned on.
    pub(super) fn record(&self, directory: &Path) -> io::Result<()> {
        let [launcher, browser] = [self.launcher.identity, self.browser.identity];
        fs::write(
            directory.join(RECORD),
            format!(
                "{HEADER} {} {} {} {}",
                launcher.pid, launcher.created, browser.pid, browser.created
            ),
        )
    }
}

struct Windows {
    pid: u32,
    dpi: Vec<u32>,
}

unsafe extern "system" fn collect_dpi(hwnd: HWND, data: LPARAM) -> i32 {
    // SAFETY: EnumWindows calls synchronously with a pointer to our live state.
    unsafe {
        let windows = &mut *(data as *mut Windows);
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == windows.pid && IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() {
            windows.dpi.push(GetDpiForWindow(hwnd));
        }
    }
    1
}

/// Windows reports 0 for a window that is already gone.
fn unsupported_scaling(dpi: &[u32]) -> bool {
    !dpi.is_empty() && dpi.iter().all(|dpi| ![0, 96].contains(dpi))
}

/// Keep a crash visible until the user has acknowledged it.
pub(super) fn record_crash(directory: &Path) {
    let _ = fs::write(directory.join(CRASHED), b"");
}

fn gone(identity: Identity) -> bool {
    match Process::open(identity.pid) {
        Ok(process) => process.identity != identity || process.exit_code().is_some(),
        Err(error) => error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32),
    }
}

fn recorded(directory: &Path) -> io::Result<[Identity; 2]> {
    let text = bounded_text(&directory.join(RECORD), 128)?;
    let invalid = || io::Error::other("invalid session record");
    let fields = text
        .strip_prefix(HEADER)
        .and_then(|rest| rest.strip_prefix(' '))
        .ok_or_else(invalid)?
        .split(' ')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid())?;
    let &[launcher, launcher_created, browser, browser_created] = fields.as_slice() else {
        return Err(invalid());
    };
    let identity = |pid: u64, created| {
        Ok::<_, io::Error>(Identity {
            pid: u32::try_from(pid).map_err(|_| invalid())?,
            created,
        })
    };
    Ok([
        identity(launcher, launcher_created)?,
        identity(browser, browser_created)?,
    ])
}

/// Every recorded process of the pending session has exited.
pub(super) fn processes_gone(root: &Path) -> bool {
    pending_session(root).is_some_and(|directory| {
        check_ancestors(&directory).is_ok()
            && recorded(&directory).is_ok_and(|processes| processes.into_iter().all(gone))
    })
}

/// True only when the pending session did not end in a recorded crash and
/// every process that could hold its native changes has exited.
pub(super) fn previous_over(root: &Path) -> bool {
    let Some(directory) = pending_session(root) else {
        return false;
    };
    if check_ancestors(&directory).is_err()
        || !matches!(directory.join(CRASHED).symlink_metadata(),
            Err(error) if error.kind() == io::ErrorKind::NotFound)
    {
        return false;
    }
    match recorded(&directory) {
        Ok(processes) => processes.into_iter().all(gone),
        // Sessions from managers that kept no record: rely on the adapter's
        // own confirmation and on nothing that could hold changes running.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            bounded_text(&directory.join("host").join(TRACE), TRACE_LIMIT)
                .is_ok_and(|trace| trace.lines().any(|line| line.trim() == SCOPE_READY))
                && RuntimeTabPreview::require_regular_recovery_idle().is_ok()
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests;
