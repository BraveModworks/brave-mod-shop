use bms_compatibility::ImageIdentity;
use ring::{digest, signature};
use serde::Deserialize;
use std::collections::HashSet;

pub const SIGNING_DOMAIN: &[u8] = b"BMS-ADAPTER-REGISTRY-V1\0";
const MAX_PAYLOAD: usize = 256 * 1024;
const MAX_ENTRIES: usize = 128;
pub(crate) const MAX_LIFETIME: u64 = 31 * 24 * 60 * 60;
const MAX_IMAGE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_ADAPTER_BYTES: u64 = 64 * 1024 * 1024;
const HOST_ABI: u32 = 1;

/// Persist both fields in trusted host state to reject rollback and equivocation.
/// The caller must protect this state against tampering and rollback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkpoint {
    pub sequence: u64,
    pub payload_sha256: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryError {
    PayloadTooLarge,
    InvalidSignature,
    InvalidSchema,
    InvalidValidity,
    NotYetValid,
    Expired,
    Rollback,
    Equivocation,
    InvalidEntry,
    DuplicateEntry,
    UnsupportedBuild,
    UnsupportedAbi,
    AdapterMismatch,
    PreviewBindingMismatch,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRegistry {
    schema_version: u32,
    sequence: u64,
    issued_at_unix: u64,
    expires_at_unix: u64,
    adapters: Vec<Adapter>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Adapter {
    id: String,
    abi: u32,
    browser: Browser,
    adapter_size: u64,
    adapter_sha256: String,
    supervised_preview: Option<SupervisedPreviewBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct SupervisedPreviewBinding {
    #[serde(deserialize_with = "deserialize_sha256")]
    launcher_sha256: [u8; 32],
    #[serde(deserialize_with = "deserialize_sha256")]
    supervisor_sha256: [u8; 32],
    #[serde(default)]
    interactive: bool,
    #[serde(default)]
    regular_profile: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Browser {
    machine: u16,
    pdb: String,
    guid: String,
    age: u32,
    size: u64,
    sha256: String,
}

fn digest_bytes(bytes: &[u8]) -> [u8; 32] {
    digest::digest(&digest::SHA256, bytes)
        .as_ref()
        .try_into()
        .expect("SHA-256 output length")
}

fn digest_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in digest_bytes(bytes) {
        write!(&mut out, "{byte:02X}").expect("writing to String");
    }
    out
}

fn canonical_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
}

fn deserialize_sha256<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<[u8; 32], D::Error> {
    let value = String::deserialize(deserializer)?;
    if !canonical_hex(&value, 64) {
        return Err(serde::de::Error::custom(
            "expected a canonical SHA-256 digest",
        ));
    }
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        let start = 2 * index;
        *byte =
            u8::from_str_radix(&value[start..start + 2], 16).map_err(serde::de::Error::custom)?;
    }
    Ok(digest)
}

fn valid_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    let alnum = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    !bytes.is_empty()
        && bytes.len() <= 64
        && alnum(bytes[0])
        && alnum(bytes[bytes.len() - 1])
        && bytes.iter().all(|&b| alnum(b) || b == b'-')
}

impl Adapter {
    fn valid(&self) -> bool {
        valid_id(&self.id)
            && self.abi != 0
            && self.browser.machine == 0x8664
            && self.browser.pdb == "chrome.dll.pdb"
            && canonical_hex(&self.browser.guid, 32)
            && self.browser.age != 0
            && (1..=MAX_IMAGE_BYTES).contains(&self.browser.size)
            && canonical_hex(&self.browser.sha256, 64)
            && (1..=MAX_ADAPTER_BYTES).contains(&self.adapter_size)
            && canonical_hex(&self.adapter_sha256, 64)
            && self
                .supervised_preview
                .as_ref()
                .is_none_or(|binding| !binding.regular_profile || binding.interactive)
    }

