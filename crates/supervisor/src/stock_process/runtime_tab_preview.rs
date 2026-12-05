//! Opt-in qualification controller for the fixed, disposable test-image
//! launcher. No production trust root or normal-profile activation path.
use super::{
    peer_attestation::{attest_browser, live_in_job, PeerProcess},
    OwnedJob,
};
use crate::{
    activation_pipe::ActivationPipe,
    host_state::{checked_directory, checked_regular_file},
    runtime_tab_channel::RuntimeTabChannel,
    stock_identity::PinnedFile,
    Control, Coordinator, CoordinatorError, Fallback, HostStore, LaunchMode, Phase, PreviewInput,
    TabPackageOffer, VerifiedRegistry,
};
use bms_broker::native_command_runtime::Scope;
use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

mod lease;
use lease::{unix_now, Lease};

/// All paths, pins, scope and the consented digest come from the trusted
/// qualification controller. The package cannot choose any of them.
pub struct RuntimeTabPreview<'a> {
    pub fixture_root: &'a Path,
    pub brave_version: &'a str,
    pub brave_sha256: [u8; 32],
    pub launcher_sha256: [u8; 32],
    pub registry_payload: &'a [u8],
    pub registry_signature: &'a [u8],
    pub trusted_registry_key: [u8; 32],
    pub state_directory: &'a Path,
    pub package: &'a [u8],
    pub approved_package_digest: [u8; 32],
    pub package_expires_at: u64,
    pub scope: Scope,
}

struct Images {
    launcher: PinnedFile,
    _stock: PinnedFile,
    browser_exe: PinnedFile,
    browser: PinnedFile,
    adapter: PinnedFile,
    _supervisor: PinnedFile,
}

struct Exchange<'a> {
    job: &'a OwnedJob,
    images: &'a Images,
    coordinator: &'a mut Coordinator,
    profile: &'a Path,
    lease: &'a mut Lease,
}

