//! Normal-profile stock fallback has a different ownership contract from a
//! disposable test. Dropping the controller must never terminate Brave.
use crate::{stock_identity::process_image_path, Coordinator, StockImages};
use std::{
    io,
    os::windows::io::AsRawHandle,
    path::Path,
    process::{Child, Command, ExitStatus},
};

/// A directly launched stock process. This API has no native activation,
/// process-attachment, termination, or arbitrary browser-argument operation.
/// The trusted caller supplies independently verified installed-image pins.
pub struct RegularStockSession<'a> {
    child: Child,
    _coordinator: std::marker::PhantomData<&'a mut Coordinator>,
}

impl<'a> RegularStockSession<'a> {
    pub(crate) fn launch(
        _owner: &'a mut Coordinator,
        exe: &Path,
        images: StockImages,
    ) -> io::Result<Self> {
        images.verify_exe(exe)?;
        let parent = exe
            .parent()
            .ok_or_else(|| io::Error::other("missing installed application directory"))?;
        // Let Brave choose and restore its normal profile. No profile contents
        // are read, no new job limits are imposed, and no switches are added.
        let mut child = Command::new(exe).current_dir(parent).spawn()?;
        if child.try_wait()?.is_none() {
            images.verify_exe(&process_image_path(child.as_raw_handle())?)?;
        }
        // Release image pins promptly: the ordinary updater must not be held
        // behind a file handle for the duration of a browsing session.
        Ok(Self {
            child,
            _coordinator: std::marker::PhantomData,
        })
    }

    /// Brave may hand off to an existing instance. An exit is only an
    /// observation of the direct child, never evidence of another window's
    /// identity, stock restoration or native recovery.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs, thread,
        time::{Duration, Instant},
    };

    #[test]
    #[ignore = "only invoked by the non-terminating session regression"]
    fn completion_fixture() {
        let marker = std::env::var_os("BMS_REGULAR_STOCK_TEST_MARKER").unwrap();
        thread::sleep(Duration::from_millis(250));
        let marker = std::path::PathBuf::from(marker);
        let staged = marker.with_extension("pending");
        fs::write(&staged, b"completed").unwrap();
        fs::rename(staged, marker).unwrap();
    }

    #[test]
    fn dropping_session_does_not_terminate_its_child() {
        let directory = tempfile::tempdir().unwrap();
        let marker = directory.path().join("complete");
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "regular_stock::tests::completion_fixture",
            ])
            .env("BMS_REGULAR_STOCK_TEST_MARKER", &marker)
            .spawn()
            .unwrap();
        let session = RegularStockSession {
            child,
            _coordinator: std::marker::PhantomData,
        };
        drop(session);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !marker.is_file() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(fs::read(marker).unwrap(), b"completed");
    }
}
