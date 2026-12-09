//! Synthetic, deny-by-default broker policy. No native browser, IPC listener or guest execution.
#![forbid(unsafe_code)]

use bms_sdk::row_layout::RowPlan;
use bms_sdk::row_policy::RowPolicy;
use bms_sdk::rows::{RowModel, RowSnapshot};
use bms_sdk::{Layout, MockHost, SettingValue, ValidatedMod, STOCK_LAYOUT};
use ring::rand::{SecureRandom, SystemRandom};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

mod channel;
pub mod chooser_runtime;
mod declared_rows;
mod hook_events;
pub mod native_command_runtime;
mod native_recovery;
mod native_rows;
pub mod native_tab_group_runtime;
mod protocol;
mod row_claims;
pub mod tab_group_values;
mod worker;
pub use channel::{ChannelError, GuestChannel, HostChannel, MAX_PACKET_BYTES};
pub use native_recovery::{
    NativeObservation, NativeReconcileOutcome, NativeRowTarget, NativeTargetError,
};
pub use native_rows::{NativeRowModel, NativeRowPlan};
pub use worker::{run_declarative_worker, WorkerError, MAX_WORKER_BYTES, MAX_WORKER_STEPS};

pub const MAX_FRAME_BYTES: usize = 12 * 1024;
pub const MAX_WINDOWS: usize = 32;
pub const MAX_SESSIONS: usize = 32;
pub const SESSION_BURST: u64 = 16;
pub const GLOBAL_BURST: u64 = 128;
const REFILL_MS: u64 = 100;
const GLOBAL_REFILL_MS: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    PermissionDenied,
    UnsupportedBuild,
    InvalidHandle,
    StaleState,
    Conflict,
    InvalidArgument,
    RateLimited,
    ModDisabled,
    Internal,
}

pub type BrokerResult<T> = Result<T, ErrorCode>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Capability {
    LayoutTabs,
    SettingsLocal,
    LayoutEvents,
    LayoutRows,
}

/// Host-only session identity. Not derived from a guest-supplied mod ID.
/// Deliberately does not implement Debug/Serialize or provide raw bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SessionKey([u8; 16]);

/// Trusted synthetic window identity. Never appears in the guest protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct WindowKey(u64);

/// Guest-visible random handle, scoped to one authenticated session.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Handle([u8; 16]);

impl Handle {
    pub fn wire(self) -> String {
        let mut out = String::with_capacity(32);
        for byte in self.0 {
            use std::fmt::Write;
            write!(&mut out, "{byte:02x}").expect("writing to String");
        }
        out
    }

