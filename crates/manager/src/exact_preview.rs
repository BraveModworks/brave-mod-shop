//! Read an exact indexed object without enabling its synthetic preview.
use super::{fail, PreviewManager, Result};
use bms_sdk::ValidatedMod;

/// Only declarative tab policies supported by the first-party runtime.
/// This is capability detection, not permission to activate a package.
pub fn supports_native_tab_policy(package: &ValidatedMod) -> bool {
    package.row_policy().is_some()
        && package.tab_group_policy().is_some()
        && package.settings().next().is_none()
        && package.form_settings().is_none()
        && package.capabilities().len() == 3
        && ["ui.layout.tabs", "ui.layout.rows", "ui.tab-groups"]
            .iter()
            .all(|required| package.capabilities().iter().any(|cap| cap == required))
}

impl PreviewManager {
    /// Return owned, revalidated bytes from the current disabled index.
    /// The caller must independently verify package trust and consent.
    pub fn read_exact_disabled_preview(&self, id: &str, sha256: &str) -> Result<Vec<u8>> {
        self.healthy()?;
        if self.safe_mode() || self.active_preview().is_some() {
            return Err(fail("safe mode or active preview blocks exact selection"));
        }
        self.verify_current_state()?;
        let entry = self.exact_entry(id, sha256)?;
        self.read_verified_object(entry).map(|(bytes, _)| bytes)
    }

    /// Select only the current disabled, runtime-compatible SDK bundle.
    /// Native consent and independently trusted host assets are still required.
    pub fn read_exact_tab_preview(&self, id: &str, sha256: &str, revision: u64) -> Result<Vec<u8>> {
        if self.revision() != revision {
            return Err(fail("preview selection changed"));
        }
        let bytes = self.read_exact_disabled_preview(id, sha256)?;
        let package = self.inspect_preview(id)?;
        if !supports_native_tab_policy(&package) {
            return Err(fail("unsupported native tab policy"));
        }
        Ok(bytes)
    }
}
