//! Windows-only, unmodified stock-browser smoke controller.
//! The job is assigned atomically at process creation and is not inherited as
//! a handle. Closing it terminates only processes in this owned job.
use crate::host_state::{checked_directory, checked_regular_file};
use crate::stock_identity::{process_image_path, StockImages};
use std::{
    ffi::OsStr,
    fs, io,
    mem::size_of,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_BAD_LENGTH, ERROR_NO_MORE_FILES, ERROR_PARTIAL_COPY, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W,
            TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
        },
        JobObjects::{
            CreateJobObjectW, IsProcessInJob, JobObjectBasicAccountingInformation,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
            TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Threading::{
            CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, GetProcessId,
            InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
            UpdateProcThreadAttribute, WaitForSingleObject, CREATE_SUSPENDED,
            EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
            PROC_THREAD_ATTRIBUTE_JOB_LIST, STARTUPINFOEXW,
        },
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
        PostMessageW, GW_OWNER, WM_CLOSE,
    },
};

#[cfg(feature = "isolated-tab-preview")]
pub(crate) mod peer_attestation;
#[cfg(feature = "isolated-tab-preview")]
mod runtime_tab_preview;
#[cfg(feature = "regular-profile-preview")]
pub use runtime_tab_preview::RegularBuildDigests;
#[cfg(feature = "isolated-tab-preview")]
pub use runtime_tab_preview::{
    InteractivePreviewControl, InteractivePreviewState, RuntimeTabPreview,
};

// Only the owned root's single visible, unowned Chromium window is eligible.
// Never inspect window titles or send messages to arbitrary desktop windows.
struct WindowSearch {
    pid: u32,
    candidate: windows_sys::Win32::Foundation::HWND,
    thread: u32,
    ambiguous: bool,
}

fn eligible_window(hwnd: windows_sys::Win32::Foundation::HWND, pid: u32) -> Option<u32> {
    let mut owner_pid = 0;
    // SAFETY: all Win32 queries are read-only; output buffers are initialized.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut owner_pid) };
    if thread == 0 || owner_pid != pid {
        return None;
    }
    if unsafe { IsWindowVisible(hwnd) } == 0 || !unsafe { GetWindow(hwnd, GW_OWNER) }.is_null() {
        return None;
    }
    let mut name = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    if len <= 0
        || !OsStr::new("Chrome_WidgetWin_1")
            .encode_wide()
            .eq(name[..len as usize].iter().copied())
    {
        return None;
    }
    Some(thread)
}

unsafe extern "system" fn find_owned_window(
    hwnd: windows_sys::Win32::Foundation::HWND,
    param: isize,
) -> i32 {
    // SAFETY: synchronous EnumWindows receives a valid mutable WindowSearch.
    let search = unsafe { &mut *(param as *mut WindowSearch) };
    if let Some(thread) = eligible_window(hwnd, search.pid) {
        if !search.candidate.is_null() {
            search.ambiguous = true;
        } else {
            search.candidate = hwnd;
            search.thread = thread;
        }
    }
    1
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: This owns a non-null handle returned by Win32.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct Attributes {
    _storage: Vec<usize>,
    raw: LPPROC_THREAD_ATTRIBUTE_LIST,
}
impl Attributes {
    fn new() -> io::Result<Self> {
        let mut bytes = 0usize;
        // SAFETY: The documented sizing call accepts null and writes bytes.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes);
        }
        if bytes == 0 || bytes > 64 * 1024 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let raw = storage.as_mut_ptr().cast();
        // SAFETY: Buffer is aligned, sized, and owned until Delete.
        if unsafe { InitializeProcThreadAttributeList(raw, 1, 0, &mut bytes) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            _storage: storage,
            raw,
        })
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: Initialized once; allocation remains alive through this call.
        unsafe {
            DeleteProcThreadAttributeList(self.raw);
        }
    }
}

fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut result: Vec<_> = value.encode_wide().collect();
    if result.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NUL in argument",
        ));
    }
    result.push(0);
    Ok(result)
}

