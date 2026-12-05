//! Read-only image and process identity checks for the isolated preview.
//! The caller retains the kernel process handle throughout verification.
use super::{Handle, OwnedJob};
use crate::stock_identity::{process_image_path, PinnedFile};
use std::{
    ffi::{OsStr, OsString},
    io,
    mem::size_of,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_BAD_LENGTH, ERROR_NO_MORE_FILES, ERROR_PARTIAL_COPY, HANDLE, INVALID_HANDLE_VALUE,
        WAIT_TIMEOUT,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W,
            TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
        },
        JobObjects::IsProcessInJob,
        Threading::{
            GetProcessId, OpenProcess, WaitForSingleObject, PROCESS_QUERY_INFORMATION,
            PROCESS_SYNCHRONIZE, PROCESS_VM_READ,
        },
    },
};

#[derive(Debug, PartialEq, Eq)]
struct Mapping {
    path: PathBuf,
    base: usize,
}

fn live(process: HANDLE) -> bool {
    // SAFETY: retained process handle; zero-timeout liveness query.
    unsafe { WaitForSingleObject(process, 0) == WAIT_TIMEOUT }
}

fn transient(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(code) if code == ERROR_BAD_LENGTH as i32 || code == ERROR_PARTIAL_COPY as i32)
}

fn wide_field(data: &[u16]) -> io::Result<OsString> {
    let end = data
        .iter()
        .position(|&word| word == 0)
        .filter(|&end| end != 0)
        .ok_or_else(|| io::Error::other("invalid module snapshot field"))?;
    Ok(OsString::from_wide(&data[..end]))
}

fn mapped_module(process: HANDLE, filename: &OsStr) -> io::Result<Option<Mapping>> {
    if !live(process) {
        return Err(io::Error::other("attested process exited"));
    }
    // SAFETY: read-only snapshot of the retained process identity.
    let pid = unsafe { GetProcessId(process) };
    if pid == 0 {
        return Err(io::Error::last_os_error());
    }
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) };
    if raw == INVALID_HANDLE_VALUE {
        let error = io::Error::last_os_error();
        return if transient(&error) && live(process) {
            Ok(None)
        } else {
            Err(error)
        };
    }
    let snapshot = Handle(raw);
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut more = unsafe { Module32FirstW(snapshot.0, &mut entry) };
    let mut result = None;
    let mut count = 0;
    while more != 0 {
        count += 1;
        if count > 4096 {
            return Err(io::Error::other("module snapshot exceeds limit"));
        }
        if wide_field(&entry.szModule)?.eq_ignore_ascii_case(filename) {
            let module = Mapping {
                path: PathBuf::from(wide_field(&entry.szExePath)?),
                base: entry.modBaseAddr as usize,
            };
            if module.base == 0 || result.replace(module).is_some() {
                return Err(io::Error::other("ambiguous image mapping"));
            }
        }
        more = unsafe { Module32NextW(snapshot.0, &mut entry) };
    }
    let error = io::Error::last_os_error();
    if !live(process) {
        return Err(io::Error::other("attested process exited"));
    }
    if transient(&error) {
        return Ok(None);
    }
    if error.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
        return Err(error);
    }
    Ok(result)
}

fn verify_program_mapping(
    process: HANDLE,
    pinned: &PinnedFile,
    deadline: Instant,
) -> io::Result<()> {
    let name = pinned
        .path()
        .file_name()
        .ok_or_else(|| io::Error::other("missing image name"))?;
    let observed = mapped_module(process, name)?
        .ok_or_else(|| io::Error::other("expected executable mapping is missing"))?;
    pinned.verify_observed(&observed.path)?;
    pinned.verify_mapping(process, observed.base, deadline)?;
    if mapped_module(process, name)? != Some(observed) || Instant::now() >= deadline {
        return Err(io::Error::other(
            "image mapping changed during verification",
        ));
    }
    Ok(())
}

pub(crate) struct PeerProcess {
    handle: Handle,
}

impl PeerProcess {
    pub(crate) fn open(pid: u32) -> io::Result<Self> {
        if pid == 0 {
            return Err(io::Error::other("missing peer process"));
        }
        // SAFETY: query, synchronization and read access only. No process mutation.
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = Handle(raw);
        if !live(handle.0) {
            return Err(io::Error::other("peer process exited"));
        }
        Ok(Self { handle })
    }

    pub(crate) fn live(&self) -> bool {
        live(self.handle.0)
    }

    pub(crate) fn verify_pinned_program(
        &self,
        expected: [u8; 32],
        deadline: Instant,
    ) -> io::Result<PinnedFile> {
        let path = process_image_path(self.handle.0)?;
        let program = PinnedFile::verify_sha256(&path, expected)?;
        verify_program_mapping(self.handle.0, &program, deadline)?;
        program.verify_observed(&process_image_path(self.handle.0)?)?;
        if !self.live() {
            return Err(io::Error::other("attested program exited"));
        }
        Ok(program)
    }
}

pub(super) fn live_in_job(job: &OwnedJob, process: &PeerProcess) -> io::Result<bool> {
    let mut inside = 0;
    // SAFETY: both handles are owned and the membership output is writable.
    if unsafe { IsProcessInJob(process.handle.0, job.job.0, &mut inside) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(inside != 0 && process.live())
}

pub(super) fn attest_browser(
    job: &OwnedJob,
    process: &PeerProcess,
    exe: &PinnedFile,
    browser: &PinnedFile,
    adapter: &PinnedFile,
    deadline: Instant,
) -> io::Result<()> {
    job.verify_owned()?;
    if !live_in_job(job, process)? {
        return Err(io::Error::other("peer is outside the owned preview job"));
    }
    let handle = process.handle.0;
    exe.verify_observed(&process_image_path(handle)?)?;
    for pinned in [exe, browser, adapter] {
        verify_program_mapping(handle, pinned, deadline)?;
    }
    if !live_in_job(job, process)? {
        return Err(io::Error::other("owned preview peer exited"));
    }
    exe.verify_observed(&process_image_path(handle)?)
}
