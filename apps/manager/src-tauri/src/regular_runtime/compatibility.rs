use super::assets;
use crate::Res;
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::Deserialize;

pub(super) const SIDECAR: &str = "runtime-compat.json";
pub(super) const SIGNATURE: &str = "runtime-compat.sig";
/// Repeats the first sidecar and can add stack colors. It is a separate asset
/// because managers up to 0.3.0 refuse capabilities they don't know.
pub(super) const SIDECAR_V2: &str = "runtime-compat-v2.json";
pub(super) const SIGNATURE_V2: &str = "runtime-compat-v2.sig";
pub(super) const SIGNATURE_LEN: usize = 64;
const DOMAIN: &[u8] = b"BMW-RUNTIME-COMPAT-V1\0";
const INVALID: &str = "native.runtimeVerificationFailed";
const THEME: &str = "ui.theme";
// The reviewed v1 host contract predates explicit per-build reporting.
const V1_CAPABILITIES: [&str; 4] = [
    "ui.layout.tabs",
    "ui.layout.rows",
    "ui.tab-groups",
    "settings.local",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Trust {
    Embedded,
    Github,
    Signed,
}

impl Trust {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::Github => "github",
            Self::Signed => "signed",
        }
    }
}

#[derive(Clone)]
pub(super) struct Features {
    pub(super) capabilities: Vec<String>,
    pub(super) group_border: Option<bool>,
    pub(super) trust: Trust,
}

// Runtimes with stack colors that were published before the v2 sidecar, or that
// a manager includes and so uses before it has downloaded a sidecar.
// Each manifest binds the exact browser images, controller, launcher and adapter.
const STACK_PALETTES: &[(u32, &str)] = &[
    // Brave Release 159.1.101.67, then two for 159.1.101.68.
    (
        3,
        "5028fb475b93cd70c8654c43a401d20611efaf719e28e0df32ddc6c2fb25bbf9",
    ),
    (
        1,
        "4c44d9dfaec50e598c6f1657f506009b564c1b8ec68ba03ad13e3db6787d39ee",
    ),
    (
        3,
        "0163d219646c7737a672e8e7bce95d0b9a811ce0bec17a1123ba4408832af967",
    ),
];

impl Features {
    pub(super) fn qualify_stack_palette(&mut self, revision: u32, manifest_sha256: &str) {
        if STACK_PALETTES.contains(&(revision, manifest_sha256))
            && self.capabilities.iter().any(|c| c == "ui.tab-groups")
            && !self.capabilities.iter().any(|c| c == THEME)
        {
            self.capabilities.push(THEME.into());
            self.group_border = self.group_border.or(Some(true));
        }
    }

    /// Takes over the v2 report. It may only add to what v1 already says.
    pub(super) fn extend(self, v2: Self) -> Res<Self> {
        if v2.group_border != self.group_border || v2.require(&self.capabilities).is_err() {
            return Err(INVALID.into());
        }
        Ok(v2)
    }

    /// The runtime this manager was built with. Every Linux runtime also
    /// has stack colors; a Windows one has to be listed above.
    pub(super) fn embedded() -> Self {
        let mut features = Self::legacy(Trust::Embedded);
        if cfg!(target_os = "linux") {
            features.capabilities.push(THEME.into());
            features.group_border = Some(true);
        }
        features
    }

    pub(super) fn legacy(trust: Trust) -> Self {
        Self {
            capabilities: V1_CAPABILITIES.map(str::to_owned).to_vec(),
            group_border: None,
            trust,
        }
    }

