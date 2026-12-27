//! The person's own Brave on Linux: whether it is open, asking it to close,
//! and starting it again. A close is the same request a shutdown sends; no
//! process is ever killed.
use super::{assets::Pins, install};
use crate::{linux::system_command, Res};
use rustix::{
    event::{poll, PollFd, PollFlags, Timespec},
    process::{pidfd_open, pidfd_send_signal, Pid, PidfdFlags, Signal},
};
use std::{
    fs, io,
    os::{
        fd::{AsFd, OwnedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

const PROC: &str = "/proc";

/// This manager closed Brave, so the next start owes the person their tabs.
static CLOSED: AtomicBool = AtomicBool::new(false);

fn invalid() -> io::Error {
    io::Error::other("unexpected process information")
}

/// One exact process. Its number can be reused; its start time makes it exact.
pub(super) struct Process {
    handle: OwnedFd,
    pub(super) pid: u32,
    pub(super) started: u64,
}

impl Process {
    pub(super) fn open(pid: u32) -> io::Result<Self> {
        let raw = i32::try_from(pid).ok().and_then(Pid::from_raw);
        let handle = pidfd_open(raw.ok_or_else(invalid)?, PidfdFlags::empty())?;
        Ok(Self {
            handle,
            pid,
            started: start_time(Path::new(PROC), pid)?,
        })
    }

    pub(super) fn gone(&self) -> bool {
        // A process handle becomes readable when its process ends.
        let mut handles = [PollFd::new(&self.handle, PollFlags::IN)];
        poll(&mut handles, Some(&Timespec::default())).is_ok_and(|ready| ready > 0)
    }
}

/// Clock ticks since the system started, field 22 of `stat`. The second field
/// is the program's name in parentheses and can itself contain anything.
fn start_time(proc: &Path, pid: u32) -> io::Result<u64> {
    let stat = fs::read(proc.join(pid.to_string()).join("stat"))?;
    let end = stat
        .iter()
        .rposition(|&byte| byte == b')')
        .ok_or_else(invalid)?;
    std::str::from_utf8(&stat[end + 1..])
        .ok()
        .and_then(|fields| fields.split_ascii_whitespace().nth(19)?.parse().ok())
        .ok_or_else(invalid)
}

/// The main process of an installed Brave with the regular profile. Brave with
/// its own `--user-data-dir` is a separate browser that this manager leaves alone.
fn is_regular(proc: &Path, pid: u32, programs: &[PathBuf]) -> bool {
    let process = proc.join(pid.to_string());
    let Ok(exe) = fs::read_link(process.join("exe")) else {
        return false;
    };
    // A package update replaces the file under a browser that is still open.
    let exe = exe.to_string_lossy();
    let exe = Path::new(exe.strip_suffix(" (deleted)").unwrap_or(&exe));
    programs.iter().any(|program| program == exe)
        && fs::read(process.join("cmdline")).is_ok_and(|line| {
            !line.split(|&byte| byte == 0).skip(1).any(|argument| {
                argument.starts_with(b"--type=") || argument.starts_with(b"--user-data-dir=")
            })
        })
}

fn regular_browsers(proc: &Path, programs: &[PathBuf]) -> io::Result<Vec<u32>> {
    Ok(fs::read_dir(proc)?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|&pid| is_regular(proc, pid, programs))
        .collect())
}

pub(super) fn running() -> io::Result<bool> {
    Ok(!regular_browsers(Path::new(PROC), &install::programs())?.is_empty())
}

pub(super) fn require_idle() -> io::Result<()> {
    if running()? {
        return Err(io::Error::other("Brave is still open"));
    }
    Ok(())
}

pub(super) fn request_close(_: Option<&Pins>) -> Res<()> {
    let (proc, programs) = (Path::new(PROC), install::programs());
    let close = || -> io::Result<()> {
        for pid in regular_browsers(proc, &programs)? {
            let Ok(process) = Process::open(pid) else {
                continue; // it has just closed
            };
            // The number was read before the process was held. Look again.
            if is_regular(proc, pid, &programs) && !process.gone() {
                pidfd_send_signal(process.handle.as_fd(), Signal::TERM)?;
                CLOSED.store(true, Ordering::Release);
            }
        }
        Ok(())
    };
    close().map_err(|_| "native.closeBrave".into())
}

pub(super) fn reopen(_: Option<&Pins>) -> Res<()> {
    install::launcher()
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        .and_then(|launcher| start(&launcher, None))
        .map_err(|_| "native.reopenFailed".into())
}

/// Moves the session from standard input, which Brave's launcher scripts
/// replace, to a descriptor they pass on. Then becomes the launcher.
const HAND_OVER: &str = r#"exec 3<&0 </dev/null; exec "$0" "$@""#;

/// Starts Brave through its own launcher, so its settings and the person's
/// flags apply. With a session, the reviewed adapter is loaded beside it.
pub(super) fn start(launcher: &Path, session: Option<(UnixStream, &Path)>) -> io::Result<()> {
    let mut command = match session {
        None => system_command(launcher),
        Some((socket, adapter)) => {
            let mut preload = adapter.as_os_str().to_owned();
            // The loader separates this list with spaces and colons.
            if preload
                .as_encoded_bytes()
                .iter()
                .any(|b| b" :\t\n".contains(b))
            {
                return Err(io::Error::other("unusable adapter path"));
            }
            if let Some(own) = std::env::var_os("LD_PRELOAD").filter(|own| !own.is_empty()) {
                preload.push(":");
                preload.push(own);
            }
            let mut command = system_command("/bin/sh");
            command
                .args(["-c", HAND_OVER])
                .arg(launcher)
                .env("LD_PRELOAD", preload)
                .env("BMW_ADAPTER_SESSION", "3")
                .stdin(Stdio::from(OwnedFd::from(socket)));
            command
        }
    };
    if CLOSED.swap(false, Ordering::AcqRel) {
        command.arg("--restore-last-session");
    }
    // Interrupting the manager in a terminal must not also interrupt Brave.
    let mut child = command.stdout(Stdio::null()).process_group(0).spawn()?;
    thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::symlink, process::Command, time::Duration};

    fn process(proc: &Path, pid: u32, exe: &str, arguments: &[&str]) {
        let dir = proc.join(pid.to_string());
        fs::create_dir(&dir).unwrap();
        symlink(exe, dir.join("exe")).unwrap();
        let line: String = arguments.iter().flat_map(|a| [a, "\0"]).collect();
        fs::write(dir.join("cmdline"), line).unwrap();
    }

    #[test]
    fn only_the_main_process_of_the_regular_profile_counts() {
        let proc = tempfile::tempdir().unwrap();
        let brave = "/opt/brave.com/brave/brave";
        let updated = format!("{brave} (deleted)");
        process(proc.path(), 10, brave, &[brave]);
        process(proc.path(), 11, brave, &[brave, "--type=renderer"]);
        process(
            proc.path(),
            12,
            brave,
            &[brave, "--user-data-dir=/tmp/other"],
        );
        process(proc.path(), 13, "/usr/bin/bash", &["bash", brave]);
        process(proc.path(), 14, "/opt/brave.com/brave-beta/brave", &[brave]);
        process(
            proc.path(),
            15,
            &updated,
            &[brave, "https://example.test/--type=x"],
        );
        fs::create_dir(proc.path().join("16")).unwrap(); // ended meanwhile
        fs::create_dir(proc.path().join("self")).unwrap();
        let mut found = regular_browsers(proc.path(), &[brave.into()]).unwrap();
        found.sort_unstable();
        assert_eq!(found, [10, 15]);
    }

    #[test]
    fn a_process_is_told_apart_and_seen_to_end() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let process = Process::open(child.id()).unwrap();
        let own = Process::open(std::process::id()).unwrap();
        assert!(process.started >= own.started && !process.gone());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(process.gone() && !own.gone());
        assert!(Process::open(child.id()).is_err());
    }

    #[test]
    fn a_program_name_cannot_disguise_the_start_time() {
        let proc = tempfile::tempdir().unwrap();
        fs::create_dir(proc.path().join("7")).unwrap();
        let fields: Vec<_> = (4..=52).map(|field| field.to_string()).collect();
        let stat = format!("7 (odd) S 1 2 3) S {}", fields.join(" "));
        fs::write(proc.path().join("7/stat"), stat).unwrap();
        assert_eq!(start_time(proc.path(), 7).unwrap(), 22);
    }

    /// Stands in for Brave's launcher: replaces its standard streams, then
    /// proves the session still arrives and the adapter is named first.
    #[test]
    fn the_session_reaches_brave_through_its_launcher() {
        use std::{io::Read, os::unix::fs::PermissionsExt};
        let root = tempfile::tempdir().unwrap();
        let launcher = root.path().join("brave-browser");
        fs::write(
            &launcher,
            "#!/bin/bash\nexec </dev/null\nexec > >(exec cat)\n\
             printf '%s %s' \"$BMW_ADAPTER_SESSION\" \"$LD_PRELOAD\" >&3\n",
        )
        .unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o700)).unwrap();
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        ours.set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let adapter = root.path().join("absent.so");
        start(&launcher, Some((theirs, &adapter))).unwrap();
        let mut text = String::new();
        ours.read_to_string(&mut text).unwrap();
        assert!(
            text.starts_with(&format!("3 {}", adapter.display())),
            "{text}"
        );

        let (_ours, theirs) = UnixStream::pair().unwrap();
        assert!(start(&launcher, Some((theirs, Path::new("/a folder/x.so")))).is_err());
    }
}
