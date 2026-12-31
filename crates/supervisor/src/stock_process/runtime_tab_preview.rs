//! Opt-in qualification controller for the fixed, disposable test-image
//! launcher. The separately compiled regular-profile path preserves the
//! installed browser's lifetime and requires a distinct registry binding.
use super::{
    peer_attestation::{attest_browser, live_in_job, PeerProcess},
    OwnedJob,
};
use crate::{
    activation_pipe::ActivationPipe, runtime_tab_channel::RuntimeTabChannel,
    stock_identity::PinnedFile, Control, Coordinator, CoordinatorError, Fallback, HostStore,
    LaunchMode, Phase, PreviewInput, TabPackageOffer, VerifiedRegistry,
};
use bms_broker::native_command_runtime::Scope;
use std::{ffi::OsStr, io, path::Path, time::Duration};

mod fixture;
mod interactive;
mod lease;
#[cfg(feature = "regular-profile-preview")]
mod regular;
use fixture::validate_fixture;
use interactive::RunMode;
pub use interactive::{InteractivePreviewControl, InteractivePreviewState};
use lease::{unix_now, Lease};
#[cfg(feature = "regular-profile-preview")]
pub use regular::RegularBuildDigests;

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
    pub max_stack_members: u16,
}

struct Images {
    launcher: PinnedFile,
    _stock: PinnedFile,
    browser_exe: PinnedFile,
    browser: PinnedFile,
    adapter: PinnedFile,
    _supervisor: PinnedFile,
}

struct Exchange<'a, 'guard> {
    job: &'a OwnedJob,
    images: Images,
    coordinator: &'a mut Coordinator,
    profile: &'a Path,
    lease: &'a mut Lease<'guard>,
    mode: RunMode<'a>,
}