    pub(super) fn require(&self, required: &[String]) -> Res<()> {
        if required
            .iter()
            .all(|capability| self.capabilities.contains(capability))
        {
            Ok(())
        } else {
            Err("native.missingCapabilities".into())
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    schema_version: u32,
    version: String,
    revision: u32,
    manifest_sha256: String,
    capabilities: Vec<String>,
    group_border: bool,
}

pub(super) fn pinned_key() -> Res<Option<[u8; 32]>> {
    option_env!("BMS_RUNTIME_COMPAT_PUBLIC_KEY")
        .map(|value| super::assets::decode_digest(value).ok_or_else(|| INVALID.into()))
        .transpose()
}

pub(super) fn verify(
    key: Option<[u8; 32]>,
    sidecar: Option<&[u8]>,
    signature: Option<&[u8]>,
    manifest: &[u8],
    version: &str,
    revision: u32,
) -> Res<Features> {
    let Some(bytes) = sidecar else {
        return if key.is_none() && signature.is_none() {
            Ok(Features::legacy(Trust::Github))
        } else {
            Err(INVALID.into())
        };
    };
    read(1, key, bytes, signature, manifest, version, revision)
}

/// Reads one sidecar of the given schema.
pub(super) fn read(
    schema: u32,
    key: Option<[u8; 32]>,
    bytes: &[u8],
    signature: Option<&[u8]>,
    manifest: &[u8],
    version: &str,
    revision: u32,
) -> Res<Features> {
    if bytes.len() > assets::MAX_MANIFEST || signature.is_some_and(|sig| sig.len() != SIGNATURE_LEN)
    {
        return Err(INVALID.into());
    }
    let trust = match key {
        Some(key) => {
            let signature = signature.ok_or(INVALID)?;
            let mut message = Vec::with_capacity(DOMAIN.len() + bytes.len());
            message.extend_from_slice(DOMAIN);
            message.extend_from_slice(bytes);
            UnparsedPublicKey::new(&ED25519, key)
                .verify(&message, signature)
                .map_err(|_| INVALID)?;
            Trust::Signed
        }
        None => Trust::Github,
    };
    let metadata: Metadata = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let known = |capability: &str| {
        V1_CAPABILITIES.contains(&capability) || (schema == 2 && capability == THEME)
    };
    let reports = |capability: &str| metadata.capabilities.iter().any(|cap| cap == capability);
    if metadata.schema_version != schema
        || metadata.version != version
        || metadata.revision != revision
        || metadata.manifest_sha256 != assets::sha256(manifest)
        || metadata
            .capabilities
            .iter()
            .enumerate()
            .any(|(index, capability)| {
                !known(capability) || metadata.capabilities[..index].contains(capability)
            })
        || ((metadata.group_border || reports(THEME)) && !reports("ui.tab-groups"))
    {
        return Err(INVALID.into());
    }
    Ok(Features {
        capabilities: metadata.capabilities,
        group_border: Some(metadata.group_border),
        trust,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };

    const BUILD: &str = "159.1.101.63";
    const MANIFEST: &[u8] = b"exact manifest bytes";

    #[test]
    fn theme_requires_both_a_qualified_runtime_and_tab_groups() {
        for &(revision, digest) in STACK_PALETTES {
            let mut features = Features::legacy(Trust::Embedded);
            features.qualify_stack_palette(revision + 1, digest);
            features.qualify_stack_palette(revision, &assets::sha256(MANIFEST));
            assert!(features.require(&["ui.theme".into()]).is_err());
            let mut restricted = features.clone();
            restricted.capabilities.retain(|c| c != "ui.tab-groups");
            restricted.qualify_stack_palette(revision, digest);
            assert!(restricted.require(&["ui.theme".into()]).is_err());
            features.qualify_stack_palette(revision, digest);
            features.qualify_stack_palette(revision, digest);
            assert_eq!(
                features
                    .capabilities
                    .iter()
                    .filter(|c| *c == "ui.theme")
                    .count(),
                1
            );
            assert!(features.require(&["ui.theme".into()]).is_ok());
        }
    }

    #[test]
    fn signed_sidecar_binds_build_revision_manifest_and_feature_report() {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let key = Some(pair.public_key().as_ref().try_into().unwrap());
        let mut bytes = serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "version": BUILD,
            "revision": 9,
            "manifest_sha256": assets::sha256(MANIFEST),
            "capabilities": V1_CAPABILITIES,
            "group_border": false,
        }))
        .unwrap();
        let sig = pair.sign(&[DOMAIN, bytes.as_slice()].concat());
        let sig = Some(sig.as_ref());
        let features = verify(key, Some(&bytes), sig, MANIFEST, BUILD, 9).unwrap();
        assert!(features.trust == Trust::Signed);
        assert_eq!(features.group_border, Some(false));
        assert!(features.require(&["ui.tab-groups".into()]).is_ok());
        assert!(features.require(&["host.inject".into()]).is_err());
        assert!(verify(key, Some(&bytes), sig, MANIFEST, BUILD, 10).is_err());
        assert!(verify(key, Some(&bytes), sig, MANIFEST, "160.1.102.1", 9).is_err());
        assert!(verify(key, Some(&bytes), sig, b"other manifest bytes", BUILD, 9).is_err());
        assert!(verify(key, Some(&bytes), None, MANIFEST, BUILD, 9).is_err());
        assert!(verify(key, None, None, MANIFEST, BUILD, 9).is_err());
        assert!(
            verify(None, Some(&bytes), sig, MANIFEST, BUILD, 9)
                .unwrap()
                .trust
                == Trust::Github
        );
        bytes.push(b' ');
        assert!(verify(key, Some(&bytes), sig, MANIFEST, BUILD, 9).is_err());
    }

