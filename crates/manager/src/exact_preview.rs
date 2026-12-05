//! Read an exact indexed object without enabling its synthetic preview.
use super::{fail, PreviewManager, Result};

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
}
