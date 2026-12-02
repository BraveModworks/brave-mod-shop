//! Host-owned, exact-bundle preview image storage. No original user paths,
//! metadata, arbitrary asset references or image access for mods.
mod raster;
mod storage;

use super::{fail, PreviewManager, Result};
use serde_json::Value;
pub(super) use storage::ImageObject;

impl PreviewManager {
    /// Check the exact field, dependency and revision before opening a picker.
    pub fn form_image_limit(
        &mut self,
        id: &str,
        sha256: &str,
        revision: u64,
        key: &str,
    ) -> Result<usize> {
        self.check_config_revision(revision)?;
        let entry = self.exact_entry(id, sha256)?;
        let package = self.load_object(entry)?;
        let (schema, preview) = self
            .configured_form_preview_for(entry, &package, None)?
            .ok_or_else(|| fail("preview bundle has no grouped settings"))?;
        if !preview
            .is_editable(key)
            .map_err(|_| fail("unknown image setting"))?
        {
            return Err(fail("image setting is disabled by its dependency"));
        }
        schema
            .image_max_bytes(key)
            .ok_or_else(|| fail("not an image setting"))
    }

    /// Import bytes obtained from a trusted user-operated picker. A second
    /// exact revision check protects the gap while the dialog was open.
    pub fn configure_form_image(
        &mut self,
        id: &str,
        sha256: &str,
        revision: u64,
        key: &str,
        source: &[u8],
    ) -> Result<()> {
        let limit = self.form_image_limit(id, sha256, revision, key)?;
        let normalized = raster::normalize(source, limit)?;
        let entry = self.exact_entry(id, sha256)?;
        let package = self.load_object(entry)?;
        let (_, mut preview) = self
            .configured_form_preview_for(entry, &package, None)?
            .ok_or_else(|| fail("preview bundle has no grouped settings"))?;
        let object = ImageObject::new(sha256, key, &normalized);
        preview
            .set_image_reference(key, &Value::String(format!("image:{}", object.digest)))
            .map_err(|_| fail("invalid image reference"))?;
        self.publish_image(&object, &normalized)?;
        self.persist_form_overrides(id, sha256, None, preview.into_overrides())
    }
}
