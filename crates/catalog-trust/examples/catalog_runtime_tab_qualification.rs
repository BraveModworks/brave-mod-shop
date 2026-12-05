//! Trusted, offline first-party qualification caller. An independently
//! provisioned catalog root and signed adapter registry are mandatory.
#[cfg(all(windows, feature = "isolated-tab-preview"))]
mod qualification {
    use bms_catalog_trust::{OfflineInstallStore, PreviewLeaseRequest, RuntimeTabFixture};
    use bms_supervisor::{HostStore, VerifiedRegistry};
    use serde::Deserialize;
    use std::{
        collections::BTreeMap,
        fs::File,
        io::{self, Read},
        path::{Path, PathBuf},
        time::Duration,
    };

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct HostConfig {
        store_directory: PathBuf,
        catalog_root_pin: PathBuf,
        fixture_root: PathBuf,
        brave_version: String,
        brave_sha256: String,
        launcher_sha256: String,
        registry_payload: PathBuf,
        registry_signature: PathBuf,
        trusted_registry_key: String,
        state_directory: PathBuf,
        initialize_state: bool,
        selection: PreviewLeaseRequest,
    }

    fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.is_empty() || bytes.len() as u64 > limit {
            return Err(io::Error::other("qualification input size refused"));
        }
        Ok(bytes)
    }

    fn pin(text: &str) -> io::Result<[u8; 32]> {
        hex::decode(text)
            .map_err(io::Error::other)?
            .try_into()
            .map_err(|_| io::Error::other("expected an exact 32-byte pin"))
    }

    fn read_mirror(path: &Path) -> io::Result<BTreeMap<String, Vec<u8>>> {
        let files: BTreeMap<String, String> =
            serde_json::from_slice(&read(path, 68 * 1024 * 1024)?)?;
        files
            .into_iter()
            .map(|(name, bytes)| {
                hex::decode(bytes)
                    .map(|bytes| (name, bytes))
                    .map_err(io::Error::other)
            })
            .collect()
    }

    pub fn run() -> io::Result<()> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let [host, mirror, consent] = args.as_slice() else {
            return Err(io::Error::other("usage: catalog_runtime_tab_qualification <trusted-host-config.json> <offline-mirror.json> --approve-exact-preview"));
        };
        if consent != "--approve-exact-preview" {
            return Err(io::Error::other("separate preview consent required"));
        }
        let host: HostConfig = serde_json::from_slice(&read(Path::new(host), 64 * 1024)?)?;
        if !host.selection.activation_confirmed {
            return Err(io::Error::other("exact installed package consent required"));
        }
        qualify(host, read_mirror(Path::new(mirror))?)
    }

    fn qualify(host: HostConfig, files: BTreeMap<String, Vec<u8>>) -> io::Result<()> {
        let mut store = OfflineInstallStore::open(
            &host.store_directory,
            read(&host.catalog_root_pin, 1024 * 1024)?,
        )
        .map_err(io::Error::other)?;
        let payload = read(&host.registry_payload, 256 * 1024)?;
        let signature = read(&host.registry_signature, 64)?;
        let registry_key = pin(&host.trusted_registry_key)?;
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let lease = runtime
            .block_on(store.lease_isolated_preview(files, host.selection))
            .map_err(io::Error::other)?;

        if host.initialize_state {
            let now =
                u64::try_from(jiff::Timestamp::now().as_second()).map_err(io::Error::other)?;
            VerifiedRegistry::verify(&payload, &signature, &registry_key, now, None)
                .map_err(|_| io::Error::other("signed fixture registry refused"))?;
            // Explicit first provisioning only; never clear existing recovery.
            drop(
                HostStore::initialize_new(&host.state_directory, registry_key)
                    .map_err(io::Error::other)?,
            );
        }
        lease.verify_runtime_tab_preview(
            RuntimeTabFixture {
                fixture_root: &host.fixture_root,
                brave_version: &host.brave_version,
                brave_sha256: pin(&host.brave_sha256)?,
                launcher_sha256: pin(&host.launcher_sha256)?,
                registry_payload: &payload,
                registry_signature: &signature,
                trusted_registry_key: registry_key,
                state_directory: &host.state_directory,
            },
            Duration::from_secs(180),
        )?;
        drop(lease);
        println!("Catalog-selected isolated package verified; owned job drained.");
        Ok(())
    }
}

#[cfg(all(windows, feature = "isolated-tab-preview"))]
fn main() -> std::io::Result<()> {
    qualification::run()
}

#[cfg(not(all(windows, feature = "isolated-tab-preview")))]
fn main() {
    eprintln!("This qualification fixture requires Windows and isolated-tab-preview.");
    std::process::exit(1);
}