impl RuntimeTabPreview<'_> {
    /// Generate a fresh lifetime for the single, non-private fixture window.
    /// The caller must not accept a scope from the selected package.
    pub fn fresh_scope() -> io::Result<Scope> {
        let (random, mut unused) = crate::generate_material()
            .map_err(|_| io::Error::other("OS random source unavailable"))?;
        unused.fill(0);
        Ok(Scope {
            profile: 1,
            window: 1,
            target_generation: u64::from_le_bytes(random[..8].try_into().unwrap()).max(1),
            private: false,
        })
    }

    /// Run the automated first-party isolated fixture once. Its verified
    /// stock acknowledgment and drained job are both needed to clear recovery.
    pub fn verify(&self, timeout: Duration) -> io::Result<()> {
        self.verify_inner(timeout, None, RunMode::Qualification)
    }

    /// Run the isolated fixture while a trusted first-party caller retains
    /// and revalidates its exact package lease. A refused check retires the
    /// owned job and leaves any armed recovery latch intact.
    pub fn verify_with_guard(
        &self,
        timeout: Duration,
        guard: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        self.verify_inner(timeout, Some(guard), RunMode::Qualification)
    }

    /// Run a separately signed interactive test fixture. Stop is requested by
    /// a trusted host and succeeds only after authenticated restoration and
    /// the owned job drain. No ordinary profile or production grant is added.
    pub fn run_interactive_with_guard(
        &self,
        timeout: Duration,
        guard: &dyn Fn() -> io::Result<()>,
        control: &InteractivePreviewControl,
    ) -> io::Result<()> {
        let session = control.begin()?;
        let check = || {
            control.check_before_activation()?;
            guard()
        };
        let result = self.verify_inner(timeout, Some(&check), RunMode::Interactive(control));
        session.finish(&result);
        result
    }

    fn verify_inner(
        &self,
        timeout: Duration,
        guard: Option<&dyn Fn() -> io::Result<()>>,
        mode: RunMode<'_>,
    ) -> io::Result<()> {
        let profile = match mode {
            #[cfg(feature = "regular-profile-preview")]
            RunMode::Regular(_) => {
                regular::validate_regular(self.fixture_root, self.brave_version)?
            }
            _ => validate_fixture(self.fixture_root, self.brave_version)?,
        };
        let offer = TabPackageOffer::new_with_max_stack_members(
            self.package,
            self.approved_package_digest,
            self.scope,
            true,
            self.max_stack_members,
        )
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
        let lease = match mode {
            #[cfg(feature = "regular-profile-preview")]
            RunMode::Regular(_) => Lease::new_regular,
            _ => Lease::new,
        };
        let mut lease = lease(
            now,
            registry.expires_at().min(self.package_expires_at),
            timeout,
            guard,
        )?;
        mode.check_start(&mut lease)?;
        let (images, mut coordinator) = self.admit(&registry, &mut lease, mode)?;
        let result = self.run_owned(images, &mut coordinator, offer, &profile, &mut lease, mode);
        if result.is_err() {
            let _ = coordinator.runtime_fault();
        }
        result
    }

    fn admit(
        &self,
        registry: &VerifiedRegistry,
        lease: &mut Lease<'_>,
        mode: RunMode<'_>,
    ) -> io::Result<(Images, Coordinator)> {
        let launcher = PinnedFile::verify_sha256(
            &self.fixture_root.join("Brave Stack Tabs Preview.exe"),
            self.launcher_sha256,
        )?;
        let application = match mode {
            #[cfg(feature = "regular-profile-preview")]
            RunMode::Regular(_) => regular::installed_application()?,
            _ => self.fixture_root.join("application"),
        };
        let stock = PinnedFile::verify_sha256(&application.join("brave.exe"), self.brave_sha256)?;
        let browser_exe = PinnedFile::verify_sha256(
            &application.join(if mode.regular() {
                "brave.exe"
            } else {
                "StackTabsBraveTest.exe"
            }),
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
        let supervisor_pin = match mode {
            #[cfg(feature = "regular-profile-preview")]
            RunMode::Regular(_) => plan.require_regular(self.launcher_sha256),
            _ => plan.require_supervised(self.launcher_sha256, mode.interactive()),
        }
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
                .prepare(
                    if mode.regular() {
                        LaunchMode::DailyProfile
                    } else {
                        LaunchMode::IsolatedPreview
                    },
                    Some(input()),
                    lease.check()?,
                )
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
        images: Images,
        coordinator: &mut Coordinator,
        offer: TabPackageOffer,
        profile: &Path,
        lease: &mut Lease<'_>,
        mode: RunMode<'_>,
    ) -> io::Result<()> {
        let (token, argument) = rendezvous()?;
        lease.check()?;
        let pipe =
            ActivationPipe::create(&token, lease.deadline())?.with_lease_clock(lease.clock())?;
        let pipe = match lease.guard() {
            Some(guard) => pipe.with_guard(guard)?,
            None => pipe,
        };
        let launcher = self.fixture_root.join("Brave Stack Tabs Preview.exe");
        images.launcher.verify_observed(&launcher)?;
        lease.check()?;
        let job = match mode {
            #[cfg(feature = "regular-profile-preview")]
            RunMode::Regular(_) => {
                regular::require_closed_brave()?;
                OwnedJob::spawn_retained(&launcher, &[OsStr::new(&argument)], self.fixture_root)?
            }
            _ => OwnedJob::spawn(
                &launcher,
                &[OsStr::new("--window-position=80,80"), OsStr::new(&argument)],
                self.fixture_root,
            )?,
        };
        let result = self.exchange(
            pipe,
            offer,
            Exchange {
                job: &job,
                images,
                coordinator,
                profile,
                lease,
                mode,
            },
        );
        // Only disposable jobs can be forcibly drained. A regular browser
        // remains running on success, failure and controller exit.
        if !mode.regular() {
            job.stop(Duration::from_secs(5))?;
        }
        result?;
        assert_phase(
            coordinator
                .check_deadline(lease.check()?)
                .map_err(state_error)?,
            Phase::StopRequired(Fallback::UserStop),
        )?;
        // The regular path requires the same authenticated stock-restoration
        // acknowledgment; it deliberately does not require the browser to exit.
        assert_phase(
            coordinator.confirm_stopped().map_err(state_error)?,
            Phase::Idle,
        )
    }

    fn exchange(
        &self,
        pipe: ActivationPipe<'_>,
        offer: TabPackageOffer,
        context: Exchange<'_, '_>,
    ) -> io::Result<()> {
        let Exchange {
            job,
            images,
            coordinator,
            profile,
            lease,
            mode,
        } = context;
        lease.check()?;
        pipe.accept()?;
        lease.check()?;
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
        // The installed browser's files must not stay write/delete-pinned
        // throughout an ordinary browsing session. The actual mapped image
        // was just attested and the peer remains bound to its retained handle.
        let _retained_pins = if mode.regular() { None } else { Some(images) };
        lease.check()?;
        let mut channel = RuntimeTabChannel::host(pipe)?;
        channel.expect(Control::Ready)?;
        lease.check()?;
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
        mode.before_activate(lease)?;
        channel.send(Control::Activate)?;
        channel.expect(Control::Ready)?;
        assert_phase(
            coordinator
                .confirm_start(lease.check()?)
                .map_err(state_error)?,
            Phase::Running,
        )?;
        mode.after_activate();
        mode.await_stop(job, profile, lease)?;
        let stop_deadline = mode.stop_deadline(lease.deadline(), std::time::Instant::now());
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
        lease.check()?;
        channel.stop_by(stop_deadline)?;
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
