//! A manager-owned, first-party runtime. The mod supplies only SDK bytes.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Package {
    pub id: String,
    pub version: String,
}
pub(super) mod commands;
pub(super) mod plan;

#[cfg_attr(not(native_runtime), allow(dead_code))]
pub(crate) struct Activation {
    generation: u64,
    package: Package,
    set: plan::ApprovedSet,
    preview: bms_manager::ExactTabPreview,
    required: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Step {
    Checking,
    #[cfg(native_runtime)]
    Restoring,
    #[cfg(native_runtime)]
    Closing,
    #[cfg(native_runtime)]
    Preparing,
    #[cfg(native_runtime)]
    Launching,
    #[cfg(native_runtime)]
    Confirming,
}

pub(super) const PLATFORM: &str = if cfg!(target_os = "linux") {
    "linux-x64"
} else {
    "windows-x64"
};

/// This manager was built without a runtime that can apply mods.
#[cfg(not(native_runtime))]
const UNAVAILABLE: &str = "native.runtimeUnavailable";

type Progress<'a> = &'a dyn Fn(Step);

#[cfg(not(native_runtime))]
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RegularStatus {
    /// Only the direct response to a declined prompt carries this marker.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cancelled: bool,
    pub generation: u64,
    /// The system this manager was built for, in the listing schema's terms.
    pub platform: &'static str,
    pub available: bool,
    pub phase: &'static str,
    pub id: Option<String>,
    pub members: Vec<plan::Member>,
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
    /// Whether applying a change has to restart Brave or only start it.
    pub browser_running: bool,
    /// Recovery has to close an open Brave that may still hold changes.
    pub recovery_restart: bool,
}

impl RegularStatus {
    fn declined(mut self) -> Self {
        self.cancelled = true;
        self
    }
}

#[cfg(native_runtime)]
mod assets;
#[cfg(native_runtime)]
#[cfg_attr(target_os = "linux", path = "linux/browser.rs")]
mod browser;
#[cfg(native_runtime)]
mod compatibility;
#[cfg(native_runtime)]
pub(crate) mod diagnostic;
#[cfg(native_runtime)]
#[cfg_attr(target_os = "linux", path = "linux/install.rs")]
mod install;
#[cfg(native_runtime)]
#[cfg_attr(target_os = "linux", path = "linux/measure.rs")]
mod measure;
#[cfg(native_runtime)]
mod recovery;
#[cfg(native_runtime)]
mod restart;
#[cfg(native_runtime)]
mod session;
#[cfg(native_runtime)]
pub(super) mod update;
#[cfg(native_runtime)]
pub(super) use session::RegularRuntime;

/// Free the space of old sessions. Failing only leaves them for next time.
#[cfg(native_runtime)]
pub(super) fn prune_sessions(app: &tauri::AppHandle) {
    use tauri::Manager;
    let store = app.state::<super::Store>();
    if super::lock_regular_owner(&store).is_err() {
        return;
    }
    let root = match store.regular.lock() {
        Ok(runtime) => runtime.root().to_owned(),
        Err(_) => return,
    };
    let _ = recovery::prune_sessions(&root);
}

#[cfg(not(native_runtime))]
pub(super) struct RegularRuntime;

#[cfg(not(native_runtime))]
impl RegularRuntime {
    pub fn new(_root: PathBuf) -> Self {
        Self
    }

    pub fn unopened() -> Self {
        Self
    }

    pub fn status(&mut self) -> RegularStatus {
        RegularStatus {
            cancelled: false,
            generation: 0,
            platform: PLATFORM,
            available: false,
            phase: "off",
            id: None,
            members: Vec::new(),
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
            browser_running: false,
            recovery_restart: false,
        }
    }

    pub fn allow_mutation(&mut self) -> Result<(), String> {
        Ok(())
    }

    pub fn preflight(&mut self) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }

    pub fn observe_installation(&mut self) -> Result<(), String> {
        Ok(())
    }

    pub fn check_capabilities(&self, _required: &[String]) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }

    pub fn start(
        &mut self,
        _activation: Activation,
        _start_only: bool,
        _progress: Progress<'_>,
    ) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }

    pub fn generation(&self) -> u64 {
        0
    }

    pub fn stop(&mut self) {}

    pub fn stop_and_restart(
        &mut self,
        _restart: bool,
        _progress: Progress<'_>,
    ) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }

    pub fn recover_and_restart(
        &mut self,
        _restart: bool,
        _progress: Progress<'_>,
    ) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
}
