//! Trusted, digest-bound command dispatch for isolated preview adapters.
//! No guest endpoint, native command IDs, rendering or activation authority.
use bms_sdk::{
    commands::{Activation, CommandAction, CommandPolicy, CommandSession, SessionToken},
    sidebar::{SidebarOpen, SidebarPolicy, SidebarSession},
    verify_package, ValidatedMod,
};
use ring::digest::{digest, SHA256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeError {
    InvalidBundle,
    ConsentRequired,
    Refused,
    Retired,
    RecoveryRequired,
}

/// Trusted adapter scope; never constructed from author or guest JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    pub profile: u64,
    pub window: u64,
    pub target_generation: u64,
    pub private: bool,
}

/// An attested UI callback, bound to a profile and SDK session lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeActivation {
    pub profile: u64,
    pub event: Activation,
}

/// Refused means definitely no action occurred. Retired means the target
/// no longer exists and nothing was executed. Fault means uncertain outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dispatch {
    Executed,
    Refused,
    Retired,
    Fault,
}

/// Implement only in a reviewed first-party adapter, synchronously on the
/// browser UI thread. Atomically revalidate the profile/window, target
/// generation, visible control lifetime, actual user gesture, private state
/// and native enabled state before mapping the typed action to stock Brave.
/// Return Refused or Retired only when execution definitely did not occur.
/// Never enqueue, retry, accept raw command IDs or expose this port to guests.
pub trait CommandPort {
    fn dispatch_if_current(
        &mut self,
        activation: NativeActivation,
        action: CommandAction,
    ) -> Dispatch;
}

enum Session {
    Commands(CommandSession, CommandPolicy),
    Sidebar(SidebarSession),
}

impl Session {
    fn token(&self) -> SessionToken {
        match self {
            Self::Commands(session, _) => session.token(),
            Self::Sidebar(session) => session.token(),
        }
    }

    fn activate(&mut self, event: Activation) -> Result<CommandAction, RuntimeError> {
        match self {
            Self::Commands(session, _) => session.activate(event),
            Self::Sidebar(session) => session.activate(event),
        }
        .map_err(|_| RuntimeError::Refused)
    }

    fn advance(&mut self, generation: u64) -> Result<(), RuntimeError> {
        match self {
            Self::Commands(session, _) => session.advance_target(generation),
            Self::Sidebar(session) => session.advance_target(generation),
        }
        .map_err(|_| RuntimeError::Refused)
    }

    fn revoke(&mut self) {
        match self {
            Self::Commands(session, _) => session.revoke(),
            Self::Sidebar(session) => session.close(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Active,
    Retired,
    RecoveryRequired,
}

/// Single-window host coordinator for an exact approved developer bundle.
/// A digest is not a signature, nor permission to launch or modify Brave.
/// The supervisor remains responsible for adapter attestation, durable
/// recovery, isolated profile verification and removal of native controls.
pub struct CommandRuntime {
    profile: u64,
    session: Session,
    state: State,
}

pub(super) fn approved_package(
    bytes: &[u8],
    approved_digest: Option<[u8; 32]>,
) -> Result<ValidatedMod, RuntimeError> {
    let package = verify_package(bytes).map_err(|_| RuntimeError::InvalidBundle)?;
    let approved = approved_digest.ok_or(RuntimeError::ConsentRequired)?;
    if digest(&SHA256, bytes).as_ref() != approved {
        return Err(RuntimeError::ConsentRequired);
    }
    Ok(package)
}

impl CommandRuntime {
    pub fn from_approved_bytes(
        bytes: &[u8],
        approved_digest: Option<[u8; 32]>,
        scope: Scope,
    ) -> Result<Self, RuntimeError> {
        let package = approved_package(bytes, approved_digest)?;
        let policy = package.commands().ok_or(RuntimeError::InvalidBundle)?;
        let session = CommandSession::new(
            &package,
            scope.window,
            scope.target_generation,
            scope.private,
            true,
        )
        .map_err(|_| RuntimeError::Refused)?;
        Self::new(scope.profile, Session::Commands(session, policy.clone()))
    }

    /// Opening a sidebar additionally needs a trusted gesture and free slot.
    /// Closing is terminal; reopening requires fresh consent/scope checks.
    pub fn open_sidebar(
        bytes: &[u8],
        approved_digest: Option<[u8; 32]>,
        scope: Scope,
        user_gesture: bool,
        slot_available: bool,
    ) -> Result<Self, RuntimeError> {
        let package = approved_package(bytes, approved_digest)?;
        if package.sidebar().is_none() {
            return Err(RuntimeError::InvalidBundle);
        }
        let session = SidebarSession::open(
            &package,
            SidebarOpen {
                window: scope.window,
                target_generation: scope.target_generation,
                private: scope.private,
                granted: true,
                user_gesture,
                slot_available,
            },
        )
        .map_err(|_| RuntimeError::Refused)?;
        Self::new(scope.profile, Session::Sidebar(session))
    }

    fn new(profile: u64, session: Session) -> Result<Self, RuntimeError> {
        if profile == 0 {
            return Err(RuntimeError::Refused);
        }
        Ok(Self {
            profile,
            session,
            state: State::Active,
        })
    }

    pub fn token(&self) -> SessionToken {
        self.session.token()
    }

    pub fn command_policy(&self) -> Option<&CommandPolicy> {
        match &self.session {
            Session::Commands(_, policy) if self.state == State::Active => Some(policy),
            _ => None,
        }
    }

    pub fn sidebar_policy(&self) -> Option<&SidebarPolicy> {
        match &self.session {
            Session::Sidebar(session) if self.state == State::Active => {
                session.visible_policy(false)
            }
            _ => None,
        }
    }

    pub fn recovery_required(&self) -> bool {
        self.state == State::RecoveryRequired
    }

    fn active(&self) -> Result<(), RuntimeError> {
        match self.state {
            State::Active => Ok(()),
            State::Retired => Err(RuntimeError::Retired),
            State::RecoveryRequired => Err(RuntimeError::RecoveryRequired),
        }
    }

    pub fn advance_target(&mut self, generation: u64) -> Result<(), RuntimeError> {
        self.active()?;
        self.session.advance(generation)
    }

    /// Consume the SDK activation before calling the native port. Even a
    /// definite refusal cannot replay that event; an uncertain outcome
    /// revokes the runtime and demands owned-preview recovery.
    pub fn dispatch(
        &mut self,
        port: &mut impl CommandPort,
        activation: NativeActivation,
    ) -> Result<(), RuntimeError> {
        self.active()?;
        if activation.profile != self.profile {
            return Err(RuntimeError::Refused);
        }
        let action = self.session.activate(activation.event)?;
        match port.dispatch_if_current(activation, action) {
            Dispatch::Executed => Ok(()),
            Dispatch::Refused => Err(RuntimeError::Refused),
            Dispatch::Retired => {
                self.revoke();
                Err(RuntimeError::Retired)
            }
            Dispatch::Fault => {
                self.session.revoke();
                self.state = State::RecoveryRequired;
                Err(RuntimeError::RecoveryRequired)
            }
        }
    }

    /// Terminal, including on consent revocation, window close or slot loss.
    /// Cannot clear a recovery latch after an uncertain native outcome.
    pub fn revoke(&mut self) {
        self.session.revoke();
        if self.state == State::Active {
            self.state = State::Retired;
        }
    }
}
