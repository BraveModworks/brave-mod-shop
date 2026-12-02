//! Exact-bundle settings for the local synthetic preview.
use super::{fail, PreviewEntry, PreviewManager, ProfileId, Result, SavedSetting, MAX_OVERRIDES};
use bms_sdk::{MockHost, SettingValue, ValidatedMod};
use std::collections::BTreeMap;

impl PreviewManager {
    fn default_mock(package: ValidatedMod) -> Result<MockHost> {
        let mut mock = MockHost::default();
        mock.enable(package)
            .map_err(|_| fail("synthetic preview refused"))?;
        Ok(mock)
    }

    pub(super) fn configured_mock(&self, entry: &PreviewEntry) -> Result<MockHost> {
        self.configured_mock_for(entry, None)
    }

    pub(super) fn configured_mock_for(
        &self,
        entry: &PreviewEntry,
        profile: Option<ProfileId>,
    ) -> Result<MockHost> {
        let package = self.load_object(entry)?;
        self.mock_with_saved_settings(entry, package, profile)
    }

    pub(super) fn mock_with_saved_settings(
        &self,
        entry: &PreviewEntry,
        package: ValidatedMod,
        profile: Option<ProfileId>,
    ) -> Result<MockHost> {
        let grouped = self
            .configured_form_preview_for(entry, &package, profile)?
            .map(|(_, preview)| preview.into_overrides());
        let mut mock = Self::default_mock(package)?;
        if let Some(values) = grouped {
            mock.restore_form_settings(&entry.id, &values)
                .map_err(|_| fail("saved grouped settings refused by mock"))?;
        }
        for setting in self
            .state
            .overrides
            .iter()
            .filter(|setting| setting.id == entry.id && setting.profile == profile)
        {
            // Reuse the SDK's real type/scope/range validation, including on
            // reopen. A checksum-valid but schema-invalid override is corruption.
            if setting.sha256 != entry.sha256 {
                return Err(fail("preview setting does not match indexed bundle"));
            }
            mock.set_setting(&entry.id, &setting.key, setting.value.into())
                .map_err(|_| fail("saved preview setting violates bundle schema"))?;
        }
        Ok(mock)
    }

