//! Offline, explicitly pinned development fixture. The fresh signing key
//! is local to this run; it is not a release or production trust root.
#[cfg(all(windows, feature = "isolated-tab-preview"))]
mod qualification {
    use bms_broker::native_command_runtime::Scope;
    use bms_supervisor::{HostStore, InteractivePreviewControl, RuntimeTabPreview, SIGNING_DOMAIN};
    use ring::{
        digest::{digest, SHA256},
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };
    use serde_json::json;
    use std::{
        fs,
        io::{self, IsTerminal, Read},
        path::{Path, PathBuf},
        sync::Arc,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    fn hash(text: &str) -> io::Result<[u8; 32]> {
        if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(io::Error::other("expected SHA-256 hexadecimal pin"));
        }
        let mut result = [0; 32];
        for (index, byte) in result.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)
                .map_err(io::Error::other)?;
        }
        Ok(result)
    }

    fn hex(bytes: &[u8]) -> String {
        use std::fmt::Write;
        bytes
            .iter()
            .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
                write!(&mut out, "{byte:02X}").expect("writing to String");
                out
            })
    }

    fn checked_bytes(path: &Path, limit: u64, expected: [u8; 32]) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(limit + 1)
            .read_to_end(&mut bytes)?;
        if bytes.is_empty()
            || bytes.len() as u64 > limit
            || digest(&SHA256, &bytes).as_ref() != expected
        {
            return Err(io::Error::other(
                "qualification input differs from its reviewed pin",
            ));
        }
        Ok(bytes)
    }

    struct Inputs {
        root: PathBuf,
        version: String,
        package: Vec<u8>,
        package_pin: [u8; 32],
        launcher_pin: [u8; 32],
        adapter_pin: [u8; 32],
        brave_pin: [u8; 32],
        chrome_pin: [u8; 32],
        supervisor_pin: [u8; 32],
        state: PathBuf,
        interactive: bool,
        regular_profile: bool,
        managed: bool,
        #[cfg(feature = "regular-profile-preview")]
        palette_digest: Option<[u8; 32]>,
        max_stack_members: u16,
    }

    impl Inputs {
        fn read() -> io::Result<Self> {
            let mut args: Vec<_> = std::env::args_os().skip(1).collect();
            let palette_digest = args
                .last()
                .and_then(|arg| arg.to_str())
                .and_then(|arg| arg.strip_prefix("--stack-palette-sha256="))
                .map(hash)
                .transpose()?;
            if palette_digest.is_some() {
                args.pop();
            }
            let mut max_stack_members = 0u16;
            let base_len = if args.len() == 12 {
                let raw = args[11]
                    .to_str()
                    .and_then(|value| value.strip_prefix("--max-stack-members="))
                    .ok_or_else(|| io::Error::other("unexpected extra argument"))?;
                let parsed = raw
                    .parse::<u16>()
                    .map_err(|_| io::Error::other("invalid --max-stack-members value"))?;
                if parsed != 0
                    && !(2..=bms_sdk::tab_groups::MAX_TABS).contains(&usize::from(parsed))
                {
                    return Err(io::Error::other("out-of-range --max-stack-members value"));
                }
                max_stack_members = parsed;
                11
            } else {
                args.len()
            };
            let managed = cfg!(feature = "regular-profile-preview")
                && base_len == 11
                && args[10] == "--managed-session";
            if palette_digest.is_some() && !managed {
                return Err(io::Error::other("stack palette requires a managed session"));
            }
            let regular_profile = managed
                || (cfg!(feature = "regular-profile-preview")
                    && base_len == 11
                    && args[10] == "--regular-profile");
            let interactive = regular_profile || (base_len == 11 && args[10] == "--interactive");
            if base_len != 10 && !interactive {
                return Err(io::Error::other("usage: runtime_tab_qualification <fixture-dir> <Brave-version> <package> <package-sha256> <launcher-sha256> <adapter-sha256> <brave-sha256> <chrome-sha256> <supervisor-sha256> <new-state-dir> [--interactive]"));
            }
            let text = |index: usize| {
                args[index]
                    .to_str()
                    .ok_or_else(|| io::Error::other("expected ASCII version or pin"))
            };
            let version = text(1)?.to_owned();
            if version.split('.').count() != 4
                || version.len() > 32
                || !version
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            {
                return Err(io::Error::other("invalid Brave version"));
            }
            let package_pin = hash(text(3)?)?;
            let package = checked_bytes(
                Path::new(&args[2]),
                bms_supervisor::MAX_TAB_PACKAGE_BYTES as u64,
                package_pin,
            )?;
            Ok(Self {
                root: PathBuf::from(&args[0]),
                version,
                package,
                package_pin,
                launcher_pin: hash(text(4)?)?,
                adapter_pin: hash(text(5)?)?,
                brave_pin: hash(text(6)?)?,
                chrome_pin: hash(text(7)?)?,
                supervisor_pin: hash(text(8)?)?,
                state: PathBuf::from(&args[9]),
                interactive,
                regular_profile,
                managed,
                #[cfg(feature = "regular-profile-preview")]
                palette_digest,
                max_stack_members,
            })
        }

        fn application(&self) -> io::Result<PathBuf> {
            #[cfg(feature = "regular-profile-preview")]
            if self.regular_profile {
                return RuntimeTabPreview::installed_regular_application();
            }
            Ok(self.root.join("application"))
        }

        fn lifetime(&self) -> Duration {
            #[cfg(feature = "regular-profile-preview")]
            if self.regular_profile {
                return bms_supervisor::REGULAR_PROFILE_LIMIT;
            }
            Duration::from_secs(300)
        }

        fn registry(&self, now: u64) -> io::Result<Vec<u8>> {
            // Only the reviewed pin enters the registry. Admission hashes the
            // whole image against it, so hashing it here as well would only
            // delay every activation.
            let mut image =
                fs::File::open(self.application()?.join(&self.version).join("chrome.dll"))?;
            let size = image.metadata()?.len();
            let codeview =
                bms_compatibility::read_codeview(&mut image, size).map_err(io::Error::other)?;
            let adapter = checked_bytes(
                &self.root.join("native-module.dll"),
                64 * 1024 * 1024,
                self.adapter_pin,
            )?;
            checked_bytes(
                &std::env::current_exe()?,
                64 * 1024 * 1024,
                self.supervisor_pin,
            )?;
            serde_json::to_vec(&json!({
                "schema_version": 1, "sequence": 1,
                "issued_at_unix": now, "expires_at_unix": now + self.lifetime().as_secs(),
                "adapters": [{
                    "id": "runtime-tab-qualification", "abi": 1,
                    "browser": { "machine": codeview.machine, "pdb": codeview.pdb,
                        "guid": codeview.guid, "age": codeview.age,
                        "size": size, "sha256": hex(&self.chrome_pin) },
                    "adapter_size": adapter.len(), "adapter_sha256": hex(&self.adapter_pin),
                    "supervised_preview": {
                        "launcher_sha256": hex(&self.launcher_pin),
                        "supervisor_sha256": hex(&self.supervisor_pin),
                        "interactive": self.interactive,
                        "regular_profile": self.regular_profile
                    }
                }]
            }))
            .map_err(io::Error::other)
        }
    }

    pub fn run() -> io::Result<()> {
        let input = Inputs::read()?;
        if input.interactive && !input.managed && !io::stdin().is_terminal() {
            return Err(io::Error::other(
                "interactive qualification requires an operator console",
            ));
        }
        if input.managed {
            // The first-party manager obtains exact native consent and retains
            // this private stdin pipe. EOF is also a stop request.
            if io::stdin().is_terminal() {
                return Err(io::Error::other("managed session requires a host pipe"));
            }
            let mut approval = [0; 7];
            io::stdin().read_exact(&mut approval)?;
            if &approval != b"ENABLE\n" {
                return Err(io::Error::other("managed consent refused"));
            }
            #[cfg(feature = "regular-profile-preview")]
            RuntimeTabPreview::validate_regular_host(&input.root, &input.version, &input.state)?;
        } else if input.regular_profile {
            println!(
                "Experimental first-party SDK preview for the installed Brave {}.",
                input.version
            );
            println!("This uses your normal browsing profile, not a disposable test.");
            println!("Only the newly launched regular window can receive the package.");
            println!("The package may change native tab layout and grouping; crashes or incomplete restoration are possible.");
            println!("Approved package SHA-256: {}", hex(&input.package_pin));
            println!("Type ENABLE to grant this exact local session:");
            let mut answer = String::new();
            io::stdin().read_line(&mut answer)?;
            if answer.trim() != "ENABLE" {
                return Err(io::Error::other("regular-profile consent not granted"));
            }
            #[cfg(feature = "regular-profile-preview")]
            RuntimeTabPreview::validate_regular_host(&input.root, &input.version, &input.state)?;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        let payload = input.registry(now)?;
        let (public, signature) = {
            let generated = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                .map_err(|_| io::Error::other("test signing key generation refused"))?;
            let key = Ed25519KeyPair::from_pkcs8(generated.as_ref())
                .map_err(|_| io::Error::other("test signing key refused"))?;
            let public: [u8; 32] = key.public_key().as_ref().try_into().unwrap();
            let mut message = SIGNING_DOMAIN.to_vec();
            message.extend_from_slice(&payload);
            (public, key.sign(&message))
        };
        drop(HostStore::initialize_new(&input.state, public).map_err(io::Error::other)?);
        let (random, mut unused) = bms_supervisor::generate_material()
            .map_err(|_| io::Error::other("scope random source unavailable"))?;
        unused.fill(0);
        let lifetime = u64::from_le_bytes(random[..8].try_into().unwrap()).max(1);
        let preview = RuntimeTabPreview {
            fixture_root: &input.root,
            brave_version: &input.version,
            brave_sha256: input.brave_pin,
            launcher_sha256: input.launcher_pin,
            registry_payload: &payload,
            registry_signature: signature.as_ref(),
            trusted_registry_key: public,
            state_directory: &input.state,
            package: &input.package,
            approved_package_digest: input.package_pin,
            package_expires_at: now + input.lifetime().as_secs(),
            scope: Scope {
                profile: 1,
                window: 1,
                target_generation: lifetime,
                private: false,
            },
            max_stack_members: input.max_stack_members,
        };
        if input.interactive {
            let control = Arc::new(InteractivePreviewControl::new());
            if input.regular_profile {
                println!("Press Enter to disable the mod without terminating Brave. The mod stays on until you do, or until Brave closes.");
            } else {
                println!("Disposable browser fixture only. Press Enter to request authenticated Stop. The session stops before its 180-second deadline.");
            }
            let input_control = Arc::clone(&control);
            std::thread::Builder::new()
                .name("operator-stop".into())
                .spawn(move || {
                    let _ = io::stdin().read(&mut [0u8; 1]);
                    input_control.request_stop();
                })?;
            if input.managed {
                let observed = Arc::clone(&control);
                std::thread::Builder::new()
                    .name("manager-state".into())
                    .spawn(move || {
                        use bms_supervisor::InteractivePreviewState as State;
                        use std::io::Write;
                        let mut running = false;
                        loop {
                            match observed.state() {
                                State::Running if !running => {
                                    let mut output = io::stdout().lock();
                                    if writeln!(output, "BMS_REGULAR_RUNNING_V1")
                                        .and_then(|_| output.flush())
                                        .is_err()
                                    {
                                        observed.request_stop();
                                        return;
                                    }
                                    running = true;
                                }
                                State::Stopped | State::Faulted => return,
                                _ => {}
                            }
                            std::thread::sleep(Duration::from_millis(if running {
                                100
                            } else {
                                20
                            }));
                        }
                    })?;
            }
            #[cfg(feature = "regular-profile-preview")]
            if input.regular_profile {
                preview.run_regular_with_palette(
                    input.lifetime(),
                    &|| Ok(()),
                    &control,
                    input.palette_digest,
                )?;
                if input.managed {
                    use std::io::Write;
                    let parent = input
                        .root
                        .parent()
                        .ok_or_else(|| io::Error::other("missing managed session directory"))?;
                    let mut done = fs::OpenOptions::new()
                        .create_new(true)
                        .write(true)
                        .open(parent.join("runtime-complete"))?;
                    done.write_all(b"authenticated-stock-restoration-v1")?;
                    done.sync_all()?;
                }
                println!("Authenticated regular-profile stock restoration; Brave remains running.");
                return Ok(());
            }
            preview.run_interactive_with_guard(Duration::from_secs(180), &|| Ok(()), &control)?;
        } else {
            preview.verify(Duration::from_secs(180))?;
        }
        println!("runtime-selected isolated package verified; owned job drained; no production activation authority");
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
