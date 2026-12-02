//! Host-only chooser callback coordination. Not part of the guest protocol.
//! The caller must independently attest the adapter, isolated browser and consent.
use bms_sdk::file_chooser::{
    Choice, ChooserSession, FileChooserPolicy, Request, Scope, Start, Token,
};
use bms_sdk::verify_package;
use ring::digest::{digest, SHA256};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeError {
    InvalidBundle,
    ConsentRequired,
    Stale,
    Refused,
    RecoveryRequired,
}

/// Candidate IDs are opaque to the host policy and are scoped to one picker.
/// A trusted UI port must resolve them and enforce the original browser checks.
/// No raw paths or guest-provided commands cross this boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    Recent(Vec<u64>),
    ClipboardImage(u64),
    CopiedFiles(Vec<u64>),
    BrowseStock,
    Cancel,
}

impl Selection {
    fn policy_choice(&self) -> Option<Choice> {
        fn count(ids: &[u64]) -> Option<u8> {
            if ids.is_empty() || ids.len() > 16 {
                return None;
            }
            let unique: BTreeSet<_> = ids.iter().copied().collect();
            if unique.len() != ids.len() || unique.contains(&0) {
                return None;
            }
            Some(ids.len() as u8)
        }
        Some(match self {
            Self::Recent(ids) => Choice::Recent { count: count(ids)? },
            Self::ClipboardImage(id) if *id != 0 => Choice::ClipboardImage,
            Self::ClipboardImage(_) => return None,
            Self::CopiedFiles(ids) => Choice::CopiedFiles { count: count(ids)? },
            Self::BrowseStock => Choice::BrowseStock,
            Self::Cancel => Choice::Cancel,
        })
    }
}

/// A native callback may be known retired, definitely not delivered, or
/// indeterminate. Never retry an indeterminate callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Callback {
    Delivered,
    Retired,
    Refused,
    Fault,
}

/// Implemented only by an independently reviewed, attested first-party
/// adapter on the browser UI thread. Each native request has one owned
/// listener. `finish` must revalidate its lifetime, active document, explicit
/// picker choice, candidate ownership and original Chromium access checks
/// atomically with delivery. A refused result guarantees no callback occurred.
/// Cancel must safely release even a navigated or retired request.
/// No method is callable through the guest channel.
pub trait ChooserPort {
    fn finish(&mut self, request: Request, selection: &Selection) -> Callback;
}

/// Returned before intercepting a new native request. Stock means leave the
/// original browser path untouched. Open transfers responsibility for that
/// request to this coordinator; a duplicate must not open a second picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Begin {
    Stock,
    Existing(Token),
    Open {
        token: Token,
        policy: FileChooserPolicy,
    },
}

/// Single-threaded, window-scoped host boundary. Construct only after an
/// explicit, independently approved digest and scope. The digest is not
/// signature or native activation authority. The supervisor must still
/// enforce its actual registry, consent, profile and recovery gates.
pub struct ChooserRuntime {
    session: ChooserSession,
    policy: FileChooserPolicy,
    active: Option<(Token, Request)>,
    recovery: bool,
}

impl ChooserRuntime {
    pub fn from_approved_bytes(
        bytes: &[u8],
        approved_digest: Option<[u8; 32]>,
        profile: u64,
        window: u64,
    ) -> Result<Self, RuntimeError> {
        let package = verify_package(bytes).map_err(|_| RuntimeError::InvalidBundle)?;
        let policy = package.file_chooser().ok_or(RuntimeError::InvalidBundle)?;
        let approved = approved_digest.ok_or(RuntimeError::ConsentRequired)?;
        if digest(&SHA256, bytes).as_ref() != approved {
            return Err(RuntimeError::ConsentRequired);
        }
        let session = ChooserSession::new(policy, profile, window, true)
            .map_err(|_| RuntimeError::Refused)?;
        Ok(Self {
            session,
            policy,
            active: None,
            recovery: false,
        })
    }

    pub fn recovery_required(&self) -> bool {
        self.recovery
    }