    pub(super) fn exact_entry(&self, id: &str, sha256: &str) -> Result<&PreviewEntry> {
        let entry = self
            .entries()
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| fail("preview not found"))?;
        if entry.sha256 != sha256 {
            return Err(fail("preview consent does not match exact candidate"));
        }
        Ok(entry)
    }

    pub(super) fn check_config_revision(&mut self, expected_revision: u64) -> Result<()> {
        self.healthy()?;
        if let Err(error) = self.verify_current_state() {
            self.disable_preview();
            self.faulted = true;
            return Err(error);
        }
        if self.revision() != expected_revision {
            return Err(fail(
                "preview settings revision changed; reload before editing",
            ));
        }
        Ok(())
    }

    /// Current synthetic host declaration, never native activation authority.
    pub fn preview_host_policy(
        &self,
        private: bool,
        accessibility_override: bool,
    ) -> Option<bms_sdk::PreviewPolicy> {
        self.mock.preview_policy(private, accessibility_override)
    }

    /// Resolve a saved exact-bundle preview declaration without enabling it.
    pub fn configured_host_policy(
        &self,
        id: &str,
        sha256: &str,
    ) -> Result<Option<bms_sdk::PreviewPolicy>> {
        self.healthy()?;
        self.verify_current_state()?;
        let entry = self.exact_entry(id, sha256)?;
        Ok(self.configured_mock(entry)?.preview_policy(false, false))
    }

    /// Current synthetic theme only; trusted native rendering is separate.
    pub fn preview_theme(
        &self,
        private: bool,
        accessibility_override: bool,
    ) -> Option<bms_sdk::theme::ThemePolicy> {
        self.mock.theme(private, accessibility_override)
    }
    /// Resolve the selected author palette for this exact unsigned bundle.
    /// Does not activate the preview or authorize native rendering.
    pub fn configured_theme(
        &self,
        id: &str,
        sha256: &str,
    ) -> Result<Option<bms_sdk::theme::ThemePolicy>> {
        self.healthy()?;
        self.verify_current_state()?;
        let entry = self.exact_entry(id, sha256)?;
        Ok(self.configured_mock(entry)?.theme(false, false))
    }

    /// Read the configured scalar settings in one exact-bundle verification.
    pub fn configured_scalar_settings(
        &self,
        id: &str,
        sha256: &str,
    ) -> Result<BTreeMap<String, SettingValue>> {
        self.healthy()?;
        self.verify_current_state()?;
        let entry = self.exact_entry(id, sha256)?;
        self.configured_mock(entry)?
            .scalar_settings(id)
            .cloned()
            .map_err(|_| fail("preview settings unavailable"))
    }

    /// Read a configured value (or its bundle default), even when disabled.
    /// The synthetic validator is local and never becomes the active preview.
    pub fn configured_setting(&self, id: &str, sha256: &str, key: &str) -> Result<SettingValue> {
        self.healthy()?;
        self.verify_current_state()?;
        let entry = self.exact_entry(id, sha256)?;
        self.configured_mock(entry)?
            .setting(id, key)
            .map_err(|_| fail("unknown preview setting"))
    }

    /// Explicit durable edit, scoped to the displayed bundle and snapshot.
    /// Successful mutations stop the synthetic preview and never resume it.
    /// Only non-default boolean/integer values are persisted.
    pub fn configure_setting(
        &mut self,
        id: &str,
        sha256: &str,
        expected_revision: u64,
        key: &str,
        value: SettingValue,
    ) -> Result<()> {
        self.configure_setting_for(id, sha256, expected_revision, key, value, None)
    }

    pub(super) fn configure_setting_for(
        &mut self,
        id: &str,
        sha256: &str,
        expected_revision: u64,
        key: &str,
        value: SettingValue,
        profile: Option<ProfileId>,
    ) -> Result<()> {
        self.check_config_revision(expected_revision)?;
        let entry = self.exact_entry(id, sha256)?;
        let package = self.load_object(entry)?;
        let mut mock = Self::default_mock(package)?;
        let default = mock
            .setting(id, key)
            .map_err(|_| fail("unknown preview setting"))?;
        mock.set_setting(id, key, value)
            .map_err(|_| fail("invalid preview setting"))?;
        let mut next = self.state.clone();
        let position = next
            .overrides
            .binary_search_by(|setting| setting.identity().cmp(&(profile, id, key)));
        match (position, value == default) {
            (Ok(index), true) => {
                next.overrides.remove(index);
            }
            (Err(_), true) => return Ok(()),
            (Ok(index), false) => {
                if next.overrides[index].value == value.into() {
                    return Ok(());
                }
                next.overrides[index].value = value.into();
            }
            (Err(index), false) => {
                if next.overrides.len() >= MAX_OVERRIDES {
                    return Err(fail("preview settings limit reached"));
                }
                next.overrides.insert(
                    index,
                    SavedSetting {
                        profile,
                        id: id.to_owned(),
                        sha256: sha256.to_owned(),
                        key: key.to_owned(),
                        value: value.into(),
                    },
                );
            }
        }
        self.commit(next)
    }

    /// Atomically discard this exact bundle's saved overrides. Other mods,
    /// version history and safe mode are unchanged. Never enables a preview.
    pub fn reset_configured_settings(
        &mut self,
        id: &str,
        sha256: &str,
        expected_revision: u64,
    ) -> Result<()> {
        self.reset_configured_settings_for(id, sha256, expected_revision, None)
    }

    pub(super) fn reset_configured_settings_for(
        &mut self,
        id: &str,
        sha256: &str,
        expected_revision: u64,
        profile: Option<ProfileId>,
    ) -> Result<()> {
        self.check_config_revision(expected_revision)?;
        let entry = self.exact_entry(id, sha256)?;
        self.configured_mock_for(entry, profile)?;
        let mut next = self.state.clone();
        next.overrides
            .retain(|setting| setting.id != id || setting.profile != profile);
        next.grouped_overrides
            .retain(|setting| setting.id != id || setting.profile != profile);
        if next.overrides.len() == self.state.overrides.len()
            && next.grouped_overrides.len() == self.state.grouped_overrides.len()
        {
            return Ok(());
        }
        self.commit(next)
    }
}
