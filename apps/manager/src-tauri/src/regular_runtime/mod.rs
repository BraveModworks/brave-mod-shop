//! A manager-owned, first-party runtime. The mod supplies only SDK bytes.
use serde::Serialize;
pub(super) mod commands;
#[cfg(not(all(windows, feature = "regular-profile-dev")))]
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RegularStatus {
    pub available: bool,
    pub phase: &'static str,
    pub id: Option<String>,
}

#[cfg(all(windows, feature = "regular-profile-dev"))]
mod assets;
#[cfg(all(windows, feature = "regular-profile-dev"))]
mod session;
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
        }
    }

    pub fn allow_mutation(&mut self) -> Result<(), String> {
        Ok(())
    }

    pub fn preflight(&mut self) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }

    pub fn start(&mut self, _id: String, _digest: &str, _bytes: &[u8]) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }

    pub fn stop(&mut self) {}

    pub fn recover(&mut self) -> Result<(), String> {
        Err("native.runtimeUnavailable".into())
    }
}
