//! Trusted host-only adapter for the fixed Windows qualification fixture.
use super::IsolatedPreviewLease;
use bms_supervisor::{InteractivePreviewControl, RuntimeTabPreview};
use sha2::{Digest, Sha256};
use std::{io, path::Path, time::Duration};

/// Out-of-band reviewed fixture inputs. No package or scope fields can be
/// supplied by the catalog, and the registry trust root is independent.
pub struct RuntimeTabFixture<'a> {
    pub fixture_root: &'a Path,
    pub brave_version: &'a str,
    pub brave_sha256: [u8; 32],
    pub launcher_sha256: [u8; 32],
    pub registry_payload: &'a [u8],
    pub registry_signature: &'a [u8],
    pub trusted_registry_key: [u8; 32],
    pub state_directory: &'a Path,
}

impl IsolatedPreviewLease<'_> {
    /// Qualify the exact catalog-installed package in the isolated test image.
    /// The store remains exclusively borrowed through attestation, operation,
    /// restoration and job termination. A failed drain is a recovery fault.
    /// This does not grant daily-profile or production activation authority.
    pub fn verify_runtime_tab_preview(
        &self,
        fixture: RuntimeTabFixture<'_>,
        timeout: Duration,
    ) -> io::Result<()> {
        self.runtime_preview(fixture)?
            .verify_with_guard(timeout, &|| self.check_preview_package())
    }

    /// Run an operator-controlled disposable fixture with the installed
    /// package lease held until the authenticated stop and owned job drain.
    /// An interactive binding in the independently signed adapter registry
    /// is required. This is not a daily-profile or production activation API.
    pub fn run_interactive_tab_preview(
        &self,
        fixture: RuntimeTabFixture<'_>,
        timeout: Duration,
        control: &InteractivePreviewControl,
    ) -> io::Result<()> {
        self.runtime_preview(fixture)?.run_interactive_with_guard(
            timeout,
            &|| self.check_preview_package(),
            control,
        )
    }

    fn check_preview_package(&self) -> io::Result<()> {
        self.verified_package()
            .map(|_| ())
            .map_err(io::Error::other)
    }

    fn runtime_preview<'a>(
        &'a self,
        fixture: RuntimeTabFixture<'a>,
    ) -> io::Result<RuntimeTabPreview<'a>> {
        let package = self.verified_package().map_err(io::Error::other)?;
        // The signed target digest was checked against these exact bytes at
        // lease admission and again against the installed object above.
        let approved_package_digest = Sha256::digest(package.bytes()).into();
        let expiry = u64::try_from(self.expires_at().as_second()).map_err(io::Error::other)?;
        Ok(RuntimeTabPreview {
            fixture_root: fixture.fixture_root,
            brave_version: fixture.brave_version,
            brave_sha256: fixture.brave_sha256,
            launcher_sha256: fixture.launcher_sha256,
            registry_payload: fixture.registry_payload,
            registry_signature: fixture.registry_signature,
            trusted_registry_key: fixture.trusted_registry_key,
            state_directory: fixture.state_directory,
            package: package.bytes(),
            approved_package_digest,
            package_expires_at: expiry,
            scope: RuntimeTabPreview::fresh_scope()?,
            max_stack_members: 0,
        })
    }
}
