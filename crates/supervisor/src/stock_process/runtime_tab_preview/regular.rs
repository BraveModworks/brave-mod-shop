//! Local developer-only normal-profile activation. The installed browser is
//! not a disposable fixture. No profile contents are read or copied.
use super::{
    fixture::validate_version, InteractivePreviewControl, InteractivePreviewState, RunMode,
    RuntimeTabPreview,
};
use crate::{
    host_state::{checked_directory, checked_regular_file},
    stock_identity::{process_image_path, PinnedFile},
};
use std::{
    fs, io,
    mem::size_of,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::Command,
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

fn has_named_process(names: &[&str]) -> io::Result<bool> {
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
            return Ok(true);
        }
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
        if more == 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                Ok(false)
            } else {
                Err(error)
            };
        }
    }
    Err(io::Error::other("process snapshot exceeds limit"))
}

fn require_closed(names: &[&str]) -> io::Result<()> {
    if has_named_process(names)? {
        return Err(io::Error::other(
            "Exit Brave normally before enabling the regular-profile preview.",
        ));
    }
    Ok(())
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

const STACK_PALETTE: &str = "bmw-stack-palette-v1.rgb";

// An optional companion contributes exactly four opaque RGB triples. Keep
// the approved file pinned until the regular session has fully retired.
fn stack_palette(root: &Path, digest: Option<[u8; 32]>) -> io::Result<Option<PinnedFile>> {
    let path = root.join(STACK_PALETTE);
    let Some(digest) = digest else {
        return match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            _ => Err(io::Error::other("unexpected stack palette")),
        };
    };
    checked_regular_file(&path).map_err(io::Error::other)?;
    if fs::metadata(&path)?.len() != 12 {
        return Err(io::Error::other("invalid stack palette size"));
    }
    let file = PinnedFile::verify_sha256(&path, digest)?;
    let bytes: [u8; 12] = fs::read(file.path())?
        .try_into()
        .map_err(|_| io::Error::other("invalid stack palette size"))?;
    let [surface, foreground, accent, accent_foreground] =
        [&bytes[..3], &bytes[3..6], &bytes[6..9], &bytes[9..]]
            .map(|rgb| format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]));
    let palette: bms_sdk::theme::ThemePolicy = serde_json::from_value(serde_json::json!({
        "schemaVersion": 1, "surface": surface, "foreground": foreground,
        "accent": accent, "accentForeground": accent_foreground,
    }))?;
    if palette.effective(false, false).is_none() {
        return Err(io::Error::other("invalid stack palette contrast"));
    }
    Ok(Some(file))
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
                | STACK_PALETTE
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

/// Digests of one installed build. Both files were pinned against changes
/// while they were read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegularBuildDigests {
    pub brave: [u8; 32],
    /// Hexadecimal, as reported by the image inspection.
    pub chrome: String,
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

    /// A process-name observation only. It never authorizes attachment.
    pub fn regular_browser_running() -> io::Result<bool> {
        has_named_process(&["brave.exe"])
    }

    /// Keep a read-only pin on the reviewed executable during a trusted
    /// manager's normal window-close request. No package supplies this path.
    pub fn with_regular_restart_target<T>(
        expected_exe: [u8; 32],
        action: impl FnOnce(&Path) -> io::Result<T>,
    ) -> io::Result<T> {
        let exe = installed_application()?.join("brave.exe");
        let _image = PinnedFile::verify_sha256(&exe, expected_exe)?;
        action(&exe)
    }

    /// Hash the installed browser's two reviewed images, in full. Compare the
    /// result before asking an existing stock browser to close. It never
    /// authorizes activation, which independently attests the mapped images.
    pub fn measure_regular_build(version: &str) -> io::Result<RegularBuildDigests> {
        validate_version(version)?;
        let application = installed_application()?;
        let mut exe = PinnedFile::open(&application.join("brave.exe"))?;
        let mut dll = PinnedFile::open(&application.join(version).join("chrome.dll"))?;
        Ok(RegularBuildDigests {
            brave: exe.sha256()?,
            chrome: dll.browser_identity()?.sha256,
        })
    }

    /// Reopen stock Brave after an authorized restart. No native grant,
    /// arguments, profile manipulation, or recovery acknowledgement.
    pub fn reopen_regular_stock(expected_exe: [u8; 32]) -> io::Result<()> {
        let application = installed_application()?;
        let exe = application.join("brave.exe");
        let image = PinnedFile::verify_sha256(&exe, expected_exe)?;
        Self::require_regular_recovery_idle()?;
        image.verify_observed(&exe)?;
        let mut child = Command::new(&exe).current_dir(application).spawn()?;
        match child.try_wait()? {
            Some(exit) if !exit.success() => Err(io::Error::other("stock launch failed")),
            Some(_) => Ok(()),
            None => image.verify_observed(&process_image_path(child.as_raw_handle())?),
        }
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
        self.run_regular_with_palette(timeout, guard, control, None)
    }

    /// The manager supplies a pin only after review of the complete set.
    pub fn run_regular_with_palette(
        &self,
        timeout: Duration,
        guard: &dyn Fn() -> io::Result<()>,
        control: &InteractivePreviewControl,
        palette_digest: Option<[u8; 32]>,
    ) -> io::Result<()> {
        Self::validate_regular_host(self.fixture_root, self.brave_version, self.state_directory)?;
        let _palette = stack_palette(self.fixture_root, palette_digest)?;
        let session = control.begin()?;
        let startup_deadline = Instant::now() + Duration::from_secs(60);
        let check = || {
            control.check_before_activation()?;
            check_startup_deadline(control.state(), startup_deadline, Instant::now())?;
            guard()
        };
        let result = self.verify_inner(timeout, Some(&check), RunMode::Regular(control));
        session.finish(&result);
        result
    }
}