    fn matches(&self, image: &ImageIdentity) -> bool {
        self.browser.machine == image.codeview.machine
            && self.browser.pdb == image.codeview.pdb
            && self.browser.guid == image.codeview.guid
            && self.browser.age == image.codeview.age
            && self.browser.size == image.size
            && self.browser.sha256 == image.sha256
    }
}

/// Metadata for an approved artifact. The ID identifies the browser-specific
/// registry entry. The SHA-256 identifies the reusable artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdapterArtifact<'a> {
    pub id: &'a str,
    pub size: u64,
    pub sha256: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PreviewPlan {
    pub(crate) checkpoint: Checkpoint,
    pub(crate) adapter_id: String,
    browser_sha256: String,
    adapter_sha256: String,
    supervised_preview: Option<SupervisedPreviewBinding>,
}

impl PreviewPlan {
    pub(crate) fn regular_profile(&self) -> bool {
        self.supervised_preview
            .as_ref()
            .is_some_and(|binding| binding.regular_profile)
    }
}

#[cfg(any(all(windows, feature = "isolated-tab-preview"), test))]
impl PreviewPlan {
    #[cfg(test)]
    pub(crate) fn require_legacy(&self) -> Result<(), RegistryError> {
        if self.supervised_preview.is_some() {
            return Err(RegistryError::PreviewBindingMismatch);
        }
        Ok(())
    }

    /// Require an explicit signed binding for the selected launcher. The
    /// controller must independently verify the supervisor's returned digest.
    pub(crate) fn require_supervised(
        &self,
        launcher_sha256: [u8; 32],
        interactive: bool,
    ) -> Result<[u8; 32], RegistryError> {
        self.supervised_preview
            .as_ref()
            .filter(|binding| {
                !binding.regular_profile
                    && binding.launcher_sha256 == launcher_sha256
                    && binding.interactive == interactive
            })
            .map(|binding| binding.supervisor_sha256)
            .ok_or(RegistryError::PreviewBindingMismatch)
    }

    #[cfg(all(windows, feature = "regular-profile-preview"))]
    pub(crate) fn require_regular(
        &self,
        launcher_sha256: [u8; 32],
    ) -> Result<[u8; 32], RegistryError> {
        self.supervised_preview
            .as_ref()
            .filter(|binding| {
                binding.regular_profile
                    && binding.interactive
                    && binding.launcher_sha256 == launcher_sha256
            })
            .map(|binding| binding.supervisor_sha256)
            .ok_or(RegistryError::PreviewBindingMismatch)
    }
}

/// Authenticated metadata, not an activation authorization. A host supplies the
/// trusted public key, clock, and persistent checkpoint; none comes from a mod.
pub struct VerifiedRegistry {
    wire: WireRegistry,
    checkpoint: Checkpoint,
}

impl VerifiedRegistry {
    /// Signature is raw Ed25519 over SIGNING_DOMAIN followed by exact payload bytes.
    /// No production signing key or trust anchor is shipped in this prototype.
    pub fn verify(
        payload: &[u8],
        detached_signature: &[u8],
        trusted_public_key: &[u8; 32],
        now: u64,
        previous: Option<Checkpoint>,
    ) -> Result<Self, RegistryError> {
        if payload.len() > MAX_PAYLOAD {
            return Err(RegistryError::PayloadTooLarge);
        }
        if detached_signature.len() != 64 {
            return Err(RegistryError::InvalidSignature);
        }
        let mut message = Vec::with_capacity(SIGNING_DOMAIN.len() + payload.len());
        message.extend_from_slice(SIGNING_DOMAIN);
        message.extend_from_slice(payload);
        signature::UnparsedPublicKey::new(&signature::ED25519, trusted_public_key)
            .verify(&message, detached_signature)
            .map_err(|_| RegistryError::InvalidSignature)?;

        let wire: WireRegistry =
            serde_json::from_slice(payload).map_err(|_| RegistryError::InvalidSchema)?;
        if wire.schema_version != 1 || wire.sequence == 0 || wire.adapters.len() > MAX_ENTRIES {
            return Err(RegistryError::InvalidSchema);
        }
        if wire.expires_at_unix <= wire.issued_at_unix
            || wire.expires_at_unix - wire.issued_at_unix > MAX_LIFETIME
        {
            return Err(RegistryError::InvalidValidity);
        }
        let checkpoint = Checkpoint {
            sequence: wire.sequence,
            payload_sha256: digest_bytes(payload),
        };
        if let Some(previous) = previous {
            if checkpoint.sequence < previous.sequence {
                return Err(RegistryError::Rollback);
            }
            if checkpoint.sequence == previous.sequence && checkpoint != previous {
                return Err(RegistryError::Equivocation);
            }
        }
        let mut ids = HashSet::new();
        let mut builds = HashSet::new();
        for adapter in &wire.adapters {
            if !adapter.valid() {
                return Err(RegistryError::InvalidEntry);
            }
            if !ids.insert(&adapter.id) || !builds.insert(&adapter.browser.sha256) {
                return Err(RegistryError::DuplicateEntry);
            }
        }
        let verified = Self { wire, checkpoint };
        verified.check_time(now)?;
        Ok(verified)
    }

