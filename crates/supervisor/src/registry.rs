use bms_compatibility::ImageIdentity;
use ring::{digest, signature};
use serde::Deserialize;
use std::collections::HashSet;

pub const SIGNING_DOMAIN: &[u8] = b"BMS-ADAPTER-REGISTRY-V1\0";
const MAX_PAYLOAD: usize = 256 * 1024;
const MAX_ENTRIES: usize = 128;
const MAX_LIFETIME: u64 = 31 * 24 * 60 * 60;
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
        Ok(AdapterArtifact {
            id: &entry.id,
            size: entry.adapter_size,
            sha256: &entry.adapter_sha256,
        })
    }

    pub(crate) fn plan(
        &self,
        image: &ImageIdentity,
        adapter_bytes: &[u8],
        now: u64,
    ) -> Result<PreviewPlan, RegistryError> {
        let artifact = self.approved_adapter(image, now)?;
        if adapter_bytes.len() as u64 != artifact.size
            || digest_hex(adapter_bytes) != artifact.sha256
        {
            return Err(RegistryError::AdapterMismatch);
        }
        Ok(PreviewPlan {
            checkpoint: self.checkpoint,
            adapter_id: artifact.id.to_owned(),
            browser_sha256: image.sha256.clone(),
            adapter_sha256: artifact.sha256.to_owned(),
        })
    }
}