/// Standard Windows quoting, including trailing backslashes before a quote.
fn quote(arg: &OsStr) -> io::Result<Vec<u16>> {
    let mut output = vec![b'"' as u16];
    let mut slashes = 0;
    for ch in arg.encode_wide() {
        match ch {
            0 => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "NUL in argument",
                ))
            }
            92 => slashes += 1,
            34 => {
                output.extend(std::iter::repeat_n(92, slashes * 2 + 1));
                output.push(ch);
                slashes = 0;
            }
            _ => {
                output.extend(std::iter::repeat_n(92, slashes));
                output.push(ch);
                slashes = 0;
            }
        }
    }
    output.extend(std::iter::repeat_n(92, slashes * 2));
    output.push(34);
    Ok(output)
}

fn command_line(exe: &Path, args: &[&OsStr]) -> io::Result<Vec<u16>> {
    let mut output = quote(exe.as_os_str())?;
    for arg in args {
        output.push(32);
        output.extend(quote(arg)?);
    }
    if output.len() >= 32_767 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "command line too long",
        ));
    }
    output.push(0);
    Ok(output)
}

struct OwnedJob {
    job: Handle,
    process: Handle,
    disposable: bool,
}
impl OwnedJob {
    #[cfg(any(test, feature = "isolated-tab-preview"))]
    fn spawn(exe: &Path, args: &[&OsStr], cwd: &Path) -> io::Result<Self> {
        Self::spawn_with_policy(exe, args, cwd, true, |_| Ok(()))
    }