    #[test]
    fn stripped_required_capability_blocks_activation_but_optional_outlines_do_not() {
        let metadata = |capabilities, border| {
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "version": BUILD,
                "revision": 1,
                "manifest_sha256": assets::sha256(MANIFEST),
                "capabilities": capabilities,
                "group_border": border,
            }))
            .unwrap()
        };
        let verify_pack = |bytes: Vec<u8>| verify(None, Some(&bytes), None, MANIFEST, BUILD, 1);
        let features = verify_pack(metadata(&V1_CAPABILITIES[..3], false)).unwrap();
        assert_eq!(features.group_border, Some(false));
        assert!(features
            .require(
                &V1_CAPABILITIES[..3]
                    .iter()
                    .map(|cap| cap.to_string())
                    .collect::<Vec<_>>()
            )
            .is_ok());
        assert_eq!(
            features.require(&V1_CAPABILITIES.map(str::to_owned)),
            Err("native.missingCapabilities".into())
        );
        assert!(verify_pack(metadata(&V1_CAPABILITIES[..2], true)).is_err());
        assert!(verify_pack(metadata(&["ui.layout.tabs", "ui.layout.tabs"][..], false)).is_err());
        assert!(verify_pack(metadata(&["unknown"][..], false)).is_err());
    }

    #[test]
    fn v2_adds_stack_colors_without_changing_anything_v1_reports() {
        let sidecar = |schema: u32, capabilities: &[&str], border: bool| {
            serde_json::to_vec(&serde_json::json!({
                "schema_version": schema,
                "version": BUILD,
                "revision": 2,
                "manifest_sha256": assets::sha256(MANIFEST),
                "capabilities": capabilities,
                "group_border": border,
            }))
            .unwrap()
        };
        let theme: Vec<_> = V1_CAPABILITIES.into_iter().chain([THEME]).collect();
        let v1 = |bytes: &[u8]| verify(None, Some(bytes), None, MANIFEST, BUILD, 2);
        let v2 = |bytes: &[u8]| read(2, None, bytes, None, MANIFEST, BUILD, 2);
        let base = || v1(&sidecar(1, &V1_CAPABILITIES, true)).unwrap();
        assert!(base().require(&[THEME.into()]).is_err());

        let colors = base()
            .extend(v2(&sidecar(2, &theme, true)).unwrap())
            .unwrap();
        assert!(colors
            .require(&theme.iter().map(|c| c.to_string()).collect::<Vec<_>>())
            .is_ok());
        assert_eq!(colors.group_border, Some(true));
        let plain = base().extend(v2(&sidecar(2, &V1_CAPABILITIES, true)).unwrap());
        assert!(plain.unwrap().require(&[THEME.into()]).is_err());

        // The versions are not interchangeable, and v2 has no free-form names.
        assert!(v1(&sidecar(1, &theme, true)).is_err());
        assert!(v1(&sidecar(2, &theme, true)).is_err());
        assert!(v2(&sidecar(1, &V1_CAPABILITIES, true)).is_err());
        assert!(v2(&sidecar(2, &["ui.tab-groups", "host.inject"], true)).is_err());
        assert!(v2(&sidecar(2, &["ui.layout.tabs", THEME], false)).is_err());
        // It can't contradict v1.
        let other = v2(&sidecar(2, &theme, false)).unwrap();
        assert!(base().extend(other).is_err());
        let fewer = v2(&sidecar(2, &["ui.tab-groups", THEME], true)).unwrap();
        assert!(base().extend(fewer).is_err());
        // It names one exact runtime, and a manager with a key needs a signature.
        let bytes = sidecar(2, &theme, true);
        assert!(read(2, None, &bytes, None, b"other", BUILD, 2).is_err());
        assert!(read(2, None, &bytes, None, MANIFEST, BUILD, 3).is_err());
        assert!(read(2, Some([7; 32]), &bytes, None, MANIFEST, BUILD, 2).is_err());
    }

    #[test]
    fn legacy_unsigned_feed_keeps_v1_requirements_without_claiming_optional_features() {
        let features = verify(None, None, None, MANIFEST, BUILD, 9).unwrap();
        assert!(features.trust == Trust::Github);
        assert_eq!(features.group_border, None);
        assert!(features
            .require(&V1_CAPABILITIES.map(str::to_owned))
            .is_ok());
    }
}
