//! Exact-bundle developer preview settings exposed to the local form.
use super::{font_inventory, lock, status, with, Res, Status, Store};
use bms_manager::GroupedPreviewSettings;
use bms_sdk::SettingValue;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use tauri::State;

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub(super) enum ConfiguredSettings {
    Scalar {
        revision: u64,
        values: BTreeMap<String, SettingValue>,
    },
    Grouped {
        #[serde(flatten)]
        form: GroupedPreviewSettings,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        fonts: Vec<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "action", deny_unknown_fields)]
pub(super) enum Edit {
    SetScalar { key: String, value: SettingValue },
    SetGrouped { key: String, value: Value },
    SetFont { key: String, value: String },
    ResetGrouped { key: String },
    ResetAll,
}

#[tauri::command]
pub(super) async fn preview_settings(
    s: State<'_, Store>,
    id: String,
    sha256: String,
) -> Res<ConfiguredSettings> {
    let guard = lock(&s);
    let manager = guard.as_ref().map_err(|_| "native.selectionChanged")?;
    {
        if let Some(form) = manager
            .configured_form_settings(&id, &sha256)
            .map_err(|error| error.to_string())?
        {
            let fonts = font_inventory::for_schema(&form.schema);
            return Ok(ConfiguredSettings::Grouped { form, fonts });
        }
        Ok(ConfiguredSettings::Scalar {
            revision: manager.revision(),
            values: manager
                .configured_scalar_settings(&id, &sha256)
                .map_err(|error| error.to_string())?,
        })
    }
}

#[tauri::command]
pub(super) async fn set_preview_setting(
    s: State<'_, Store>,
    id: String,
    sha256: String,
    expected_revision: u64,
    edit: Edit,
) -> Res<Status> {
    with(&s, |manager| {
        match edit {
            Edit::SetScalar { key, value } => {
                manager.configure_setting(&id, &sha256, expected_revision, &key, value)
            }
            Edit::SetGrouped { key, value } => {
                manager.configure_form_setting(&id, &sha256, expected_revision, &key, &value)
            }
            Edit::SetFont { key, value } => manager.configure_form_font(
                &id,
                &sha256,
                expected_revision,
                &key,
                &Value::String(value),
                &font_inventory::installed(),
            ),
            Edit::ResetGrouped { key } => {
                manager.reset_configured_form_setting(&id, &sha256, expected_revision, &key)
            }
            Edit::ResetAll => manager.reset_configured_settings(&id, &sha256, expected_revision),
        }
        .map_err(|error| error.to_string())?;
        status(manager)
    })
}

#[cfg(test)]
mod tests {
    use super::{ConfiguredSettings, Edit};
    use bms_manager::GroupedPreviewSettings;
    use serde_json::{json, Value};
    use std::collections::BTreeMap;

    #[test]
    fn grouped_wire_keeps_null_values_and_refuses_unknown_members() {
        let edit: Edit = serde_json::from_value(json!({
            "action": "setGrouped",
            "key": "optionalColor",
            "value": null
        }))
        .unwrap();
        assert!(matches!(
            edit,
            Edit::SetGrouped {
                value: Value::Null,
                ..
            }
        ));
        assert!(serde_json::from_value::<Edit>(json!({
            "action": "setScalar",
            "key": "enabled",
            "value": true,
            "profilePath": "other"
        }))
        .is_err());

        assert!(serde_json::from_value::<Edit>(json!({
            "action": "setFont", "key": "font", "value": "Fake",
            "fonts": ["Fake"]
        }))
        .is_err());

        let wire = serde_json::to_value(ConfiguredSettings::Grouped {
            form: GroupedPreviewSettings {
                revision: 7,
                schema: json!({"schemaVersion": 2, "groups": []}),
                overrides: BTreeMap::from([("optionalColor".into(), Value::Null)]),
            },
            fonts: Vec::new(),
        })
        .unwrap();
        assert_eq!(
            wire,
            json!({
                "kind": "grouped", "revision": 7,
                "schema": {"schemaVersion": 2, "groups": []},
                "overrides": {"optionalColor": null}
            })
        );
    }
}
