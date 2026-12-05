//! A bounded authenticated description of an exact approved SDK package.
//! The transport sends the package bytes separately and verifies them against
//! this description before making them available to the isolated UI thread.
use crate::ProtocolError;
use bms_broker::{
    native_command_runtime::{RuntimeError, Scope},
    native_tab_group_runtime::TabGroupRuntime,
};

pub const MAX_TAB_PACKAGE_BYTES: usize = 512 * 1024;
pub(crate) const OFFER_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabPackageOffer {
    length: u32,
    digest: [u8; 32],
    scope: Scope,
}

impl TabPackageOffer {
    /// Trusted controller input, not a proof of signature, peer identity,
    /// consent or exclusive browser ownership. The controller checks those
    /// independently before provisioning the private channel.
    pub fn new(
        bytes: &[u8],
        approved_digest: [u8; 32],
        scope: Scope,
        exclusive_slot: bool,
    ) -> Result<Self, RuntimeError> {
        if !(1..=MAX_TAB_PACKAGE_BYTES).contains(&bytes.len()) {
            return Err(RuntimeError::InvalidBundle);
        }
        TabGroupRuntime::from_approved_bytes(bytes, Some(approved_digest), scope, exclusive_slot)?;
        Ok(Self {
            length: bytes.len() as u32,
            digest: approved_digest,
            scope,
        })
    }

    pub fn length(self) -> usize {
        self.length as usize
    }

    pub fn digest(self) -> [u8; 32] {
        self.digest
    }

    pub fn scope(self) -> Scope {
        self.scope
    }

    /// Revalidate the actual received bytes, not a separately opened file.
    pub fn verify(self, bytes: &[u8]) -> Result<(), RuntimeError> {
        if bytes.len() != self.length() {
            return Err(RuntimeError::InvalidBundle);
        }
        Self::new(bytes, self.digest, self.scope, true)?;
        Ok(())
    }

    pub(crate) fn to_wire(self) -> [u8; OFFER_BYTES] {
        let mut wire = [0; OFFER_BYTES];
        wire[..4].copy_from_slice(&1u32.to_le_bytes());
        wire[4..8].copy_from_slice(&self.length.to_le_bytes());
        wire[8..16].copy_from_slice(&self.scope.profile.to_le_bytes());
        wire[16..24].copy_from_slice(&self.scope.window.to_le_bytes());
        wire[24..32].copy_from_slice(&self.scope.target_generation.to_le_bytes());
        wire[32..].copy_from_slice(&self.digest);
        wire
    }

    pub(crate) fn from_wire(wire: &[u8; OFFER_BYTES]) -> Result<Self, ProtocolError> {
        let version = u32::from_le_bytes(wire[..4].try_into().unwrap());
        let length = u32::from_le_bytes(wire[4..8].try_into().unwrap());
        let scope = Scope {
            profile: u64::from_le_bytes(wire[8..16].try_into().unwrap()),
            window: u64::from_le_bytes(wire[16..24].try_into().unwrap()),
            target_generation: u64::from_le_bytes(wire[24..32].try_into().unwrap()),
            private: false,
        };
        if version != 1
            || !(1..=MAX_TAB_PACKAGE_BYTES).contains(&(length as usize))
            || scope.profile == 0
            || scope.window == 0
            || scope.target_generation == 0
        {
            return Err(ProtocolError::BadHeader);
        }
        Ok(Self {
            length,
            scope,
            digest: wire[32..].try_into().unwrap(),
        })
    }
}
