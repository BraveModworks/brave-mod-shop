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

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RegularStatus {
    pub available: bool,
    pub phase: &'static str,
    pub id: Option<String>,
    pub compatibility: &'static str,
    pub runtime_lookup: &'static str,
    pub installed_build: Option<String>,
    pub session_build: Option<String>,
    pub capabilities: Vec<String>,
    pub group_border: Option<bool>,
    pub session_group_border: Option<bool>,
    pub runtime_trust: Option<&'static str>,
    pub runtime_revision: Option<u32>,
    pub runtime_update_ready: bool,
    pub crash_logging: bool,
    /// Fixed local diagnostic key; never browser or arbitrary runtime text.
    pub failure: Option<&'static str>,
}

#[cfg(all(windows, feature = "regular-profile-dev"))]
mod assets;
#[cfg(all(windows, feature = "regular-profile-dev"))]
mod compatibility;
#[cfg(all(windows, feature = "regular-profile-dev"))]
pub(crate) mod diagnostic;
#[cfg(all(windows, feature = "regular-profile-dev"))]
mod install;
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
            compatibility: "unavailable",
            runtime_lookup: "waiting",
            installed_build: None,
            session_build: None,
            capabilities: Vec::new(),
            group_border: None,
            session_group_border: None,
            runtime_trust: None,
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

    pub fn observe_installation(&mut self) -> Result<(), String> {
        Ok(())
    }

    pub fn check_capabilities(&self, _required: &[String]) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }

    pub fn start(
        &mut self,
        _package: Package,
        _digest: &str,
        _bytes: &[u8],
        _required: &[String],
        _max_stack_members: u16,
    ) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }

    pub fn generation(&self) -> u64 {
        0
    }

    pub fn stop(&mut self) {}

    pub fn stop_and_restart(&mut self, _restart: bool) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }

    pub fn recover_and_restart(&mut self) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }
}