    fn spawn_verified(
        exe: &Path,
        args: &[&OsStr],
        cwd: &Path,
        before_resume: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<Self> {
        Self::spawn_with_policy(exe, args, cwd, true, before_resume)
    }

    #[cfg(feature = "regular-profile-preview")]
    fn spawn_retained(exe: &Path, args: &[&OsStr], cwd: &Path) -> io::Result<Self> {
        Self::spawn_with_policy(exe, args, cwd, false, |_| Ok(()))
    }

    fn spawn_with_policy(
        exe: &Path,
        args: &[&OsStr],
        cwd: &Path,
        disposable: bool,
        before_resume: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<Self> {
        let application = wide(exe.as_os_str())?;
        let working = wide(cwd.as_os_str())?;
        let mut command = command_line(exe, args)?;
        // SAFETY: Unnamed, non-inheritable job. No global process enumeration.
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Handle(job);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        if disposable {
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        // SAFETY: Valid job handle and fully initialized structure.
        if unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let handles = [job.0];
        let attrs = Attributes::new()?;
        // SAFETY: Attribute value and backing storage live through CreateProcessW.
        // JOB_LIST assigns the process before it executes; failure aborts launch.
        if unsafe {
            UpdateProcThreadAttribute(
                attrs.raw,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                handles.as_ptr().cast(),
                size_of::<HANDLE>(),
                null_mut(),
                null(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attrs.raw;
        let mut process = PROCESS_INFORMATION::default();
        // SAFETY: Absolute explicit application path; mutable NUL-terminated
        // command; no inherited handles; initialized startup and output structs.
        if unsafe {
            CreateProcessW(
                application.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED,
                null(),
                working.as_ptr(),
                &startup.StartupInfo,
                &mut process,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let thread = Handle(process.hThread);
        let owned = Self {
            job,
            process: Handle(process.hProcess),
            disposable,
        };
        // Confirm kernel ownership and the reported executable before running.
        // On failure, dropping the private job also terminates the suspended child.
        let checked = (|| {
            owned.verify_owned()?;
            let observed = process_image_path(owned.process.0)?;
            if fs::canonicalize(&observed)? != fs::canonicalize(exe)? {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected root executable",
                ));
            }
            before_resume(&observed)?;
            Ok(())
        })();
        if let Err(error) = checked {
            // This process is still suspended: no browser has been launched.
            if !disposable {
                // SAFETY: terminate only our never-resumed launcher child.
                unsafe {
                    TerminateProcess(owned.process.0, 1);
                }
            }
            return Err(error);
        }
        // SAFETY: owned primary thread of the suspended process.
        let resumed = unsafe { ResumeThread(thread.0) };
        if resumed != 1 {
            if !disposable && resumed > 1 {
                // SAFETY: the owned primary thread has not started running.
                unsafe {
                    TerminateProcess(owned.process.0, 1);
                }
            }
            return Err(io::Error::other("unexpected root thread resume result"));
        }
        Ok(owned)
    }

    fn verify_owned(&self) -> io::Result<()> {
        let mut inside = 0;
        // SAFETY: both handles are owned and the result is writable.
        if unsafe { IsProcessInJob(self.process.0, self.job.0, &mut inside) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if inside == 0 || self.exit_code()?.is_some() {
            return Err(io::Error::other("root is not a live owned process"));
        }
        Ok(())
    }

    fn close_browser_window(&self, timeout: Duration) -> io::Result<()> {
        let start = Instant::now();
        loop {
            self.verify_owned()?;
            let pid = unsafe { GetProcessId(self.process.0) };
            if pid == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut search = WindowSearch {
                pid,
                candidate: null_mut(),
                thread: 0,
                ambiguous: false,
            };
            // SAFETY: callback is synchronous and observes only windows of pid.
            if unsafe {
                EnumWindows(
                    Some(find_owned_window),
                    (&mut search as *mut WindowSearch) as isize,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            if search.ambiguous {
                return Err(io::Error::other(
                    "multiple owned browser windows; close refused",
                ));
            }
            if !search.candidate.is_null() {
                self.verify_owned()?;
                if eligible_window(search.candidate, pid) != Some(search.thread) {
                    return Err(io::Error::other("owned window identity changed"));
                }
                // SAFETY: target was just checked against the live owned root.
                // WM_CLOSE requests normal application shutdown, not termination.
                if unsafe { PostMessageW(search.candidate, WM_CLOSE, 0, 0) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                return Ok(());
            }
            if start.elapsed() >= timeout {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "owned browser window not found",
                ));
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Read module names/paths for our live root only. No memory reads, addresses
    /// or pointers are returned. Snapshot identity is not mapped-byte attestation.
    fn browser_module(&self) -> io::Result<Option<PathBuf>> {
        self.verify_owned()?;
        // SAFETY: retained root handle is valid; no PID chosen by caller.
        let pid = unsafe { GetProcessId(self.process.0) };
        if pid == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: read-only Toolhelp module snapshot for this owned process.
        let snapshot =
            unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) };
        if snapshot == INVALID_HANDLE_VALUE {
            let error = io::Error::last_os_error();
            if matches!(error.raw_os_error(), Some(code) if code == ERROR_BAD_LENGTH as i32 || code == ERROR_PARTIAL_COPY as i32)
            {
                self.verify_owned()?;
                return Ok(None); // transient loader startup; bounded retry by caller
            }
            return Err(error);
        }
        let snapshot = Handle(snapshot);
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        // SAFETY: valid snapshot and initialized output structure.
        let mut more = unsafe { Module32FirstW(snapshot.0, &mut entry) };
        let mut result = None;
        let mut count = 0;
        while more != 0 {
            count += 1;
            if count > 4096 {
                return Err(io::Error::other("module snapshot exceeds limit"));
            }
            let end = entry
                .szModule
                .iter()
                .position(|&c| c == 0)
                .ok_or_else(|| io::Error::other("unterminated module name"))?;
            let name = std::ffi::OsString::from_wide(&entry.szModule[..end]);
            if name.eq_ignore_ascii_case("chrome.dll") {
                let end = entry
                    .szExePath
                    .iter()
                    .position(|&c| c == 0)
                    .ok_or_else(|| io::Error::other("unterminated module path"))?;
                if end == 0 || result.is_some() {
                    return Err(io::Error::other("ambiguous browser module"));
                }
                result = Some(PathBuf::from(std::ffi::OsString::from_wide(
                    &entry.szExePath[..end],
                )));
            }
            // SAFETY: same valid snapshot and writable entry.
            more = unsafe { Module32NextW(snapshot.0, &mut entry) };
        }
        let error = io::Error::last_os_error();
        if matches!(error.raw_os_error(), Some(code) if code == ERROR_BAD_LENGTH as i32 || code == ERROR_PARTIAL_COPY as i32)
        {
            self.verify_owned()?;
            return Ok(None);
        }
        if error.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
            return Err(error);
        }
        self.verify_owned()?;
        Ok(result)
    }

    fn wait_for_exit(&self, timeout: Duration) -> io::Result<u32> {
        let start = Instant::now();
        loop {
            if self.active_processes()? == 0 {
                if let Some(code) = self.exit_code()? {
                    return Ok(code);
                }
            }
            if start.elapsed() >= timeout {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "owned job did not exit",
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn finish(&self, timeout: Duration, stop_timeout: Duration) -> io::Result<StockExitOutcome> {
        match self.wait_for_exit(timeout) {
            Ok(code) => Ok(StockExitOutcome::Natural(code)),
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {
                let root_before_stop = self.exit_code()?;
                let owned_before_stop = self.active_processes()?;
                self.stop(stop_timeout)?;
                Ok(StockExitOutcome::Forced {
                    root_before_stop,
                    owned_before_stop,
                })
            }
            Err(error) => Err(error),
        }
    }

    fn active_processes(&self) -> io::Result<u32> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: Valid owned job and correctly sized writable structure.
        if unsafe {
            QueryInformationJobObject(
                self.job.0,
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(info.ActiveProcesses)
    }

    fn exit_code(&self) -> io::Result<Option<u32>> {
        // SAFETY: Owned process handle; zero-timeout poll.
        match unsafe { WaitForSingleObject(self.process.0, 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code = 0;
                // SAFETY: Process handle is valid and output is writable.
                if unsafe { GetExitCodeProcess(self.process.0, &mut code) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(code))
            }
            _ => Err(io::Error::last_os_error()),
        }
    }

    fn stop(&self, timeout: Duration) -> io::Result<()> {
        if !self.disposable {
            return Err(io::Error::other("regular browser job cannot be terminated"));
        }
        if self.active_processes()? != 0 {
            // SAFETY: This terminates only the private job, never a PID/name search.
            if unsafe { TerminateJobObject(self.job.0, 1) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let start = Instant::now();
        // Job accounting can reach zero before the root process handle signals,
        // and an in-flight child spawn can land right after the first terminate.
        while self.active_processes()? != 0 || self.exit_code()?.is_none() {
            if self.active_processes()? != 0 {
                // SAFETY: terminates only this private job object.
                let _ = unsafe { TerminateJobObject(self.job.0, 1) };
            }
            if start.elapsed() >= timeout {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "owned job did not drain",
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}

/// Chromium rejects `\\?\` verbatim prefixes in `--user-data-dir=` for normal
/// paths; strip it whenever the standard Win32 path fits below `MAX_PATH`.
fn strip_verbatim_for_chromium(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(stripped) = text.strip_prefix(r"\\?\") {
        if !stripped.starts_with("UNC\\") && stripped.len() < 248 {
            return PathBuf::from(stripped);
        }
    }
    path.to_path_buf()
}

/// Stock-only smoke session. The host selects an audited copied executable
/// and a trusted disposable workspace. No native adapter or user flags accepted.
pub struct StockSession {
    job: OwnedJob,
    profile: PathBuf,
}

/// Fixed modes; no caller-controlled browser arguments or personal profiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StockRunMode {
    Observe,
    Complete,
    Windowed,
}

/// Evidence from an explicit bounded wait and optional forced stop. A forced
/// result is never reported as graceful completion, even if the root exited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StockExitOutcome {
    Natural(u32),
    Forced {
        root_before_stop: Option<u32>,
        owned_before_stop: u32,
    },
}

impl StockSession {
    pub fn launch_headless(exe: &Path, profile_root: &Path) -> io::Result<Self> {
        Self::launch(exe, profile_root, StockRunMode::Observe)
    }

    fn launch_with_check(
        exe: &Path,
        profile_root: &Path,
        mode: StockRunMode,
        before_resume: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<Self> {
        let invalid = |e: crate::StateError| io::Error::new(io::ErrorKind::InvalidInput, e);
        let parent = exe.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "missing application directory")
        })?;
        checked_directory(parent).map_err(invalid)?;
        checked_regular_file(exe).map_err(invalid)?;
        if !exe
            .file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|s| s.eq_ignore_ascii_case("brave.exe"))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected brave.exe",
            ));
        }
        let profile_root = checked_directory(profile_root).map_err(invalid)?;
        // A new directory for each explicit test; never opens an existing profile.
        let profile = tempfile::Builder::new()
            .prefix("bms-stock-")
            .tempdir_in(profile_root)?
            .keep();
        let profile_for_flag = strip_verbatim_for_chromium(&profile);
        let mut profile_arg = std::ffi::OsString::from("--user-data-dir=");
        profile_arg.push(&profile_for_flag);
        let mut args = vec![
            &profile_arg,
            OsStr::new("--no-first-run"),
            OsStr::new("--no-default-browser-check"),
        ];
        if mode == StockRunMode::Windowed {
            args.push(OsStr::new("--disable-background-mode"));
            args.push(OsStr::new("--app=about:blank"));
        } else {
            args.push(OsStr::new("--headless=new"));
            if mode == StockRunMode::Complete {
                args.push(OsStr::new("--dump-dom"));
            }
            args.push(OsStr::new("about:blank"));
        }
        let job = OwnedJob::spawn_verified(exe, &args, parent, before_resume)?;
        Ok(Self { job, profile })
    }

    fn launch(exe: &Path, profile_root: &Path, mode: StockRunMode) -> io::Result<Self> {
        Self::launch_with_check(exe, profile_root, mode, |_| Ok(()))
    }

    pub fn profile(&self) -> &Path {
        &self.profile
    }
    pub fn active_processes(&self) -> io::Result<u32> {
        self.job.active_processes()
    }
    pub fn exit_code(&self) -> io::Result<Option<u32>> {
        self.job.exit_code()
    }

    /// Explicit forced shutdown for disposable smoke sessions, not graceful
    /// browser shutdown. The profile remains for inspection and manual cleanup.
    pub fn stop(&self, timeout: Duration) -> io::Result<()> {
        self.job.stop(timeout)
    }
}

/// Stock-only session held by the coordinator. Verified local files remain
/// pinned for its lifetime; there is no native activation authorization.
pub struct CheckedStockSession<'a> {
    session: StockSession,
    images: StockImages,
    mode: StockRunMode,
    _owner: std::marker::PhantomData<&'a mut crate::Coordinator>,
}

impl<'a> CheckedStockSession<'a> {
    pub(crate) fn launch(
        _owner: &'a mut crate::Coordinator,
        exe: &Path,
        images: StockImages,
        profile_root: &Path,
        mode: StockRunMode,
    ) -> io::Result<Self> {
        images.verify_exe(exe)?;
        // Verify the suspended root's pinned file identity before ResumeThread so
        // fast-exiting one-shot modes (e.g., Complete) cannot race post-resume checks.
        let session = StockSession::launch_with_check(exe, profile_root, mode, |observed| {
            images.verify_exe(observed)
        })?;
        Ok(Self {
            session,
            images,
            mode,
            _owner: std::marker::PhantomData,
        })
    }

    pub fn profile(&self) -> &Path {
        self.session.profile()
    }
    pub fn active_processes(&self) -> io::Result<u32> {
        self.session.active_processes()
    }

    /// Verify the loaded module's reported path against the pinned file.
    /// This does not inspect or certify mapped executable bytes.
    pub fn verify_browser_module(&self, timeout: Duration) -> io::Result<()> {
        let start = Instant::now();
        loop {
            if let Some(path) = self.session.job.browser_module()? {
                return self.images.verify_dll(&path);
            }
            if start.elapsed() >= timeout {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "browser module not observed",
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Observe natural exit without sending a termination signal.
    pub fn wait_for_exit(&self, timeout: Duration) -> io::Result<u32> {
        self.session.job.wait_for_exit(timeout)
    }

    /// Request a normal close of the verified, disposable stock window.
    /// Refuse headless modes, ambiguous windows, and failed module verification.
    pub fn request_window_close(&self, timeout: Duration) -> io::Result<()> {
        if self.mode != StockRunMode::Windowed {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a windowed stock session",
            ));
        }
        self.verify_browser_module(timeout)?;
        self.session.job.close_browser_window(timeout)
    }
    /// Wait for natural completion, then explicitly drain only this job on a
    /// timeout. Other errors remain errors. Never clears native recovery state.
    pub fn finish(
        &self,
        timeout: Duration,
        stop_timeout: Duration,
    ) -> io::Result<StockExitOutcome> {
        self.session.job.finish(timeout, stop_timeout)
    }
    pub fn stop(&self, timeout: Duration) -> io::Result<()> {
        self.session.stop(timeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quotes_backslashes_and_embedded_quotes() {
        let arg = OsStr::new("a b\\");
        assert_eq!(
            String::from_utf16(&quote(arg).unwrap()).unwrap(),
            "\"a b\\\\\""
        );
        let arg = OsStr::new("a\"b");
        assert_eq!(
            String::from_utf16(&quote(arg).unwrap()).unwrap(),
            "\"a\\\"b\""
        );
        assert!(quote(OsStr::new("a\0b")).is_err());
    }

    #[test]
    #[ignore = "only invoked as a child by the owned job test"]
    fn sleeping_child_fixture() {
        thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn owned_job_starts_and_drains_only_its_child() {
        let exe = std::env::current_exe().unwrap();
        let job = OwnedJob::spawn(
            &exe,
            &[
                OsStr::new("--ignored"),
                OsStr::new("--exact"),
                OsStr::new("stock_process::tests::sleeping_child_fixture"),
            ],
            exe.parent().unwrap(),
        )
        .unwrap();
        assert_eq!(job.active_processes().unwrap(), 1);
        assert_eq!(job.exit_code().unwrap(), None);
        job.stop(Duration::from_secs(10)).unwrap();
        assert_eq!(job.active_processes().unwrap(), 0);
        assert_eq!(job.exit_code().unwrap(), Some(1));
    }

    #[test]
    fn closing_job_handle_kills_owned_child_without_touching_other_job() {
        let exe = std::env::current_exe().unwrap();
        let args = [
            OsStr::new("--ignored"),
            OsStr::new("--exact"),
            OsStr::new("stock_process::tests::sleeping_child_fixture"),
        ];
        let first = OwnedJob::spawn(&exe, &args, exe.parent().unwrap()).unwrap();
        let second = OwnedJob::spawn(&exe, &args, exe.parent().unwrap()).unwrap();
        assert_eq!(first.exit_code().unwrap(), None);
        assert_eq!(second.exit_code().unwrap(), None);
        let OwnedJob { job, process, .. } = first;
        // Closing the last job handle uses the same kernel kill-on-close
        // mechanism as a host exit. Keep only the child handle to observe it.
        drop(job);
        // SAFETY: The child handle remains owned and valid.
        assert_eq!(
            unsafe { WaitForSingleObject(process.0, 10_000) },
            WAIT_OBJECT_0
        );
        assert_eq!(second.exit_code().unwrap(), None);
        second.stop(Duration::from_secs(10)).unwrap();
    }

    #[test]
    #[ignore = "only invoked as a child by the natural exit test"]
    fn completing_child_fixture() {}

    #[cfg(feature = "regular-profile-preview")]
    #[test]
    #[ignore = "only invoked by the retained job regression"]
    fn retained_child_fixture() {
        thread::sleep(Duration::from_millis(250));
        fs::write("regular-job-complete.pending", b"complete").unwrap();
        fs::rename("regular-job-complete.pending", "regular-job-complete").unwrap();
    }

    #[cfg(feature = "regular-profile-preview")]
    #[test]
    fn retained_job_refuses_termination_and_survives_controller_drop() {
        let directory = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        let job = OwnedJob::spawn_retained(
            &exe,
            &[
                OsStr::new("--ignored"),
                OsStr::new("--exact"),
                OsStr::new("stock_process::tests::retained_child_fixture"),
            ],
            directory.path(),
        )
        .unwrap();
        assert!(job.stop(Duration::from_secs(1)).is_err());
        drop(job);
        let marker = directory.path().join("regular-job-complete");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !marker.is_file() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(fs::read(marker).unwrap(), b"complete");
    }

    #[test]
    fn distinguishes_natural_completion_and_timeout_fallback() {
        let exe = std::env::current_exe().unwrap();
        let natural = OwnedJob::spawn(
            &exe,
            &[
                OsStr::new("--ignored"),
                OsStr::new("--exact"),
                OsStr::new("stock_process::tests::completing_child_fixture"),
            ],
            exe.parent().unwrap(),
        )
        .unwrap();
        assert_eq!(
            natural
                .finish(Duration::from_secs(10), Duration::from_secs(10))
                .unwrap(),
            StockExitOutcome::Natural(0)
        );
        let blocked = OwnedJob::spawn(
            &exe,
            &[
                OsStr::new("--ignored"),
                OsStr::new("--exact"),
                OsStr::new("stock_process::tests::sleeping_child_fixture"),
            ],
            exe.parent().unwrap(),
        )
        .unwrap();
        assert_eq!(
            blocked
                .finish(Duration::from_millis(10), Duration::from_secs(10))
                .unwrap(),
            StockExitOutcome::Forced {
                root_before_stop: None,
                owned_before_stop: 1
            }
        );
        assert_eq!(blocked.active_processes().unwrap(), 0);
    }
}