    fn parse(text: &str) -> BrokerResult<Self> {
        if text.len() != 32
            || !text
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(ErrorCode::InvalidHandle);
        }
        let mut bytes = [0; 16];
        let (pairs, _) = text.as_bytes().as_chunks::<2>();
        for (byte, pair) in bytes.iter_mut().zip(pairs) {
            let hex = |b: u8| {
                if b.is_ascii_digit() {
                    b - b'0'
                } else {
                    b - b'a' + 10
                }
            };
            *byte = hex(pair[0]) * 16 + hex(pair[1]);
        }
        Ok(Self(bytes))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutSnapshot {
    pub revision: u64,
    pub tab_height_px: u16,
    pub tab_gap_px: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutEvent {
    pub snapshot: LayoutSnapshot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Layout(LayoutSnapshot),
    Rows(RowSnapshot),
    Setting(SettingValue),
    Accepted,
}

/// Host-supplied monotonic clock; no wall-clock or guest timestamps are accepted.
/// Preserve the fractional refill remainder; saturate credit at the configured burst.
#[derive(Clone, Copy)]
struct Budget {
    credits: u64,
    last_ms: u64,
}

impl Budget {
    fn new(capacity: u64, now: u64) -> Self {
        Self {
            credits: capacity,
            last_ms: now,
        }
    }

    fn charge(&mut self, now: u64, capacity: u64, refill_ms: u64) -> BrokerResult<()> {
        let elapsed = now.checked_sub(self.last_ms).ok_or(ErrorCode::Internal)?;
        let refill = elapsed / refill_ms;
        if refill != 0 {
            self.credits = self.credits.saturating_add(refill).min(capacity);
            self.last_ms = now - elapsed % refill_ms;
        }
        if self.credits == 0 {
            return Err(ErrorCode::RateLimited);
        }
        self.credits -= 1;
        Ok(())
    }
}

struct Window {
    revision: u64,
    owner: Option<SessionKey>,
    layout: Layout,
    row_model: Option<RowModel>,
    row_plan: Option<RowPlan>,
    native_generation: u64,
    native_capture: Option<NativeRowModel>,
}
impl Window {
    fn snapshot(&self) -> LayoutSnapshot {
        LayoutSnapshot {
            revision: self.revision,
            tab_height_px: self.layout.tab_height_px,
            tab_gap_px: self.layout.tab_gap_px,
        }
    }
}

struct Session {
    mod_id: String,
    window: WindowKey,
    handle: Handle,
    grants: BTreeSet<Capability>,
    last_request: u64,
    budget: Budget,
    settings: MockHost,
    subscribed: bool,
    // Coalesced: at most one event per session, never a growing queue.
    event: Option<LayoutEvent>,
    row_hook: hook_events::RowHookSubscription,
    row_policy: Option<RowPolicy>,
}

/// Trusted host API; only accepts already validated offline SDK packages.
/// This policy model never activates a real mod or authenticates an IPC connection.
pub struct Broker {
    windows: BTreeMap<WindowKey, Window>,
    sessions: BTreeMap<SessionKey, Session>,
    next_window: u64,
    global_budget: Budget,
    last_time: u64,
}

impl Broker {
    pub fn new(now_ms: u64) -> Self {
        Self {
            windows: BTreeMap::new(),
            sessions: BTreeMap::new(),
            next_window: 0,
            global_budget: Budget::new(GLOBAL_BURST, now_ms),
            last_time: now_ms,
        }
    }

    fn clock(&mut self, now: u64) -> BrokerResult<()> {
        if now < self.last_time {
            return Err(ErrorCode::Internal);
        }
        self.last_time = now;
        Ok(())
    }

    /// Registers synthetic public windows only. Private windows have no guest handles.
    pub fn add_window(&mut self, private: bool) -> BrokerResult<WindowKey> {
        if private {
            return Err(ErrorCode::PermissionDenied);
        }
        if self.windows.len() >= MAX_WINDOWS {
            return Err(ErrorCode::RateLimited);
        }
        self.next_window = self.next_window.checked_add(1).ok_or(ErrorCode::Internal)?;
        let key = WindowKey(self.next_window);
        self.windows.insert(
            key,
            Window {
                revision: 1,
                owner: None,
                layout: STOCK_LAYOUT,
                row_model: None,
                row_plan: None,
                native_generation: 0,
                native_capture: None,
            },
        );
        Ok(key)
    }

    /// Trusted consent input, never parsed from a guest frame. An empty grant
    /// is legal and grants nothing. Extra grants are rejected.
    pub fn open_session(
        &mut self,
        package: ValidatedMod,
        window: WindowKey,
        grants: &[Capability],
        now_ms: u64,
    ) -> BrokerResult<(SessionKey, Handle)> {
        self.clock(now_ms)?;
        // Only tab layout packages may open a guest session. Host-only
        // policies cannot acquire one, even with an empty grant set.
        if !package.has_tab_layout() {
            return Err(ErrorCode::PermissionDenied);
        }
        if !self.windows.contains_key(&window) {
            return Err(ErrorCode::InvalidHandle);
        }
        if self.sessions.len() >= MAX_SESSIONS {
            return Err(ErrorCode::RateLimited);
        }
        if self
            .sessions
            .values()
            .any(|s| s.mod_id == package.id() && s.window == window)
        {
            return Err(ErrorCode::Conflict);
        }
        if grants.len() > 4 {
            return Err(ErrorCode::InvalidArgument);
        }
        let grant_set: BTreeSet<_> = grants.iter().copied().collect();
        if grant_set.len() != grants.len()
            || (grant_set.contains(&Capability::SettingsLocal) && !package.has_settings())
            || (grant_set.contains(&Capability::LayoutEvents)
                && !grant_set.contains(&Capability::LayoutTabs))
            || (grant_set.contains(&Capability::LayoutRows)
                && (!package.has_rows() || !grant_set.contains(&Capability::LayoutTabs)))
        {
            return Err(ErrorCode::PermissionDenied);
        }
        // LayoutEvents is explicitly an experimental companion to LayoutTabs.
        let random = SystemRandom::new();
        let mut session_bytes = [0; 16];
        let mut handle_bytes = [0; 16];
        random
            .fill(&mut session_bytes)
            .map_err(|_| ErrorCode::Internal)?;
        random
            .fill(&mut handle_bytes)
            .map_err(|_| ErrorCode::Internal)?;
        let key = SessionKey(session_bytes);
        let handle = Handle(handle_bytes);
        if self.sessions.contains_key(&key) || self.sessions.values().any(|s| s.handle == handle) {
            return Err(ErrorCode::Internal);
        }
        let mod_id = package.id().to_owned();
        let row_policy = package.row_policy().cloned();
        let mut settings = MockHost::default();
        settings.enable(package).map_err(|_| ErrorCode::Internal)?;
        self.sessions.insert(
            key,
            Session {
                mod_id,
                window,
                handle,
                grants: grant_set,
                last_request: 0,
                budget: Budget::new(SESSION_BURST, now_ms),
                settings,
                subscribed: false,
                event: None,
                row_hook: hook_events::RowHookSubscription::default(),
                row_policy,
            },
        );
        Ok((key, handle))
    }

    pub fn snapshot(&self, window: WindowKey) -> BrokerResult<LayoutSnapshot> {
        self.windows
            .get(&window)
            .map(Window::snapshot)
            .ok_or(ErrorCode::InvalidHandle)
    }

    /// Trusted host refresh only. Every new generation invalidates the prior
    /// positional handles, even if the dimensions and metadata are identical.
    /// Invalid/absent models clear any row claim and refuse further row access.
    pub fn replace_row_model(
        &mut self,
        window: WindowKey,
        model: Option<RowModel>,
    ) -> BrokerResult<()> {
        let invalid = model.as_ref().is_some_and(|m| !m.valid());
        let w = self
            .windows
            .get_mut(&window)
            .ok_or(ErrorCode::InvalidHandle)?;
        w.revision = w.revision.checked_add(1).ok_or(ErrorCode::Internal)?;
        if w.row_plan.take().is_some() {
            w.owner = None;
            w.layout = STOCK_LAYOUT;
        }
        w.row_model = if invalid { None } else { model };
        // A synthetic refresh cannot retain authority for old native views.
        w.native_capture = None;
        let snapshot = w.snapshot();
        self.publish(window, snapshot);
        self.publish_row_hooks(window);
        if invalid {
            Err(ErrorCode::InvalidArgument)
        } else {
            Ok(())
        }
    }

    /// Host-only synthetic geometry; not an authorization to mutate native UI.
    pub fn row_plan(&self, window: WindowKey) -> BrokerResult<Option<&RowPlan>> {
        self.windows
            .get(&window)
            .map(|w| w.row_plan.as_ref())
            .ok_or(ErrorCode::InvalidHandle)
    }

    fn publish(&mut self, window: WindowKey, snapshot: LayoutSnapshot) {
        for session in self.sessions.values_mut() {
            if session.window == window
                && session.subscribed
                && session.grants.contains(&Capability::LayoutEvents)
            {
                session.event = Some(LayoutEvent { snapshot });
            }
        }
    }

    /// Trusted host drains the latest event for a specific active peer.
    /// There is no guest poll endpoint.
    pub fn take_event(&mut self, key: SessionKey) -> BrokerResult<Option<LayoutEvent>> {
        let session = self.sessions.get_mut(&key).ok_or(ErrorCode::ModDisabled)?;
        if !session.grants.contains(&Capability::LayoutEvents) || !session.subscribed {
            return Err(ErrorCode::PermissionDenied);
        }
        Ok(session.event.take())
    }

    /// Revoke the session and all grants, settings, handles and events atomically.
    /// If it owned the exclusive slot, restore synthetic stock layout.
    pub fn revoke(&mut self, key: SessionKey) -> BrokerResult<()> {
        let session = self.sessions.get(&key).ok_or(ErrorCode::ModDisabled)?;
        let window = self
            .windows
            .get_mut(&session.window)
            .ok_or(ErrorCode::Internal)?;
        let changed = if window.owner == Some(key) {
            let revision = window.revision.checked_add(1).ok_or(ErrorCode::Internal)?;
            window.owner = None;
            window.layout = STOCK_LAYOUT;
            window.row_plan = None;
            window.revision = revision;
            Some(window.snapshot())
        } else {
            None
        };
        let window_key = session.window;
        self.sessions.remove(&key);
        if let Some(snapshot) = changed {
            self.publish(window_key, snapshot);
        }
        Ok(())
    }

    /// Trusted window close invalidates every scoped session. No guest can call it.
    pub fn close_window(&mut self, key: WindowKey) -> BrokerResult<()> {
        if self.windows.remove(&key).is_none() {
            return Err(ErrorCode::InvalidHandle);
        }
        self.sessions.retain(|_, session| session.window != key);
        Ok(())
    }

    /// The caller supplies a transport-bound session key, never one selected
    /// by the JSON frame. This is a synthetic interface, not transport authentication.
    pub fn dispatch(&mut self, key: SessionKey, frame: &[u8], now_ms: u64) -> BrokerResult<Reply> {
        self.clock(now_ms)?;
        // Unknown peers and malformed frames also consume global budget.
        self.global_budget
            .charge(now_ms, GLOBAL_BURST, GLOBAL_REFILL_MS)?;
        let session = self.sessions.get_mut(&key).ok_or(ErrorCode::ModDisabled)?;
        session.budget.charge(now_ms, SESSION_BURST, REFILL_MS)?;
        let message = protocol::parse_frame(frame)?;
        if message.request_id <= session.last_request {
            return Err(ErrorCode::StaleState);
        }
        // Consume valid envelope IDs even for denied actions; never retry a mutation.
        session.last_request = message.request_id;
        use protocol::Action;
        match message.action {
            Action::ReadLayout { handle } => {
                require(session, Capability::LayoutTabs)?;
                check_handle(session, &handle)?;
                Ok(Reply::Layout(
                    self.windows
                        .get(&session.window)
                        .ok_or(ErrorCode::InvalidHandle)?
                        .snapshot(),
                ))
            }
            Action::ClaimLayout {
                handle,
                revision,
                tab_height_px,
                tab_gap_px,
            } => {
                require(session, Capability::LayoutTabs)?;
                check_handle(session, &handle)?;
                if session.row_policy.is_some() {
                    return Err(ErrorCode::PermissionDenied);
                }
                if !(28..=48).contains(&tab_height_px) || tab_gap_px > 8 {
                    return Err(ErrorCode::InvalidArgument);
                }
                let w = self
                    .windows
                    .get_mut(&session.window)
                    .ok_or(ErrorCode::InvalidHandle)?;
                if w.revision != revision {
                    return Err(ErrorCode::StaleState);
                }
                if w.owner.is_some() && w.owner != Some(key) {
                    return Err(ErrorCode::Conflict);
                }
                let layout = Layout {
                    tab_height_px,
                    tab_gap_px,
                };
                let changed = w.owner != Some(key) || w.layout != layout || w.row_plan.is_some();
                if changed {
                    w.revision = w.revision.checked_add(1).ok_or(ErrorCode::Internal)?;
                    w.owner = Some(key);
                    w.layout = layout;
                    w.row_plan = None;
                }
                let snapshot = w.snapshot();
                let window = session.window;
                if changed {
                    self.publish(window, snapshot);
                }
                Ok(Reply::Layout(snapshot))
            }
            Action::ReadRows { handle } => {
                require(session, Capability::LayoutRows)?;
                check_handle(session, &handle)?;
                let w = self
                    .windows
                    .get(&session.window)
                    .ok_or(ErrorCode::InvalidHandle)?;
                let model = w.row_model.clone().ok_or(ErrorCode::UnsupportedBuild)?;
                Ok(Reply::Rows(RowSnapshot {
                    revision: w.revision,
                    model,
                }))
            }
            Action::ClaimRows {
                handle,
                revision,
                rows,
            } => {
                require(session, Capability::LayoutRows)?;
                check_handle(session, &handle)?;
                if session.row_policy.is_some() {
                    return Err(ErrorCode::PermissionDenied);
                }
                let window = session.window;
                let w = self
                    .windows
                    .get_mut(&window)
                    .ok_or(ErrorCode::InvalidHandle)?;
                let changed = w.claim_rows(key, revision, rows)?;
                let snapshot = w.snapshot();
                if changed {
                    self.publish(window, snapshot);
                }
                Ok(Reply::Layout(snapshot))
            }
            Action::ReleaseRows { handle, revision } => {
                require(session, Capability::LayoutRows)?;
                check_handle(session, &handle)?;
                if session.row_policy.is_some() {
                    return Err(ErrorCode::PermissionDenied);
                }
                let window = session.window;
                let w = self
                    .windows
                    .get_mut(&window)
                    .ok_or(ErrorCode::InvalidHandle)?;
                let changed = w.release_rows(key, revision)?;
                let snapshot = w.snapshot();
                if changed {
                    self.publish(window, snapshot);
                }
                Ok(Reply::Layout(snapshot))
            }

            Action::ReadSetting { key } => {
                require(session, Capability::SettingsLocal)?;
                session
                    .settings
                    .setting(&session.mod_id, &key)
                    .map(Reply::Setting)
                    .map_err(|_| ErrorCode::InvalidArgument)
            }
            Action::WriteSetting { key, value } => {
                require(session, Capability::SettingsLocal)?;
                session
                    .settings
                    .set_setting(&session.mod_id, &key, value)
                    .map_err(|_| ErrorCode::InvalidArgument)?;
                Ok(Reply::Accepted)
            }
            Action::SubscribeHook { handle, hook } => {
                hook_events::set_hook_subscription(session, &handle, hook, true)?;
                Ok(Reply::Accepted)
            }
            Action::UnsubscribeHook { handle, hook } => {
                hook_events::set_hook_subscription(session, &handle, hook, false)?;
                Ok(Reply::Accepted)
            }
            Action::SubscribeLayout { handle } => {
                require(session, Capability::LayoutEvents)?;
                check_handle(session, &handle)?;
                session.subscribed = true;
                session.event = None;
                Ok(Reply::Accepted)
            }
            Action::UnsubscribeLayout { handle } => {
                require(session, Capability::LayoutEvents)?;
                check_handle(session, &handle)?;
                session.subscribed = false;
                session.event = None;
                Ok(Reply::Accepted)
            }
        }
    }
}

fn require(session: &Session, grant: Capability) -> BrokerResult<()> {
    if session.grants.contains(&grant) {
        Ok(())
    } else {
        Err(ErrorCode::PermissionDenied)
    }
}

fn check_handle(session: &Session, wire: &str) -> BrokerResult<()> {
    if Handle::parse(wire)? == session.handle {
        Ok(())
    } else {
        Err(ErrorCode::InvalidHandle)
    }
}
