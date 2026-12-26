//! Measure each installed Brave build once. Its browser image is several
//! hundred megabytes, so hashing it on every check made startup, Installed
//! and activation wait for the disk.
//!
//! A result is reused only while both files keep their exact path, size and
//! timestamps. It selects which runtime to offer. It never authorizes one:
//! the controller hashes and attests the images itself before activation.
use super::{
    assets::Pins,
    install::{self, Installation, InstalledBuild},
    session::recovery::{bounded_text, checked_root},
};
use bms_supervisor::RuntimeTabPreview;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Write},
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

const FILE: &str = "measured-build.json";
const MAX_BYTES: u64 = 16 * 1024;
const RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Measured {
    build: InstalledBuild,
    brave_sha256: String,
    chrome_sha256: String,
}

impl Measured {
    /// Reads both images completely. Never call this while holding a lock.
    pub(super) fn take(build: &InstalledBuild) -> Option<Self> {
        let digests = RuntimeTabPreview::measure_regular_build(&build.version).ok()?;
        let present = Installation::Present(build.clone());
        // An updater may have replaced a file before or after it was read.
        (install::observe(&present) == present).then(|| Self {
            build: build.clone(),
            brave_sha256: digests.brave.iter().map(|b| format!("{b:02x}")).collect(),
            chrome_sha256: digests.chrome,
        })
    }

    pub(super) fn matches(&self, build: &InstalledBuild, pins: &Pins) -> bool {
        &self.build == build
            && pins.version == build.version
            && self.brave_sha256.eq_ignore_ascii_case(&pins.brave_sha256)
            && self.chrome_sha256.eq_ignore_ascii_case(&pins.chrome_sha256)
    }

    fn load(root: &Path) -> Option<Self> {
        serde_json::from_str(&bounded_text(&root.join(FILE), MAX_BYTES).ok()?).ok()
    }

    fn save(&self, root: &Path) -> io::Result<()> {
        checked_root(root)?;
        let mut file = NamedTempFile::new_in(root)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.persist(root.join(FILE)).map_err(|error| error.error)?;
        Ok(())
    }
}

type Outcome = Option<Measured>;

#[derive(Default)]
pub(super) struct Measurements {
    known: Outcome,
    running: Option<(InstalledBuild, Receiver<Outcome>)>,
    failed: Option<(InstalledBuild, Instant)>,
}

impl Measurements {
    pub(super) fn open(root: &Path) -> Self {
        Self {
            known: Measured::load(root),
            ..Self::default()
        }
    }

    pub(super) fn known(&self, build: &InstalledBuild) -> Option<&Measured> {
        self.known.as_ref().filter(|known| &known.build == build)
    }

    /// No answer yet for a build that can still get one.
    pub(super) fn awaited(&self, build: &InstalledBuild) -> bool {
        self.known(build).is_none() && !self.recently_failed(build)
    }

    fn recently_failed(&self, build: &InstalledBuild) -> bool {
        self.failed
            .as_ref()
            .is_some_and(|(failed, at)| failed == build && at.elapsed() < RETRY)
    }

    pub(super) fn record(&mut self, root: &Path, measured: Measured) {
        // Without the file, the next start only has to measure again.
        let _ = measured.save(root);
        self.failed = None;
        self.known = Some(measured);
    }

    /// Measure in the background unless this build is known or under way.
    pub(super) fn request(&mut self, build: &InstalledBuild) {
        self.request_with(build, Measured::take);
    }

    fn request_with(
        &mut self,
        build: &InstalledBuild,
        measure: impl FnOnce(&InstalledBuild) -> Outcome + Send + 'static,
    ) {
        if !self.awaited(build) || self.running.as_ref().is_some_and(|(b, _)| b == build) {
            return;
        }
        let (send, receive) = mpsc::channel();
        let target = build.clone();
        let started = std::thread::Builder::new()
            .name("brave-build-measurement".into())
            .spawn(move || {
                let _ = send.send(measure(&target));
            });
        match started {
            Ok(_) => self.running = Some((build.clone(), receive)),
            Err(_) => self.failed = Some((build.clone(), Instant::now())),
        }
    }