    pub fn checkpoint(&self) -> Checkpoint {
        self.checkpoint
    }

    /// Count approved browser-to-adapter mappings.
    pub fn adapter_count(&self) -> usize {
        self.wire.adapters.len()
    }

    #[cfg(all(windows, feature = "isolated-tab-preview"))]
    pub(crate) fn expires_at(&self) -> u64 {
        self.wire.expires_at_unix
    }

    pub(crate) fn check_time(&self, now: u64) -> Result<(), RegistryError> {
        if now < self.wire.issued_at_unix {
            Err(RegistryError::NotYetValid)
        } else if now >= self.wire.expires_at_unix {
            Err(RegistryError::Expired)
        } else {
            Ok(())
        }
    }

    /// Look up the artifact approved for the exact browser image in the current
    /// registry. Preparing a preview still requires the verified artifact bytes.
    pub fn approved_adapter(
        &self,
        image: &ImageIdentity,
        now: u64,
    ) -> Result<AdapterArtifact<'_>, RegistryError> {
        let entry = self.entry_for(image, now)?;
        Ok(AdapterArtifact {
            id: &entry.id,
            size: entry.adapter_size,
            sha256: &entry.adapter_sha256,
        })
    }

    fn entry_for(&self, image: &ImageIdentity, now: u64) -> Result<&Adapter, RegistryError> {
        self.check_time(now)?;
        let entry = self
            .wire
            .adapters
            .iter()
            .find(|entry| entry.matches(image))
            .ok_or(RegistryError::UnsupportedBuild)?;
        if entry.abi != HOST_ABI {
            return Err(RegistryError::UnsupportedAbi);
        }
        Ok(entry)
    }

    pub(crate) fn plan(
        &self,
        image: &ImageIdentity,
        adapter_bytes: &[u8],
        now: u64,
    ) -> Result<PreviewPlan, RegistryError> {
        let entry = self.entry_for(image, now)?;
        if adapter_bytes.len() as u64 != entry.adapter_size
            || digest_hex(adapter_bytes) != entry.adapter_sha256
        {
            return Err(RegistryError::AdapterMismatch);
        }
        Ok(PreviewPlan {
            checkpoint: self.checkpoint,
            adapter_id: entry.id.clone(),
            browser_sha256: image.sha256.clone(),
            adapter_sha256: entry.adapter_sha256.clone(),
            supervised_preview: entry.supervised_preview.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bms_compatibility::CodeView;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::{json, Value};

    fn signed_plan(binding: Option<Value>) -> Result<PreviewPlan, RegistryError> {
        let adapter = b"synthetic adapter fixture";
        let image = ImageIdentity {
            codeview: CodeView {
                machine: 0x8664,
                pdb: "chrome.dll.pdb".into(),
                guid: "AB".repeat(16),
                age: 1,
            },
            size: 42_000,
            sha256: "CD".repeat(32),
        };
        let mut entry = json!({
            "id": "test-adapter",
            "abi": 1,
            "browser": {
                "machine": image.codeview.machine,
                "pdb": image.codeview.pdb,
                "guid": image.codeview.guid,
                "age": image.codeview.age,
                "size": image.size,
                "sha256": image.sha256,
            },
            "adapter_size": adapter.len(),
            "adapter_sha256": digest_hex(adapter),
        });
        if let Some(binding) = binding {
            entry["supervised_preview"] = binding;
        }
        let payload = serde_json::to_vec(&json!({
            "schema_version": 1,
            "sequence": 1,
            "issued_at_unix": 50,
            "expires_at_unix": 100,
            "adapters": [entry],
        }))
        .unwrap();
        let key = Ed25519KeyPair::from_seed_unchecked(&[17; 32]).unwrap();
        let signature = key.sign(&[SIGNING_DOMAIN, &payload].concat());
        let registry = VerifiedRegistry::verify(
            &payload,
            signature.as_ref(),
            key.public_key().as_ref().try_into().unwrap(),
            60,
            None,
        )?;
        let artifact = registry.approved_adapter(&image, 60)?;
        assert_eq!(artifact.id, "test-adapter");
        assert_eq!(artifact.size, adapter.len() as u64);
        assert_eq!(artifact.sha256, digest_hex(adapter));
        registry.plan(&image, adapter, 60)
    }

    #[test]
    fn supervised_and_legacy_admission_require_their_own_signed_bindings() {
        let legacy = signed_plan(None).unwrap();
        assert_eq!(legacy.require_legacy(), Ok(()));
        assert_eq!(
            legacy.require_supervised([0xAB; 32], false),
            Err(RegistryError::PreviewBindingMismatch)
        );

        let supervised = signed_plan(Some(json!({
            "launcher_sha256": "AB".repeat(32),
            "supervisor_sha256": "CD".repeat(32),
        })))
        .unwrap();
        assert_eq!(
            supervised.require_legacy(),
            Err(RegistryError::PreviewBindingMismatch)
        );
        assert_eq!(
            supervised.require_supervised([0xCD; 32], false),
            Err(RegistryError::PreviewBindingMismatch)
        );
        assert_eq!(
            supervised.require_supervised([0xAB; 32], false),
            Ok([0xCD; 32])
        );
        assert_eq!(
            supervised.require_supervised([0xAB; 32], true),
            Err(RegistryError::PreviewBindingMismatch)
        );
        let interactive = signed_plan(Some(json!({
            "launcher_sha256": "AB".repeat(32),
            "supervisor_sha256": "CD".repeat(32),
            "interactive": true,
        })))
        .unwrap();
        assert_eq!(
            interactive.require_supervised([0xAB; 32], true),
            Ok([0xCD; 32])
        );
        assert_eq!(
            interactive.require_supervised([0xAB; 32], false),
            Err(RegistryError::PreviewBindingMismatch)
        );
    }

    #[test]
    fn regular_profile_binding_cannot_authorize_an_isolated_preview() {
        let binding = json!({
            "launcher_sha256": "AB".repeat(32),
            "supervisor_sha256": "CD".repeat(32),
            "interactive": true,
            "regular_profile": true
        });
        let regular = signed_plan(Some(binding.clone())).unwrap();
        assert!(regular.regular_profile());
        assert_eq!(
            regular.require_supervised([0xAB; 32], true),
            Err(RegistryError::PreviewBindingMismatch)
        );
        #[cfg(all(windows, feature = "regular-profile-preview"))]
        assert_eq!(regular.require_regular([0xAB; 32]), Ok([0xCD; 32]));
        let mut invalid = binding;
        invalid["interactive"] = false.into();
        assert_eq!(signed_plan(Some(invalid)), Err(RegistryError::InvalidEntry));
    }

    #[test]
    fn signed_supervisor_binding_rejects_malformed_digests() {
        let plan = signed_plan(Some(json!({
            "launcher_sha256": "AB".repeat(32),
            "supervisor_sha256": "CD",
        })));
        assert_eq!(plan, Err(RegistryError::InvalidSchema));
    }
}
