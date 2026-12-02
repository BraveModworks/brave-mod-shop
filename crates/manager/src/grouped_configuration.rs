use super::{fail, PreviewEntry, PreviewManager, ProfileId, Result, State, MAX_OVERRIDES};
use bms_sdk::{
    form_settings::{image_reference_digest, FontInventory, FormPreview, FormSchema},
    ValidatedMod,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const MAX_GROUPED_BYTES: usize = 64 * 1024;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SavedFormSetting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) profile: Option<ProfileId>,
    pub(super) id: String,
    pub(super) sha256: String,
    pub(super) key: String,
    pub(super) value: Value,
}

impl SavedFormSetting {
    fn identity(&self) -> (Option<ProfileId>, &str, &str) {
        (self.profile, &self.id, &self.key)
    }
}

pub(super) fn validate_overrides(state: &State) -> Result<()> {
    let grouped = &state.grouped_overrides;
    if grouped.is_empty() {
        return Ok(());
    }
    if grouped.len() + state.overrides.len() > MAX_OVERRIDES
        || grouped
            .windows(2)
            .any(|pair| pair[0].identity() >= pair[1].identity())
        || serde_json::to_vec(grouped)
            .map_err(|_| fail("cannot serialize grouped preview settings"))?
            .len()
            > MAX_GROUPED_BYTES
    {
        return Err(fail("invalid or oversized grouped preview settings"));
    }
    if grouped.iter().any(|setting| {
        !state
            .entries
            .iter()
            .any(|entry| setting.id == entry.id && setting.sha256 == entry.sha256)
    }) {
        return Err(fail("grouped setting does not match indexed bundle"));
    }
    Ok(())
}

/// Snapshot of the current immutable form and its normalized local overrides.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupedPreviewSettings {
    pub revision: u64,
    pub schema: Value,
    pub overrides: BTreeMap<String, Value>,
}

/// A host edit carries its resource validation evidence in one typed operation.
pub(super) enum FormEdit<'a> {
    Set(&'a Value),
    Font(&'a Value, &'a FontInventory),
    Reset,
}

impl PreviewManager {
    pub(super) fn configured_form_preview_for<'a>(
        &self,
        entry: &PreviewEntry,
        package: &'a ValidatedMod,
        profile: Option<ProfileId>,
    ) -> Result<Option<(&'a FormSchema, FormPreview<'a>)>> {
        let mut saved = self
            .state
            .grouped_overrides
            .iter()
            .filter(|setting| setting.id == entry.id && setting.profile == profile)
            .peekable();
        match package.form_settings() {
            Some(schema) => {
                for setting in saved.clone() {
                    if schema.image_max_bytes(&setting.key).is_some() {
                        if let Some(digest) = image_reference_digest(&setting.value) {
                            if profile.is_some() {
                                return Err(fail("profile image settings are unavailable"));
                            }
                            self.verify_image_reference(&entry.sha256, &setting.key, digest)?;
                        }
                    }
                }
                let values = saved.map(|setting| (setting.key.as_str(), &setting.value));
                let preview = FormPreview::restore(schema, values)
                    .map_err(|_| fail("saved grouped setting violates bundle schema"))?;
                Ok(Some((schema, preview)))
            }
            None if saved.peek().is_none() => Ok(None),
            None => Err(fail("saved grouped settings require a matching schema")),
        }
    }

    /// Read the configured grouped form for the exact displayed developer bundle.
    pub fn configured_form_settings(
        &self,
        id: &str,
        sha256: &str,
    ) -> Result<Option<GroupedPreviewSettings>> {
        self.configured_form_settings_for(id, sha256, None)
    }

    pub(super) fn configured_form_settings_for(
        &self,
        id: &str,
        sha256: &str,
        profile: Option<ProfileId>,
    ) -> Result<Option<GroupedPreviewSettings>> {
        self.healthy()?;
        self.verify_current_state()?;
        let entry = self.exact_entry(id, sha256)?;
        let package = self.load_object(entry)?;
        let Some((schema, preview)) = self.configured_form_preview_for(entry, &package, profile)?
        else {
            return Ok(None);
        };
        Ok(Some(GroupedPreviewSettings {
            revision: self.revision(),
            schema: schema.document().clone(),
            overrides: preview.into_overrides(),
        }))
    }

    /// Save a schema-normalized preview value. This edit never activates a bundle.
    pub fn configure_form_setting(
        &mut self,
        id: &str,
        sha256: &str,
        expected_revision: u64,
        key: &str,
        value: &Value,
    ) -> Result<()> {
        self.edit_form_setting_for(
            id,
            sha256,
            expected_revision,
            key,
            FormEdit::Set(value),
            None,
        )
    }

    /// Save a font selected from a trusted local inventory. This is inert
    /// preview data, not permission to access a font file or apply a mod.
    pub fn configure_form_font(
        &mut self,
        id: &str,
        sha256: &str,
        expected_revision: u64,
        key: &str,
        value: &Value,
        fonts: &FontInventory,
    ) -> Result<()> {
        self.edit_form_setting_for(
            id,
            sha256,
            expected_revision,
            key,
            FormEdit::Font(value, fonts),
            None,
        )
    }

    /// Reset a grouped field, including one hidden by a dependency.
    pub fn reset_configured_form_setting(
        &mut self,
        id: &str,
        sha256: &str,
        expected_revision: u64,
        key: &str,
    ) -> Result<()> {
        self.edit_form_setting_for(id, sha256, expected_revision, key, FormEdit::Reset, None)
    }

    pub(super) fn edit_form_setting_for(
        &mut self,
        id: &str,
        sha256: &str,
        expected_revision: u64,
        key: &str,
        edit: FormEdit<'_>,
        profile: Option<ProfileId>,
    ) -> Result<()> {
        self.check_config_revision(expected_revision)?;
        let entry = self.exact_entry(id, sha256)?;
        let package = self.load_object(entry)?;
        let (_, mut preview) = self
            .configured_form_preview_for(entry, &package, profile)?
            .ok_or_else(|| fail("preview bundle has no grouped settings"))?;
        match edit {
            FormEdit::Font(value, fonts) => preview.set_font(key, value, fonts),
            FormEdit::Set(value) => preview.set(key, value),
            FormEdit::Reset => preview.reset(key),
        }
        .map_err(|_| fail("invalid, unavailable or disabled grouped preview setting"))?;

        self.persist_form_overrides(id, sha256, profile, preview.into_overrides())
    }

    pub(super) fn persist_form_overrides(
        &mut self,
        id: &str,
        sha256: &str,
        profile: Option<ProfileId>,
        overrides: BTreeMap<String, Value>,
    ) -> Result<()> {
        let mut next = self.state.clone();
        next.grouped_overrides
            .retain(|setting| setting.id != id || setting.profile != profile);
        next.grouped_overrides
            .extend(overrides.into_iter().map(|(key, value)| SavedFormSetting {
                profile,
                id: id.to_owned(),
                sha256: sha256.to_owned(),
                key,
                value,
            }));
        next.grouped_overrides
            .sort_unstable_by(|a, b| a.identity().cmp(&b.identity()));
        if next.grouped_overrides == self.state.grouped_overrides {
            return Ok(());
        }
        self.commit(next)
    }
}