impl RuntimeTabPreview<'_> {
    /// Run the automated first-party isolated fixture once. Its verified
    /// stock acknowledgment and drained job are both needed to clear recovery.
    pub fn verify(&self, timeout: Duration) -> io::Result<()> {
        let profile = self.validate_fixture()?;
        let offer =
            TabPackageOffer::new(self.package, self.approved_package_digest, self.scope, true)
                .map_err(|_| io::Error::other("exact preview package or scope refused"))?;
        let now = unix_now()?;
        let registry = VerifiedRegistry::verify(
            self.registry_payload,
            self.registry_signature,
            &self.trusted_registry_key,
            now,
            None,
        )
        .map_err(registry_error)?;
        let mut lease = Lease::new(
            now,
            registry.expires_at().min(self.package_expires_at),
            timeout,
        )?;
        let (images, mut coordinator) = self.admit(&registry, &mut lease)?;
        let result = self.run_owned(&images, &mut coordinator, offer, &profile, &mut lease);
        if result.is_err() {
            let _ = coordinator.runtime_fault();
        }
        result
    }

    fn validate_fixture(&self) -> io::Result<PathBuf> {
        if self.brave_version.is_empty()
            || self.brave_version.len() > 32
            || self.brave_version.split('.').count() != 4
            || !self
                .brave_version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(io::Error::other("expected an exact dotted Brave version"));
        }
        checked_directory(self.fixture_root).map_err(io::Error::other)?;
        let profile = self.fixture_root.join("brave-stack-tabs-lab");
        checked_directory(&profile).map_err(io::Error::other)?;
        checked_regular_file(&profile.join(".brave-stack-tabs-lab")).map_err(io::Error::other)?;
        for entry in fs::read_dir(&profile)? {
            if entry?.file_name() != ".brave-stack-tabs-lab" {
                return Err(io::Error::other("expected a fresh disposable test profile"));
            }
        }
        for page in ["Alpha.html", "Beta.html", "Gamma.html"] {
            checked_regular_file(&self.fixture_root.join(page)).map_err(io::Error::other)?;
        }
        Ok(profile)
    }

    fn admit(
        &self,
        registry: &VerifiedRegistry,
        lease: &mut Lease,
    ) -> io::Result<(Images, Coordinator)> {
        let launcher = PinnedFile::verify_sha256(
            &self.fixture_root.join("Brave Stack Tabs Preview.exe"),
            self.launcher_sha256,
        )?;
        let application = self.fixture_root.join("application");
        let stock = PinnedFile::verify_sha256(&application.join("brave.exe"), self.brave_sha256)?;
        let browser_exe = PinnedFile::verify_sha256(
            &application.join("StackTabsBraveTest.exe"),
            self.brave_sha256,
        )?;
        let mut browser =
            PinnedFile::open(&application.join(self.brave_version).join("chrome.dll"))?;
        let mut adapter = PinnedFile::open(&self.fixture_root.join("native-module.dll"))?;
        let image = browser.browser_identity()?;
        let adapter_bytes = adapter.adapter_bytes()?;
        let now = lease.check()?;
        let plan = registry
            .plan(&image, &adapter_bytes, now)
            .map_err(registry_error)?;
        let supervisor_pin = plan
            .require_supervised(self.launcher_sha256)
            .map_err(registry_error)?;
        let supervisor = PinnedFile::verify_sha256(&std::env::current_exe()?, supervisor_pin)?;
        let store = HostStore::open_existing(self.state_directory, self.trusted_registry_key)
            .map_err(io::Error::other)?;
        let mut coordinator = Coordinator::restore(store).map_err(io::Error::other)?;
        coordinator
            .accept_registry(
                self.registry_payload,
                self.registry_signature,
                lease.check()?,
            )
            .map_err(state_error)?;
        let input = || PreviewInput {
            image: &image,
            adapter_bytes: &adapter_bytes,
        };
        assert_phase(
            coordinator
                .prepare(LaunchMode::IsolatedPreview, Some(input()), lease.check()?)
                .map_err(state_error)?,
            Phase::Prepared,
        )?;
        assert_phase(
            coordinator
                .arm_start(input(), lease.check()?)
                .map_err(state_error)?,
            Phase::Starting,
        )?;
        Ok((
            Images {
                launcher,
                _stock: stock,
                browser_exe,
                browser,
                adapter,
                _supervisor: supervisor,
            },
            coordinator,
        ))
    }

    fn run_owned(
        &self,
        images: &Images,
        coordinator: &mut Coordinator,
        offer: TabPackageOffer,
        profile: &Path,
        lease: &mut Lease,
    ) -> io::Result<()> {
        let (token, argument) = rendezvous()?;
        let pipe = ActivationPipe::create(&token, lease.deadline())?;
        lease.check()?;
        let launcher = self.fixture_root.join("Brave Stack Tabs Preview.exe");
        images.launcher.verify_observed(&launcher)?;
        let args = [OsStr::new("--window-position=80,80"), OsStr::new(&argument)];
        let job = OwnedJob::spawn(&launcher, &args, self.fixture_root)?;
        let result = self.exchange(
            pipe,
            offer,
            Exchange {
                job: &job,
                images,
                coordinator,
                profile,
                lease,
            },
        );
        // Even a refused/failed exchange ends only the owned isolated job.
        let drained = job.stop(Duration::from_secs(5));
        result.and(drained)?;
        assert_phase(
            coordinator
                .check_deadline(lease.check()?)
                .map_err(state_error)?,
            Phase::StopRequired(Fallback::UserStop),
        )?;
        assert_phase(
            coordinator.confirm_stopped().map_err(state_error)?,
            Phase::Idle,
        )
    }

    fn exchange(
        &self,
        pipe: ActivationPipe,
        offer: TabPackageOffer,
        context: Exchange<'_>,
    ) -> io::Result<()> {
        let Exchange {
            job,
            images,
            coordinator,
            profile,
            lease,
        } = context;
        pipe.accept()?;
        let pid = pipe.peer_pid()?;
        let peer = PeerProcess::open(pid)?;
        attest_browser(
            job,
            &peer,
            &images.browser_exe,
            &images.browser,
            &images.adapter,
            lease.deadline(),
        )?;
        if pipe.peer_pid()? != pid || !live_in_job(job, &peer)? {
            return Err(io::Error::other("attested browser pipe peer changed"));
        }
        let mut channel = RuntimeTabChannel::host(pipe)?;
        channel.expect(Control::Ready)?;
        channel.send(Control::Ping)?;
        channel.expect(Control::Pong)?;
        assert_phase(
            coordinator
                .check_deadline(lease.check()?)
                .map_err(state_error)?,
            Phase::Starting,
        )?;
        if !live_in_job(job, &peer)? {
            return Err(io::Error::other("owned peer exited"));
        }
        channel.send_package(offer, self.package)?;
        assert_phase(
            coordinator
                .check_deadline(lease.check()?)
                .map_err(state_error)?,
            Phase::Starting,
        )?;
        channel.send(Control::Activate)?;
        channel.expect(Control::Ready)?;
        assert_phase(
            coordinator
                .confirm_start(lease.check()?)
                .map_err(state_error)?,
            Phase::Running,
        )?;
        await_acceptance(job, profile, lease)?;
        assert_phase(
            coordinator
                .check_deadline(lease.check()?)
                .map_err(state_error)?,
            Phase::Running,
        )?;
        assert_phase(
            coordinator.request_stop().map_err(state_error)?,
            Phase::StopRequired(Fallback::UserStop),
        )?;
        channel.send(Control::Stop)?;
        channel.expect(Control::Stopped)?;
        lease.check()?;
        Ok(())
    }
}

