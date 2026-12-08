//! GitHub release selection and checksum validation for the preview channel.
use crate::Res;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub(super) const ASSET: &str = "BraveModworks-SDK-Native-Development-Preview-setup.exe";
pub(super) const MAX_INSTALLER: usize = 96 * 1024 * 1024;
pub(super) const RELEASES: &str =
    "https://api.github.com/repos/BraveModworks/brave-mod-shop/releases?per_page=100";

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
    pub(crate) fn matches(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.size && format!("{:x}", Sha256::digest(bytes)) == self.sha256
    }
}

#[derive(Debug)]
pub(super) struct Update {
    pub version: String,
    pub url: String,
    size: usize,
    sha256: String,
}

pub(super) fn preview_version(v: &Version) -> bool {
    v.build.is_empty()
        && v.pre
            .as_str()
            .strip_prefix("sdk-preview.")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
fn expected_url(version: &str) -> String {
    format!("https://github.com/BraveModworks/brave-mod-shop/releases/download/v{version}/{ASSET}")
}

fn candidate(release: &Release, current: &Version) -> Option<Version> {
    if release.draft || !release.prerelease {
        return None;
    }
    let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
    (preview_version(&version) && version > *current).then_some(version)
}

fn parse_asset(release: &Release, version: Version) -> Res<Update> {
    let version = version.to_string();
    if release.tag_name != format!("v{version}") {
        return Err("appUpdate.checkFailed".into());
    }
    let asset = release.asset(ASSET, MAX_INSTALLER)?;
    Ok(Update {
        version,
        url: asset.url,
        size: asset.size,
        sha256: asset.sha256,
    })
}

pub(super) fn select(current: &Version, releases: &[Release]) -> Res<Option<Update>> {
    if !preview_version(current) {
        return Err("appUpdate.desktopUnavailable".into());
    }
    let newest = releases
        .iter()
        .filter_map(|release| candidate(release, current).map(|version| (version, release)))
        .max_by(|a, b| a.0.cmp(&b.0));
    newest
        .map(|(version, release)| parse_asset(release, version))
        .transpose()
}

impl Update {
    pub(super) fn size(&self) -> usize {
        self.size
    }

    pub(super) fn verify(&self, bytes: &[u8]) -> Res<()> {
        if bytes.len() == self.size
            && bytes.starts_with(b"MZ")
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
        url: expected_url(&version),
        version,
        size: bytes.len(),
        sha256: format!("{:x}", Sha256::digest(bytes)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CONTENT: &[u8] = b"MZ synthetic installer";

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn release(version: &str) -> Release {
        serde_json::from_value(json!({
            "tag_name": format!("v{version}"),
            "draft": false,
            "prerelease": true,
            "assets": [{
                "name": ASSET,
                "state": "uploaded",
                "size": CONTENT.len(),
                "digest": format!("sha256:{:x}", Sha256::digest(CONTENT)),
                "browser_download_url": expected_url(version),
            }]
        }))
        .unwrap()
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
        assert!(select(&current, &[release("0.2.0-sdk-preview.2"), no_asset]).is_err());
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
    }
}