    /// Take a finished measurement. True when an answer changed.
    pub(super) fn poll(&mut self, root: &Path) -> bool {
        let Some((_, receive)) = &self.running else {
            return false;
        };
        let outcome = match receive.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => None,
        };
        let build = self.running.take().map(|(build, _)| build);
        match outcome {
            Some(measured) => self.record(root, measured),
            None => self.failed = build.map(|build| (build, Instant::now())),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, thread::sleep};

    fn installed(directory: &Path, exe: &[u8]) -> InstalledBuild {
        let build = "159.1.101.63";
        fs::create_dir_all(directory.join(build)).unwrap();
        fs::write(directory.join("brave.exe"), exe).unwrap();
        fs::write(directory.join(build).join("chrome.dll"), b"MZ image").unwrap();
        match install::observe_in(directory, &Installation::Checking, |_| Some(build.into())) {
            Installation::Present(installed) => installed,
            other => panic!("unexpected installation {other:?}"),
        }
    }

    fn measured(build: &InstalledBuild) -> Measured {
        Measured {
            build: build.clone(),
            brave_sha256: "ab".repeat(32),
            chrome_sha256: "CD".repeat(32),
        }
    }

    fn pins(brave: &str, chrome: &str) -> Pins {
        Pins {
            version: "159.1.101.63".into(),
            brave_sha256: brave.repeat(32),
            chrome_sha256: chrome.repeat(32),
            controller_sha256: String::new(),
            launcher_sha256: String::new(),
            adapter_sha256: String::new(),
        }
    }

    fn settle(measurements: &mut Measurements, root: &Path) {
        let started = Instant::now();
        while !measurements.poll(root) {
            assert!(started.elapsed().as_secs() < 10);
            sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_build_is_measured_once_and_remembered_until_its_files_change() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("regular-tab-runtime");
        let app = dir.path().join("application");
        let build = installed(&app, b"MZ one");
        let mut measurements = Measurements::open(&root);
        assert!(measurements.awaited(&build));
        measurements.request_with(&build, |build| Some(measured(build)));
        // A second request while the first is running starts nothing.
        measurements.request_with(&build, |_| panic!("measured twice"));
        settle(&mut measurements, &root);
        measurements.request_with(&build, |_| panic!("measured twice"));
        let known = measurements.known(&build).unwrap();
        assert!(known.matches(&build, &pins("AB", "cd")));
        assert!(!known.matches(&build, &pins("ab", "ce")));
        assert!(!known.matches(&build, &pins("ac", "cd")));

        let reopened = Measurements::open(&root);
        assert!(!reopened.awaited(&build));
        assert_eq!(reopened.known(&build), measurements.known(&build));
        let updated = installed(&app, b"MZ updated in place");
        assert!(reopened.awaited(&updated) && reopened.known(&updated).is_none());
        assert!(!known.matches(&updated, &pins("ab", "cd")));

        for damaged in ["", "{}", "[1]"] {
            fs::write(root.join(FILE), damaged).unwrap();
            assert!(Measurements::open(&root).awaited(&build));
        }
    }

    #[test]
    fn a_failed_measurement_is_reported_and_not_retried_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let build = installed(dir.path(), b"MZ one");
        let mut measurements = Measurements::default();
        measurements.request_with(&build, |_| None);
        settle(&mut measurements, dir.path());
        assert!(!measurements.awaited(&build) && measurements.known(&build).is_none());
        measurements.request_with(&build, |_| panic!("retried immediately"));
        assert!(measurements.running.is_none());
        measurements.record(dir.path(), measured(&build));
        assert!(measurements.known(&build).is_some());
    }
}