fn rendezvous() -> io::Result<([u8; 32], String)> {
    let (random, mut unused) =
        crate::generate_material().map_err(|_| io::Error::other("OS random source unavailable"))?;
    unused.fill(0);
    let token: [u8; 32] = format!("{:032x}", u128::from_be_bytes(random))
        .into_bytes()
        .try_into()
        .map_err(|_| io::Error::other("invalid rendezvous token length"))?;
    // The random pipe name is a locator, not a session authentication key.
    let argument = format!(
        "--bms-supervised-preview={}:{}",
        std::process::id(),
        std::str::from_utf8(&token).map_err(io::Error::other)?
    );
    Ok((token, argument))
}

fn await_acceptance(job: &OwnedJob, profile: &Path, lease: &mut Lease) -> io::Result<()> {
    use std::io::Read;
    let trace = profile.join("native-drag-trace.log");
    loop {
        lease.check()?;
        job.verify_owned()?;
        if trace.try_exists()? {
            checked_regular_file(&trace).map_err(io::Error::other)?;
            let mut log = Vec::new();
            fs::File::open(&trace)?
                .take(262_145)
                .read_to_end(&mut log)?;
            if log.len() > 262_144 {
                return Err(io::Error::other("preview trace exceeds limit"));
            }
            for line in log.split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii) {
                if line == b"stack-sdk test: waiting for authenticated stock restoration" {
                    // This is a readiness signal only. Verified restoration
                    // is independently acknowledged on the attested channel.
                    return Ok(());
                }
                if line == b"stack-sdk test: native checks timed out" {
                    return Err(io::Error::other("native visual checks timed out"));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn assert_phase(actual: Phase, expected: Phase) -> io::Result<()> {
    if actual != expected {
        return Err(io::Error::other(format!(
            "expected preview phase {expected:?}, got {actual:?}"
        )));
    }
    Ok(())
}
fn state_error(error: CoordinatorError) -> io::Error {
    io::Error::other(format!("durable preview state: {error:?}"))
}
fn registry_error(error: crate::RegistryError) -> io::Error {
    io::Error::other(format!("signed preview registry rejected: {error:?}"))
}
