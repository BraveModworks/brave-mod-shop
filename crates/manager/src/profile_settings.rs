//! Host-selected local settings namespaces, resolved through the registry.
use super::grouped_configuration::FormEdit;
use super::profile_registry::{ProfileContext, ProfileId};
use super::{PreviewEntry, PreviewManager, Result};
use bms_sdk::{form_settings::FontInventory, MockHost, SettingValue};
use serde_json::Value;
use std::collections::BTreeSet;

/// Borrowed host-only access to one profile's saved values. No implicit
/// selected-profile state, IPC exposure, or production activation authority.
pub struct ProfileSettings<'a> {
    pub(super) manager: &'a mut PreviewManager,
    pub(super) profile: ProfileId,
}

impl PreviewManager {
    /// Requires an explicitly enrolled regular-profile context.
    /// Existing unscoped configuration is not copied into a new profile.
    pub fn profile_settings(&mut self, context: ProfileContext) -> Result<ProfileSettings<'_>> {
        let profile = self.enrolled_profile(context)?;
        Ok(ProfileSettings {
            manager: self,
            profile,
        })
    }

    pub(super) fn verify_saved_settings(&self, entry: &PreviewEntry) -> Result<()> {
        let package = self.load_object(entry)?;
        let profiles: BTreeSet<_> = self
            .state
            .overrides
            .iter()
            .filter(|s| s.id == entry.id)
            .filter_map(|s| s.profile)
            .chain(
                self.state
                    .grouped_overrides
                    .iter()
                    .filter(|s| s.id == entry.id)
                    .filter_map(|s| s.profile),
            )
            .collect();
        for profile in profiles {
            self.mock_with_saved_settings(entry, package.clone(), Some(profile))?;
        }
        self.mock_with_saved_settings(entry, package, None)?;
        Ok(())
    }
}

impl ProfileSettings<'_> {
    /// Snapshot revision shared by all namespaces in this store.
    pub fn revision(&self) -> u64 {
        self.manager.revision()
    }

    /// Resolve an inert synthetic snapshot from current exact-bundle values.
    /// It is not the manager's active preview and cannot open Brave.
    pub fn resolved_mock(&self, id: &str, sha256: &str) -> Result<MockHost> {
        self.manager.healthy()?;
        self.manager.verify_current_state()?;
        let entry = self.manager.exact_entry(id, sha256)?;
        self.manager.configured_mock_for(entry, Some(self.profile))
    }

    pub fn configured_form_settings(
        &self,
        id: &str,
        sha256: &str,
    ) -> Result<Option<super::GroupedPreviewSettings>> {
        self.manager
            .configured_form_settings_for(id, sha256, Some(self.profile))
    }

    pub fn configure_setting(
        &mut self,
        id: &str,
        sha256: &str,
        revision: u64,
        key: &str,
        value: SettingValue,
    ) -> Result<()> {
        self.manager
            .configure_setting_for(id, sha256, revision, key, value, Some(self.profile))
    }

    pub fn configure_form_setting(
        &mut self,
        id: &str,
        sha256: &str,
        revision: u64,
        key: &str,
        value: &Value,
    ) -> Result<()> {
        self.manager.edit_form_setting_for(
            id,
            sha256,
            revision,
            key,
            FormEdit::Set(value),
            Some(self.profile),
        )
    }

    /// Save an inert font choice validated against the trusted host inventory.
    pub fn configure_form_font(
        &mut self,
        id: &str,
        sha256: &str,
        revision: u64,
        key: &str,
        value: &Value,
        fonts: &FontInventory,
    ) -> Result<()> {
        self.manager.edit_form_setting_for(
            id,
            sha256,
            revision,
            key,
            FormEdit::Font(value, fonts),
            Some(self.profile),
        )
    }

    pub fn reset_configured_form_setting(
        &mut self,
        id: &str,
        sha256: &str,
        revision: u64,
        key: &str,
    ) -> Result<()> {
        self.manager.edit_form_setting_for(
            id,
            sha256,
            revision,
            key,
            FormEdit::Reset,
            Some(self.profile),
        )
    }

    /// Reset one exact bundle in this profile only.
    pub fn reset_configured_settings(
        &mut self,
        id: &str,
        sha256: &str,
        revision: u64,
    ) -> Result<()> {
        self.manager
            .reset_configured_settings_for(id, sha256, revision, Some(self.profile))
    }

    /// Explicit trusted-host reset of the saved namespace. Other profiles,
    /// the legacy namespace, the index and version floors are untouched.
    pub fn clear(&mut self, revision: u64) -> Result<()> {
        self.manager.check_config_revision(revision)?;
        let mut next = self.manager.state.clone();
        next.overrides.retain(|s| s.profile != Some(self.profile));
        next.grouped_overrides
            .retain(|s| s.profile != Some(self.profile));
        if next == self.manager.state {
            return Ok(());
        }
        self.manager.commit(next)
    }
}
