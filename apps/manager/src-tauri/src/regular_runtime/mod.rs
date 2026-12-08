//! A manager-owned, first-party runtime. The mod supplies only SDK bytes.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Package {
    pub id: String,
    pub version: String,
}
pub(super) mod commands;
#[cfg(not(all(windows, feature = "regular-profile-dev")))]
use std::path::PathBuf;

#[derive(Clone, Copy, Serialize)]
#[serde(transparent)]
pub(super) struct ActivationStep(&'static str);

impl ActivationStep {
    const CHECKING: Self = Self("checking");
}

#[cfg(all(windows, feature = "regular-profile-dev"))]
impl ActivationStep {
    const RESTORING: Self = Self("restoring");
    const CLOSING: Self = Self("closing");
    const PREPARING: Self = Self("preparing");
    const LAUNCHING: Self = Self("launching");
    const CONFIRMING: Self = Self("confirming");
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RegularStatus {
    pub available: bool,
    pub phase: &'static str,
    pub id: Option<String>,
    pub runtime_revision: Option<u32>,
    pub runtime_update_ready: bool,
    pub crash_logging: bool,
    /// Fixed local diagnostic key; never browser or arbitrary runtime text.
    pub failure: Option<&'static str>,
}

#[cfg(all(windows, feature = "regular-profile-dev"))]
mod assets;
#[cfg(all(windows, feature = "regular-profile-dev"))]
pub(crate) mod diagnostic;
#[cfg(all(windows, feature = "regular-profile-dev"))]
mod restart;
#[cfg(all(windows, feature = "regular-profile-dev"))]
mod session;
#[cfg(all(windows, feature = "regular-profile-dev"))]
pub(super) mod update;
#[cfg(all(windows, feature = "regular-profile-dev"))]
pub(super) use session::RegularRuntime;

#[cfg(not(all(windows, feature = "regular-profile-dev")))]
pub(super) struct RegularRuntime;

#[cfg(not(all(windows, feature = "regular-profile-dev")))]
impl RegularRuntime {
    pub fn new(_root: PathBuf) -> Self {
        Self
    }

    pub fn status(&mut self) -> RegularStatus {
        RegularStatus {
            available: false,
            phase: "off",
            id: None,
            runtime_revision: None,
            runtime_update_ready: false,
            crash_logging: false,
            failure: None,
        }
    }

    pub fn allow_mutation(&mut self) -> Result<(), String> {
        Ok(())
    }

    pub fn preflight(&mut self) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }

    pub fn start(
        &mut self,
        _package: Package,
        _digest: &str,
        _bytes: &[u8],
        _progress: impl Fn(ActivationStep),
    ) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }

    pub fn generation(&self) -> u64 {
        0
    }

    pub fn stop(&mut self) {}

    pub fn stop_and_restart(&mut self) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }

    pub fn recover_and_restart(&mut self) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }
}
