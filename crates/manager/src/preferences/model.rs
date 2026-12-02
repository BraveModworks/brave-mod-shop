//! Local, non-authoritative preferences shared by the desktop manager and
//! future trusted services. No field grants package or browser authority.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Density {
    #[default]
    Compact,
    Comfortable,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReducedMotion {
    #[default]
    System,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Locale {
    #[default]
    #[serde(rename = "en-US")]
    English,
    #[serde(rename = "pt-PT")]
    Portuguese,
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "de")]
    German,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiscoverSort {
    #[default]
    Updated,
    Name,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppearancePreferences {
    pub theme: Theme,
    pub density: Density,
    pub reduced_motion: ReducedMotion,
    pub collapse_narrow_sidebar: bool,
    pub locale: Locale,
    // Omitting unset values preserves the serialized state and checksum of old v1 snapshots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_collapsed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discover_sort: Option<DiscoverSort>,
}

impl Default for AppearancePreferences {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            density: Density::default(),
            reduced_motion: ReducedMotion::default(),
            collapse_narrow_sidebar: true,
            locale: Locale::default(),
            sidebar_collapsed: None,
            discover_sort: None,
        }
    }
}

/// A requested future policy, not an approval, grant or running scheduler.
/// A verified install transaction must enforce the separate trust gates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateMode {
    InstallCompatible,
    DownloadThenAsk,
    #[default]
    NotifyOnly,
    Disabled,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckFrequency {
    #[default]
    OnOpen,
    Daily,
    SixHours,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdatePreferences {
    pub mode: UpdateMode,
    pub frequency: CheckFrequency,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preferences {
    pub appearance: AppearancePreferences,
    pub updates: UpdatePreferences,
}

/// Reset only a preference group; never reset packages, trust or profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResetGroup {
    Appearance,
    Updates,
    All,
}