    fn fault(&mut self) -> RuntimeError {
        // If callback ownership is uncertain, revoke permanently and require
        // the supervisor's owned-preview stop/recovery. Never retry selection.
        self.session.revoke();
        self.active = None;
        self.recovery = true;
        RuntimeError::RecoveryRequired
    }

    fn cancel_token(
        &mut self,
        port: &mut impl ChooserPort,
        token: Token,
    ) -> Result<(), RuntimeError> {
        let Some((current, request)) = self.active.take() else {
            return Err(self.fault());
        };
        if current != token {
            return Err(self.fault());
        }
        match port.finish(request, &Selection::Cancel) {
            Callback::Delivered | Callback::Retired => Ok(()),
            Callback::Refused | Callback::Fault => Err(self.fault()),
        }
    }

    pub fn begin(
        &mut self,
        port: &mut impl ChooserPort,
        request: Request,
    ) -> Result<Begin, RuntimeError> {
        if self.recovery {
            return Err(RuntimeError::RecoveryRequired);
        }
        match self
            .session
            .begin(request)
            .map_err(|_| RuntimeError::Stale)?
        {
            Start::Stock { superseded } => {
                if let Some(old) = superseded {
                    self.cancel_token(port, old)?;
                }
                Ok(Begin::Stock)
            }
            Start::Existing(token) => {
                if self.active != Some((token, request)) {
                    return Err(self.fault());
                }
                Ok(Begin::Existing(token))
            }
            Start::Open { token, superseded } => {
                if let Some(old) = superseded {
                    self.cancel_token(port, old)?;
                } else if self.active.is_some() {
                    return Err(self.fault());
                }
                self.active = Some((token, request));
                Ok(Begin::Open {
                    token,
                    policy: self.policy,
                })
            }
        }
    }

    /// Complete a trusted picker action. Malformed/stale choices do not
    /// consume a current request. A native refusal consumes it and cancels
    /// once; a native fault latches recovery without guessing what happened.
    pub fn choose(
        &mut self,
        port: &mut impl ChooserPort,
        token: Token,
        scope: Scope,
        selection: Selection,
    ) -> Result<(), RuntimeError> {
        if self.recovery {
            return Err(RuntimeError::RecoveryRequired);
        }
        let (current, request) = self.active.ok_or(RuntimeError::Stale)?;
        if current != token || request.scope != scope {
            return Err(RuntimeError::Stale);
        }
        let choice = selection.policy_choice().ok_or(RuntimeError::Refused)?;
        self.session
            .complete(token, scope, choice)
            .map_err(|_| RuntimeError::Refused)?;
        self.active = None;
        match port.finish(request, &selection) {
            Callback::Delivered | Callback::Retired => Ok(()),
            Callback::Refused if selection != Selection::Cancel => {
                match port.finish(request, &Selection::Cancel) {
                    Callback::Delivered | Callback::Retired => Err(RuntimeError::Refused),
                    Callback::Refused | Callback::Fault => Err(self.fault()),
                }
            }
            Callback::Refused | Callback::Fault => Err(self.fault()),
        }
    }

    /// Navigation/frame destruction invalidates only the matching document.
    pub fn invalidate(
        &mut self,
        port: &mut impl ChooserPort,
        scope: Scope,
    ) -> Result<(), RuntimeError> {
        if self.recovery {
            return Err(RuntimeError::RecoveryRequired);
        }
        if let Some(token) = self.session.invalidate(scope) {
            self.cancel_token(port, token)?;
        }
        Ok(())
    }

    /// Explicitly revoke before adapter loss/window teardown. Do not destroy
    /// the runtime while it still owns a native request.
    pub fn revoke(&mut self, port: &mut impl ChooserPort) -> Result<(), RuntimeError> {
        if self.recovery {
            return Err(RuntimeError::RecoveryRequired);
        }
        if let Some(token) = self.session.revoke() {
            self.cancel_token(port, token)?;
        }
        Ok(())
    }
}
