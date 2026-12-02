//! Task-owned synthetic files. Set their protected DACLs at creation time,
//! avoiding post-creation WRITE_DAC requirements on a non-elevated runner.
use super::{handle, require, wide, win, Local, TestResult};

mod permissions;
use std::{
    fs::{self, File},
    io::{self, Write},
    mem::size_of,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::GENERIC_WRITE,
    Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{CreateDirectoryW, CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL},
};

fn with_security<T>(
    sddl: &str,
    create: impl FnOnce(&SECURITY_ATTRIBUTES) -> TestResult<T>,
) -> TestResult<T> {
    let mut descriptor = null_mut();
    win(
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl).as_ptr(),
                1,
                &mut descriptor,
                null_mut(),
            )
        },
        "Convert security descriptor",
    )?;
    let _guard = Local(descriptor);
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    create(&attributes)
}

fn create_directory(path: &Path, sddl: &str) -> TestResult<()> {
    with_security(sddl, |attributes| {
        win(
            unsafe { CreateDirectoryW(wide(path).as_ptr(), attributes) },
            "Create protected fixture directory",
        )
    })
}

fn create_file(path: &Path, sddl: &str) -> TestResult<File> {
    with_security(sddl, |attributes| {
        let raw = unsafe {
            CreateFileW(
                wide(path).as_ptr(),
                GENERIC_WRITE,
                0,
                attributes,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        handle(raw, "Create protected fixture file").map(File::from)
    })
}

pub(super) struct Scratch {
    pub(super) dir: PathBuf,
    resolved: PathBuf,
    pub(super) exe: PathBuf,
    secret: PathBuf,
}

impl Scratch {
    pub(super) fn create(sid: &str, user: &str, suffix: &str) -> TestResult<Self> {
        let own = std::env::current_exe()?;
        let base = own.parent().ok_or("no executable directory")?;
        let worker = base.join("windows_worker_fixture.exe");
        require(worker.is_file(), "build both isolation examples first")?;
        let dir = base.join(format!("bms-isolation-{suffix}"));
        // Only the unique container receives RX on its directory and executable.
        // The secret is created without any package or All App Packages ACE.
        let owner = format!("D:P(A;;FA;;;{user})(A;;FA;;;SY)");
        let rx = format!("{owner}(A;;GRGX;;;{sid})");
        // Creation must fail if the randomly named directory already exists.
        create_directory(&dir, &rx)?;
        let resolved = fs::canonicalize(&dir)?;
        let s = Self {
            exe: dir.join("fixture.exe"),
            secret: dir.join("synthetic-secret.txt"),
            dir,
            resolved,
        };
        // Copy bytes only: never inherit the source executable's ACL or attributes.
        io::copy(&mut File::open(worker)?, &mut create_file(&s.exe, &rx)?)?;
        create_file(&s.secret, &owner)?
            .write_all(b"synthetic isolation fixture, not a credential")?;
        require(
            fs::read(&s.secret)? == b"synthetic isolation fixture, not a credential",
            "host cannot read its fixture",
        )?;
        Ok(s)
    }

    pub(super) fn verify_permissions(&self, sid: &str, user: &str) -> TestResult<()> {
        permissions::verify(&self.dir, user, Some(sid))?;
        permissions::verify(&self.exe, user, Some(sid))?;
        permissions::verify(&self.secret, user, None)
    }

    pub(super) fn finish(self) -> TestResult<()> {
        let dir = self.dir.clone();
        drop(self);
        require(
            matches!(fs::symlink_metadata(dir), Err(e) if e.kind() == io::ErrorKind::NotFound),
            "task-owned fixture cleanup failed",
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Only known files created inside this unique directory; no recursive deletion.
        if fs::symlink_metadata(&self.dir)
            .map_or(true, |m| !m.is_dir() || m.file_attributes() & 0x400 != 0)
            || fs::canonicalize(&self.dir).ok().as_ref() != Some(&self.resolved)
        {
            eprintln!("Isolation fixture directory changed; preserving it.");
            return;
        }
        for file in [&self.exe, &self.secret] {
            match fs::symlink_metadata(file) {
                Ok(m) if m.is_file() && m.file_attributes() & 0x400 == 0 => {
                    if fs::remove_file(file).is_err() {
                        eprintln!("Could not remove a task-owned isolation fixture.");
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                _ => {
                    eprintln!("Isolation fixture changed; preserving it.");
                    return;
                }
            }
        }
        if fs::remove_dir(&self.dir).is_err() {
            eprintln!("Could not remove task-owned isolation fixture directory.");
        }
    }
}
