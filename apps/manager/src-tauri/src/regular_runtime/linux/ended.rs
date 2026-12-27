//! How a browser session ended on Linux. Observation only: no process is
//! signalled here.
//!
//! Native changes live in the memory of the browser the manager started, so
//! they cannot outlive it. The adapter announces a normal end; a browser that
//! is gone without one crashed or was killed.
use super::{
    super::{
        browser::{self, Process},
        recovery::{bounded_text, check_ancestors, pending_session},
    },
    launch::{self, Controller, Shared},
};
use std::{fs, io, path::Path, thread, time::Duration};

const RECORD: &str = "browser-session";
const CRASHED: &str = "browser-crashed";
const HEADER: &str = "bmw-browser-session-v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Browser {
    Open,
    /// Closed by the user, by signing out, or by a relaunch.
    Closed,
    /// Gone without announcing its end.
    Crashed,
}

pub(super) struct Watch {
    /// `None` when it had already ended before anyone looked.
    process: Option<Process>,
    report: Shared,
}

impl Watch {
    pub(super) fn attach(controller: &Controller, _: &Path) -> io::Result<Self> {
        let pid = launch::read(&controller.report).process;
        Ok(Self {
            process: Process::open(pid.ok_or_else(|| io::Error::other("no browser yet"))?).ok(),
            report: controller.report.clone(),
        })
    }

    pub(super) fn browser(&self) -> Browser {
        let gone = self.process.as_ref().is_none_or(Process::gone);
        // Its last words may still be on their way to the reader.
        for _ in 0..if gone { 20 } else { 0 } {
            if launch::read(&self.report).closing {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        match launch::read(&self.report).closing {
            true => Browser::Closed,
            false if gone => Browser::Crashed,
            false => Browser::Open,
        }
    }

    /// The adapter works at every scale Linux desktops use.
    pub(super) fn scaled(&self) -> bool {
        false
    }

    /// Lets the next manager start tell that this session is over, including
    /// after the computer was shut down with mods turned on.
    pub(super) fn record(&self, directory: &Path) -> io::Result<()> {
        let Some(process) = &self.process else {
            return Ok(());
        };
        fs::write(
            directory.join(RECORD),
            format!("{HEADER} {} {}", process.pid, process.started),
        )
    }
}

/// Keep a crash visible until the user has acknowledged it.
pub(super) fn record_crash(directory: &Path) {
    let _ = fs::write(directory.join(CRASHED), b"");
}

/// Whether the recorded browser has ended, or an error without a record.
fn recorded_gone(directory: &Path) -> io::Result<bool> {
    let text = bounded_text(&directory.join(RECORD), 128)?;
    let fields: Vec<_> = text.split(' ').collect();
    let (pid, started) = match fields[..] {
        [HEADER, pid, started] => (pid.parse::<u32>(), started.parse::<u64>()),
        _ => return Err(io::Error::other("invalid session record")),
    };
    let (pid, started) = (
        pid.map_err(io::Error::other)?,
        started.map_err(io::Error::other)?,
    );
    Ok(Process::open(pid).map_or(true, |process| process.started != started || process.gone()))
}

/// The recorded browser of the pending session has exited.
pub(super) fn processes_gone(root: &Path) -> bool {
    pending_session(root).is_some_and(|directory| {
        check_ancestors(&directory).is_ok() && recorded_gone(&directory).unwrap_or(false)
    })
}

/// True only when the pending session did not end in a recorded crash and the
/// browser that could hold its native changes has exited.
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
    match recorded_gone(&directory) {
        Ok(gone) => gone,
        // The manager ended between starting Brave and hearing from it.
        Err(error) if error.kind() == io::ErrorKind::NotFound => browser::require_idle().is_ok(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn pending(root: &Path) -> std::path::PathBuf {
        let session = root.join("session-1-2");
        fs::create_dir(&session).unwrap();
        fs::write(root.join("pending"), "session-1-2").unwrap();
        session
    }

    #[test]
    fn a_recorded_browser_ends_the_session_only_when_it_is_gone_and_did_not_crash() {
        let root = tempfile::tempdir().unwrap();
        let session = pending(root.path());
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let process = Process::open(child.id()).unwrap();
        let (pid, started) = (process.pid, process.started);
        let watch = Watch {
            process: Some(process),
            report: Shared::default(),
        };
        watch.record(&session).unwrap();
        assert_eq!(watch.browser(), Browser::Open);
        assert!(!processes_gone(root.path()) && !previous_over(root.path()));
        // The number now belongs to another process.
        fs::write(
            session.join(RECORD),
            format!("{HEADER} {pid} {}", started + 1),
        )
        .unwrap();
        assert!(processes_gone(root.path()));
        watch.record(&session).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(watch.browser(), Browser::Crashed);
        assert!(processes_gone(root.path()) && previous_over(root.path()));
        record_crash(&session);
        assert!(processes_gone(root.path()) && !previous_over(root.path()));
        launch::read(&watch.report).closing = true;
        assert_eq!(watch.browser(), Browser::Closed);
    }

    #[test]
    fn an_unreadable_record_never_counts_as_over() {
        let root = tempfile::tempdir().unwrap();
        let session = pending(root.path());
        for record in ["", "other-v1 1 2", "bmw-browser-session-v1 x 2"] {
            fs::write(session.join(RECORD), record).unwrap();
            assert!(!processes_gone(root.path()) && !previous_over(root.path()));
        }
    }
}
