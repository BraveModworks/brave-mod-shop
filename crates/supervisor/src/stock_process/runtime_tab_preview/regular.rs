//! Local developer-only normal-profile activation. The installed browser is
//! not a disposable fixture. No profile contents are read or copied.
use super::{
    fixture::validate_version, InteractivePreviewControl, InteractivePreviewState, RunMode,
    RuntimeTabPreview,
};
use crate::host_state::{checked_directory, checked_regular_file};
use std::{
    fs, io,
    mem::size_of,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE},
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    },
};

/// Read process image names only. Refuse an existing Brave instance.
pub(super) fn require_closed_brave() -> io::Result<()> {
    require_closed(&["brave.exe"])
}

fn require_closed(names: &[&str]) -> io::Result<()> {
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful snapshot creation transfers the handle to us.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
    if more == 0 {
        return Err(io::Error::last_os_error());
    }
    for _ in 0..65536 {
        let end = entry
            .szExeFile
            .iter()
            .position(|&word| word == 0)
            .ok_or_else(|| io::Error::other("invalid process image name"))?;
        let name = std::ffi::OsString::from_wide(&entry.szExeFile[..end]);
        if names
            .iter()
            .any(|expected| name.eq_ignore_ascii_case(expected))
        {
            return Err(io::Error::other(
                "Exit Brave normally before enabling the regular-profile preview.",
            ));
        }
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
        if more == 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                Ok(())
            } else {
                Err(error)
            };
        }
    }
    Err(io::Error::other("process snapshot exceeds limit"))
}

pub(super) fn installed_application() -> io::Result<PathBuf> {
    let program_files = std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .ok_or_else(|| io::Error::other("Program Files location unavailable"))?;
    let application = PathBuf::from(program_files)
        .join("BraveSoftware")
        .join("Brave-Browser")
        .join("Application");
    checked_directory(&application).map_err(io::Error::other)
}

pub(super) fn validate_regular(root: &Path, version: &str) -> io::Result<PathBuf> {
    validate_version(version)?;
    let root = checked_directory(root).map_err(io::Error::other)?;
    let application = installed_application()?;
    if root.starts_with(&application)
        || application.starts_with(&root)
        || root.join("native-drag-trace.log").try_exists()?
    {
        return Err(io::Error::other(
            "regular preview requires a fresh dedicated host directory",
        ));
    }
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        match entry.file_name().to_str() {
            Some("runtime-state") => {
                checked_directory(&entry.path()).map_err(io::Error::other)?;
            }
            Some(
                "Brave Stack Tabs Preview.exe"
                | "native-module.dll"
                | "stack-tabs-preview.bmsdev"
                | "tab-policy.bmsdev"
                | ".bms-regular-preview",
            ) => {
                checked_regular_file(&entry.path()).map_err(io::Error::other)?;
            }
            _ => {
                return Err(io::Error::other(
                    "regular preview host directory contains unrelated files",
                ))
            }
        }
    }
    let marker = root.join(".bms-regular-preview");
    checked_regular_file(&marker).map_err(io::Error::other)?;
    if fs::metadata(&marker)?.len() != 0 {
        return Err(io::Error::other("invalid regular preview marker"));
    }
    Ok(root)
}

impl RuntimeTabPreview<'_> {
    /// Read-only preflight for the trusted manager. Existing browser processes
    /// are never forcibly closed or used as activation targets.
    pub fn require_regular_browser_closed() -> io::Result<()> {
        require_closed_brave()
    }

    /// Recovery is permitted only after Brave and the manager-owned workers
    /// have exited. No process is closed by this check.
    pub fn require_regular_recovery_idle() -> io::Result<()> {
        require_closed(&[
            "brave.exe",
            "bms-regular-host.exe",
            "Brave Stack Tabs Preview.exe",
        ])
    }

    /// Resolve the standard installed application without opening a profile.
    pub fn installed_regular_application() -> io::Result<PathBuf> {
        installed_application()
    }

    pub fn validate_regular_host(root: &Path, version: &str, state: &Path) -> io::Result<()> {
        let root = validate_regular(root, version)?;
        if state != root.join("runtime-state") {
            return Err(io::Error::other(
                "regular recovery state must stay inside its dedicated host",
            ));
        }
        require_closed_brave()
    }

    /// Explicit trusted-host opt-in, not exposed to the webview or a package.
    /// The registry must separately bind the regular-profile mode. Brave
    /// chooses its normal profile; only the newly launched owned browser may
    /// become the authenticated peer. A normal handoff never attaches.
    pub fn run_regular_profile_with_guard(
        &self,
        timeout: Duration,
        guard: &dyn Fn() -> io::Result<()>,
        control: &InteractivePreviewControl,
    ) -> io::Result<()> {
        Self::validate_regular_host(self.fixture_root, self.brave_version, self.state_directory)?;
        let session = control.begin()?;
        let startup_deadline = Instant::now() + Duration::from_secs(60);
        let check = || {
            control.check_before_activation()?;
            if matches!(
                control.state(),
                InteractivePreviewState::Starting | InteractivePreviewState::AwaitingScope
            ) && Instant::now() >= startup_deadline
            {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "regular preview startup expired",
                ));
            }
            guard()
        };
        let result = self.verify_inner(timeout, Some(&check), RunMode::Regular(control));
        session.finish(&result);
        result
    }
}
