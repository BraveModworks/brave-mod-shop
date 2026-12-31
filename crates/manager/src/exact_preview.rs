//! Read an exact indexed object without enabling its synthetic preview.
use super::{fail, PreviewManager, Result};
use bms_sdk::{SettingValue, ValidatedMod};

/// Exact disabled native tab-policy bundle together with its validated
/// user-configured per-stack cap (`0` means use the bundle's static default).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactTabPreview {
    pub bytes: Vec<u8>,
    pub max_stack_members: u16,
}

fn has_supported_native_tab_settings(package: &ValidatedMod) -> bool {
    let Some(key) = package
        .tab_group_policy()
        .and_then(|policy| policy.max_members_setting())
    else {
        return false;
    };
    if let Some(schema) = package.form_settings() {
        return package.settings().next().is_none()
            && schema.field_count() == 1
            && schema.integer_bounds(key).is_some()
            && schema.show_if(key).is_none();
    }
    package.settings().count() == 1
        && package.settings().next().is_some_and(
            |setting| matches!(setting, bms_sdk::Setting::Integer { id, .. } if id == key),
        )
}

/// Only declarative tab policies supported by the first-party runtime.
/// This is capability detection, not permission to activate a package.
pub fn supports_native_tab_policy(package: &ValidatedMod) -> bool {
    if package.row_policy().is_none() || package.tab_group_policy().is_none() {
        return false;
    }
    let has_core = ["ui.layout.tabs", "ui.layout.rows", "ui.tab-groups"]
        .iter()
        .all(|required| package.capabilities().iter().any(|cap| cap == required));
    if !has_core {
        return false;
    }
    if package.capabilities().len() == 3 {
        return package.settings().next().is_none() && package.form_settings().is_none();
    }
    package.capabilities().len() == 4
        && package
            .capabilities()
            .iter()
            .any(|cap| cap == "settings.local")
        && has_supported_native_tab_settings(package)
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

    /// Select the current disabled, runtime-compatible SDK bundle along with
    /// any validated local tab-policy setting override configured for it.
    pub fn read_exact_tab_preview_with_options(
        &self,
        id: &str,
        sha256: &str,
        revision: u64,
    ) -> Result<ExactTabPreview> {
        let bytes = self.read_exact_tab_preview(id, sha256, revision)?;
        let package = self.inspect_preview(id)?;
        let max_stack_members = self.resolve_native_max_stack_members(&package, id, sha256)?;
        Ok(ExactTabPreview {
            bytes,
            max_stack_members,
        })
    }

    fn resolve_native_max_stack_members(
        &self,
        package: &ValidatedMod,
        id: &str,
        sha256: &str,
    ) -> Result<u16> {
        let Some(key) = package
            .tab_group_policy()
            .and_then(|policy| policy.max_members_setting())
        else {
            return Ok(0);
        };
        let configured = if package.form_settings().is_some() {
            let form = self
                .configured_form_settings(id, sha256)?
                .ok_or_else(|| fail("missing grouped preview settings"))?;
            form.overrides
                .get(key)
                .map(|value| {
                    value
                        .as_u64()
                        .and_then(|n| u16::try_from(n).ok())
                        .ok_or_else(|| fail("invalid max stacked tabs setting"))
                })
                .transpose()?
        } else {
            let scalar = self.configured_scalar_settings(id, sha256)?;
            scalar
                .get(key)
                .map(|value| match value {
                    SettingValue::Integer(n) => {
                        u16::try_from(*n).map_err(|_| fail("invalid max stacked tabs setting"))
                    }
                    SettingValue::Boolean(_) => Err(fail("invalid max stacked tabs setting")),
                })
                .transpose()?
        };
        package
            .resolve_tab_group_max_members(configured)
            .map_err(|_| fail("invalid max stacked tabs setting"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bms_sdk::pack_directory;
    use serde_json::json;

    #[test]
    fn supports_native_tab_policy_with_bound_max_members_setting_and_reads_overrides() {
        let pkg_dir = tempfile::tempdir().unwrap();
        std::fs::write(
            pkg_dir.path().join("manifest.json"),
            json!({
                "schemaVersion": 1,
                "id": "org.example.capped-tabs",
                "name": "Capped Tabs",
                "version": "0.1.0",
                "sdk": ">=0.1.0 <0.2.0",
                "entry": {"kind": "declarative", "path": "layout.json"},
                "capabilities": ["ui.layout.tabs", "ui.layout.rows", "ui.tab-groups", "settings.local"],
                "settingsSchema": "settings.schema.json",
                "slots": [{"id": "tab-strip", "mode": "exclusive"}],
                "license": "MIT"
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            pkg_dir.path().join("layout.json"),
            json!({
                "tabHeightPx": 32,
                "tabGapPx": 2,
                "rowPolicy": {"version": 1, "rules": [{"group": "activeGroup", "minMembers": 2, "row": 1}]},
                "tabGroupPolicy": {
                    "version": 1,
                    "drag": {"dwellMs": 250},
                    "maxMembersSetting": "maxStackedTabs"
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            pkg_dir.path().join("settings.schema.json"),
            json!({
                "schemaVersion": 2,
                "groups": [{
                    "label": "Tab stacks",
                    "fields": [{
                        "key": "maxStackedTabs",
                        "label": "Max tabs per stack",
                        "type": "number",
                        "min": 2,
                        "max": 512,
                        "step": 1,
                        "default": 512
                    }]
                }]
            })
            .to_string(),
        )
        .unwrap();

        let bytes = pack_directory(pkg_dir.path()).unwrap();
        let store_dir = tempfile::tempdir().unwrap();
        let mut manager = PreviewManager::initialize(store_dir.path()).unwrap();
        let entry = manager.import_preview(&bytes).unwrap();
        let pkg = manager.inspect_preview(&entry.id).unwrap();
        assert!(supports_native_tab_policy(&pkg));

        // Default setting resolves to schema default (512).
        let default_preview = manager
            .read_exact_tab_preview_with_options(&entry.id, &entry.sha256, manager.revision())
            .unwrap();
        assert_eq!(default_preview.max_stack_members, 512);

        // User override resolves to the configured limit.
        let rev = manager.revision();
        manager
            .configure_form_setting(&entry.id, &entry.sha256, rev, "maxStackedTabs", &json!(6))
            .unwrap();
        let updated = manager
            .read_exact_tab_preview_with_options(&entry.id, &entry.sha256, manager.revision())
            .unwrap();
        assert_eq!(updated.max_stack_members, 6);
    }
}
