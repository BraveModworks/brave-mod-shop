//! Linux programs name their own build, so there is nothing to measure ahead
//! of time. The adapter compares the same build ID again inside Brave.
use super::{assets::Pins, install::InstalledBuild};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Measured {
    pub(super) version: String,
    pub(super) build_id: String,
}

impl Measured {
    pub(super) fn take(build: &InstalledBuild) -> Option<Self> {
        Some(build.measured.clone())
    }

    pub(super) fn matches(&self, build: &InstalledBuild, pins: &Pins) -> bool {
        *self == build.measured && self.version == pins.version && self.build_id == pins.build_id
    }
}

#[derive(Default)]
pub(super) struct Measurements(());

impl Measurements {
    pub(super) fn open(_: &Path) -> Self {
        Self(())
    }

    pub(super) fn known<'a>(&self, build: &'a InstalledBuild) -> Option<&'a Measured> {
        Some(&build.measured)
    }

    pub(super) fn awaited(&self, _: &InstalledBuild) -> bool {
        false
    }

    pub(super) fn record(&mut self, _: &Path, _: Measured) {}

    pub(super) fn request(&mut self, _: &InstalledBuild) {}

    pub(super) fn poll(&mut self, _: &Path) -> bool {
        false
    }
}
