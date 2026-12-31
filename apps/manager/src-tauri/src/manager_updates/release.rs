//! GitHub release selection and checksum validation for manager update channels.
use crate::Res;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub(super) const SDK_PREVIEW_ASSET: &str = "BraveModworks-SDK-Native-Development-Preview-setup.exe";
pub(super) const MANAGER_ASSET: &str = if cfg!(target_os = "linux") {
    "BraveModworks-x86_64.AppImage"
} else {
    "BraveModworks-setup.exe"
};
/// An AppImage carries its own web engine, so it is several times larger.
pub(super) const MAX_INSTALLER: usize = if cfg!(target_os = "linux") {
    192 * 1024 * 1024
} else {
    96 * 1024 * 1024
};
pub(super) const RELEASES: &str =
    "https://api.github.com/repos/BraveModworks/brave-mod-shop/releases?per_page=100";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Channel {
    SdkPreview,
    BetaOrStable,
}

impl Channel {
    pub(super) fn asset(self) -> &'static str {
        match self {
            Self::SdkPreview => SDK_PREVIEW_ASSET,
            Self::BetaOrStable => MANAGER_ASSET,
        }
    }

    pub(super) fn allows_version(self, v: &Version) -> bool {
        match self {
            Self::SdkPreview => preview_version(v),
            Self::BetaOrStable => beta_or_stable_version(v),
        }
    }

    fn accepts_release(self, release: &Release, v: &Version) -> bool {
        if release.draft {
            return false;
        }
        match self {
            Self::SdkPreview => release.prerelease && preview_version(v),
            Self::BetaOrStable => {
                beta_or_stable_version(v) && release.prerelease == !v.pre.is_empty()
            }
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Release {
    pub(crate) tag_name: String,
    pub(crate) draft: bool,
    pub(crate) prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

pub(crate) struct VerifiedAsset {
    pub(crate) url: String,
    pub(crate) size: usize,
    pub(crate) sha256: String,
}

impl Release {
    #[cfg(any(windows, native_runtime))]
    pub(crate) fn optional_asset(&self, name: &str, limit: usize) -> Res<Option<VerifiedAsset>> {
        self.assets
            .iter()
            .any(|asset| asset.name == name)
            .then(|| self.asset(name, limit))
            .transpose()
    }

    // Both channels match a fixed asset name against the official release.
    // Metadata alone never supplies a free-form download URL.
    pub(crate) fn asset(&self, name: &str, limit: usize) -> Res<VerifiedAsset> {
        let fail = "appUpdate.checkFailed";
        let mut matching = self.assets.iter().filter(|asset| asset.name == name);
        let asset = matching.next().ok_or(fail)?;
        let url = format!(
            "https://github.com/BraveModworks/brave-mod-shop/releases/download/{}/{name}",
            self.tag_name
        );
        let sha256 = asset
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or(fail)?
            .to_ascii_lowercase();
        if matching.next().is_some()
            || asset.state != "uploaded"
            || !(2..=limit as u64).contains(&asset.size)
            || asset.browser_download_url != url
        {
            return Err(fail.into());
        }
        Ok(VerifiedAsset {
            url,
            size: asset.size as usize,
            sha256,
        })
    }
}

impl VerifiedAsset {
    #[cfg(any(windows, native_runtime))]
    pub(crate) fn matches(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.size && format!("{:x}", Sha256::digest(bytes)) == self.sha256
    }
}

#[derive(Debug)]
pub(super) struct Update {
    pub version: String,
    pub url: String,
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    asset: &'static str,
    size: usize,
    sha256: String,
}

fn numbered_pre(v: &Version, prefix: &str) -> bool {
    v.build.is_empty()
        && v.pre
            .as_str()
            .strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn preview_version(v: &Version) -> bool {
    numbered_pre(v, "sdk-preview.")
}

pub(super) fn beta_or_stable_version(v: &Version) -> bool {
    v.build.is_empty() && (v.pre.is_empty() || numbered_pre(v, "beta."))
}

#[cfg(test)]
fn expected_url(version: &str, asset: &str) -> String {
    format!("https://github.com/BraveModworks/brave-mod-shop/releases/download/v{version}/{asset}")
}

fn candidate(channel: Channel, release: &Release, current: &Version) -> Option<Version> {
    let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
    // Once a manager reaches stable, never move it back onto a prerelease.
    if current.pre.is_empty() && !version.pre.is_empty() {
        return None;
    }
    // Releases before Linux support, or without it, are not updates on Linux.
    // On Windows a release missing its installer stays an error.
    let published = !cfg!(target_os = "linux")
        || release
            .assets
            .iter()
            .any(|asset| asset.name == channel.asset());
    (published && channel.accepts_release(release, &version) && version > *current)
        .then_some(version)
}

fn parse_asset(channel: Channel, release: &Release, version: Version) -> Res<Update> {
    let version = version.to_string();
    if release.tag_name != format!("v{version}") {
        return Err("appUpdate.checkFailed".into());
    }
    let asset_name = channel.asset();
    let asset = release.asset(asset_name, MAX_INSTALLER)?;
    Ok(Update {
        version,
        url: asset.url,
        asset: asset_name,
        size: asset.size,
        sha256: asset.sha256,
    })
}

pub(super) fn select_for(
    channel: Channel,
    current: &Version,
    releases: &[Release],
) -> Res<Option<Update>> {
    if !channel.allows_version(current) {
        return Err("appUpdate.desktopUnavailable".into());
    }
    let newest = releases
        .iter()
        .filter_map(|release| {
            candidate(channel, release, current).map(|version| (version, release))
        })
        .max_by(|a, b| a.0.cmp(&b.0));
    newest
        .map(|(version, release)| parse_asset(channel, release, version))
        .transpose()
}

#[cfg(test)]
pub(super) fn select(current: &Version, releases: &[Release]) -> Res<Option<Update>> {
    select_for(Channel::SdkPreview, current, releases)
}

/// Windows programs start with `MZ`; an AppImage is an ELF file marked `AI\x02`.
fn runnable(bytes: &[u8]) -> bool {
    if cfg!(target_os = "linux") {
        bytes.starts_with(b"\x7fELF") && bytes.get(8..11) == Some(b"AI\x02")
    } else {
        bytes.starts_with(b"MZ")
    }
}

impl Update {
    #[cfg(target_os = "linux")]
    pub(super) fn page(&self) -> String {
        format!(
            "https://github.com/BraveModworks/brave-mod-shop/releases/tag/v{}",
            self.version
        )
    }

    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub(super) fn asset_name(&self) -> &'static str {
        self.asset
    }

    pub(super) fn size(&self) -> usize {
        self.size
    }

    pub(super) fn verify(&self, bytes: &[u8]) -> Res<()> {
        if bytes.len() == self.size
            && runnable(bytes)
            && format!("{:x}", Sha256::digest(bytes)) == self.sha256
        {
            Ok(())
        } else {
            Err("appUpdate.failed".into())
        }
    }
}

#[cfg(test)]
pub(super) fn test_update(bytes: &[u8]) -> Update {
    let version = "0.2.0-sdk-preview.2".to_owned();
    Update {
        url: expected_url(&version, SDK_PREVIEW_ASSET),
        version,
        asset: SDK_PREVIEW_ASSET,
        size: bytes.len(),
        sha256: format!("{:x}", Sha256::digest(bytes)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CONTENT: &[u8] = if cfg!(target_os = "linux") {
        b"\x7fELF\x02\x01\x01\0AI\x02 synthetic AppImage"
    } else {
        b"MZ synthetic installer"
    };

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn release_with(version: &str, asset_name: &str, prerelease: bool) -> Release {
        serde_json::from_value(json!({
            "tag_name": format!("v{version}"),
            "draft": false,
            "prerelease": prerelease,
            "assets": [{
                "name": asset_name,
                "state": "uploaded",
                "size": CONTENT.len(),
                "digest": format!("sha256:{:x}", Sha256::digest(CONTENT)),
                "browser_download_url": expected_url(version, asset_name),
            }]
        }))
        .unwrap()
    }

    fn release(version: &str) -> Release {
        release_with(version, SDK_PREVIEW_ASSET, true)
    }

    #[test]
    fn beta_channel_advances_across_betas_to_stable() {
        let current = v("0.3.0-beta.1");
        let releases = [
            release("0.9.0-sdk-preview.1"),
            release_with("0.3.0-beta.2", MANAGER_ASSET, true),
            release_with("0.3.0", MANAGER_ASSET, false),
            release_with("0.4.0-beta.1", MANAGER_ASSET, false),
            release_with("0.4.0", MANAGER_ASSET, true),
            release_with("0.2.9", MANAGER_ASSET, false),
        ];
        assert_eq!(
            select_for(Channel::BetaOrStable, &current, &releases)
                .unwrap()
                .unwrap()
                .version,
            "0.3.0"
        );
        let beta_only = [release_with("0.3.0-beta.2", MANAGER_ASSET, true)];
        let selected = select_for(Channel::BetaOrStable, &current, &beta_only)
            .unwrap()
            .unwrap();
        assert_eq!(selected.version, "0.3.0-beta.2");
        assert_eq!(selected.asset_name(), MANAGER_ASSET);
        assert!(select_for(Channel::BetaOrStable, &v("0.3.0"), &beta_only)
            .unwrap()
            .is_none());
    }

    #[test]
    fn stable_skips_future_betas_and_accepts_stable_patches() {
        let releases = [
            release_with("0.4.0-beta.1", MANAGER_ASSET, true),
            release_with("0.3.1", MANAGER_ASSET, false),
        ];
        let current = v("0.3.0");
        assert!(select_for(Channel::BetaOrStable, &current, &releases[..1])
            .unwrap()
            .is_none());
        let next = select_for(Channel::BetaOrStable, &current, &releases)
            .unwrap()
            .unwrap();
        assert_eq!(next.version, "0.3.1");
        assert_eq!(next.asset_name(), MANAGER_ASSET);
    }

    #[test]
    fn only_strictly_newer_versions_on_the_same_channel() {
        let current = v("0.2.0-sdk-preview.1");
        let releases = [
            release("0.2.0-sdk-preview.2"),
            release("0.2.0-sdk-preview.10"),
            release("0.2.0-sdk-preview.1"),
            release("0.1.9-sdk-preview.9"),
            release("0.3.0"),
            release("0.3.0-alpha.1"),
            release("0.3.0-sdk-preview.x"),
            release("0.3.0-sdk-preview.1+other"),
        ];
        assert_eq!(
            select(&current, &releases).unwrap().unwrap().version,
            "0.2.0-sdk-preview.10"
        );
        assert!(select(&current, &releases[2..]).unwrap().is_none());
        assert!(select(&v("0.2.0"), &releases).is_err());
    }

    #[test]
    fn unpublished_and_wrong_release_types_are_ignored() {
        let current = v("0.2.0-sdk-preview.1");
        let mut draft = release("0.3.0-sdk-preview.1");
        draft.draft = true;
        let mut stable = release("0.3.0-sdk-preview.2");
        stable.prerelease = false;
        assert!(select(&current, &[draft, stable]).unwrap().is_none());
    }

    #[test]
    fn missing_digest_wrong_origin_and_oversize_fail_closed() {
        let current = v("0.2.0-sdk-preview.1");
        let mut missing = release("0.2.0-sdk-preview.2");
        missing.assets[0].digest = None;
        assert!(select(&current, &[missing]).is_err());
        let mut wrong = release("0.2.0-sdk-preview.2");
        wrong.assets[0].browser_download_url = "https://example.com/setup.exe".into();
        assert!(select(&current, &[wrong]).is_err());
        let mut large = release("0.2.0-sdk-preview.2");
        large.assets[0].size = MAX_INSTALLER as u64 + 1;
        assert!(select(&current, &[large]).is_err());
        let mut no_asset = release("0.2.0-sdk-preview.3");
        no_asset.assets.clear();
        let incomplete = select(&current, &[release("0.2.0-sdk-preview.2"), no_asset]);
        if cfg!(target_os = "linux") {
            assert_eq!(incomplete.unwrap().unwrap().version, "0.2.0-sdk-preview.2");
        } else {
            assert!(incomplete.is_err());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_release_without_an_appimage_is_not_an_update() {
        let windows_only = release_with("0.4.0", "BraveModworks-setup.exe", false);
        let both = release_with("0.3.1", MANAGER_ASSET, false);
        let current = v("0.3.0");
        let next = |releases: &[Release]| {
            select_for(Channel::BetaOrStable, &current, releases)
                .unwrap()
                .map(|update| update.page())
        };
        assert_eq!(
            next(&[windows_only, both]).as_deref(),
            Some("https://github.com/BraveModworks/brave-mod-shop/releases/tag/v0.3.1")
        );
        assert!(next(&[release_with("0.4.0", "BraveModworks-setup.exe", false)]).is_none());
    }

    #[test]
    fn downloaded_bytes_must_match_size_digest_and_executable_header() {
        let current = v("0.2.0-sdk-preview.1");
        let update = select(&current, &[release("0.2.0-sdk-preview.2")])
            .unwrap()
            .unwrap();
        assert!(update.verify(CONTENT).is_ok());
        let mut tampered = CONTENT.to_vec();
        tampered[3] ^= 1;
        assert!(update.verify(&tampered).is_err());
        assert!(update.verify(&CONTENT[..CONTENT.len() - 1]).is_err());
        assert!(test_update(b"#!/bin/sh").verify(b"#!/bin/sh").is_err());
    }
}