// The authenticated activation exchange is bounded by the startup deadline.
// Once Ready is confirmed, await_interactive owns the separate bounded
// scope deadline. The signed lease and Stop reserve continue to apply.
fn check_startup_deadline(
    state: InteractivePreviewState,
    deadline: Instant,
    now: Instant,
) -> io::Result<()> {
    if matches!(
        state,
        InteractivePreviewState::Starting | InteractivePreviewState::Activating
    ) && now >= deadline
    {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "regular preview startup expired",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    #[test]
    fn optional_palette_requires_an_exact_contrasting_approved_file() {
        let root = tempfile::tempdir().unwrap();
        let host = root.path();
        let path = host.join(STACK_PALETTE);
        let pin = |bytes: &[u8]| -> Option<[u8; 32]> {
            Some(
                ring::digest::digest(&ring::digest::SHA256, bytes)
                    .as_ref()
                    .try_into()
                    .unwrap(),
            )
        };
        let valid = [16, 20, 33, 255, 255, 255, 99, 200, 247, 0, 0, 0];
        assert!(stack_palette(host, None).unwrap().is_none());
        assert!(stack_palette(host, pin(&valid)).is_err());
        for malformed in [&valid[..11], &[0; 12], &[0; 13]] {
            fs::write(&path, malformed).unwrap();
            assert!(stack_palette(host, pin(malformed)).is_err());
        }
        fs::write(&path, valid).unwrap();
        assert!(stack_palette(host, None).is_err());
        assert!(stack_palette(host, pin(&[1; 12])).is_err());
        let approved = stack_palette(host, pin(&valid)).unwrap();
        assert!(approved.is_some());
        assert!(fs::write(&path, [0; 12]).is_err());
    }

    #[test]
    fn startup_deadline_still_bounds_the_authenticated_exchange() {
        let deadline = Instant::now() + Duration::from_secs(60);
        for state in [
            InteractivePreviewState::Starting,
            InteractivePreviewState::Activating,
        ] {
            assert!(
                check_startup_deadline(state, deadline, deadline - Duration::from_millis(1))
                    .is_ok()
            );
            assert_eq!(
                check_startup_deadline(state, deadline, deadline)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::TimedOut
            );
        }
    }

    #[test]
    fn confirmed_activation_has_its_own_scope_budget() {
        let deadline = Instant::now() + Duration::from_secs(60);
        assert!(check_startup_deadline(
            InteractivePreviewState::AwaitingScope,
            deadline,
            deadline + Duration::from_secs(1)
        )
        .is_ok());
        assert!(check_startup_deadline(
            InteractivePreviewState::Running,
            deadline,
            deadline + Duration::from_secs(30)
        )
        .is_ok());
    }
}
