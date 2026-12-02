//! Broker-owned subscriptions to semantic native hooks. No guest polling,
//! native pointers, callbacks or executable code cross this boundary.
use super::{
    check_handle, require, Broker, BrokerResult, Capability, ErrorCode, Session, SessionKey,
    WindowKey,
};
use bms_sdk::hooks::{BrowserHook, BrowserHookEvent};

#[derive(Default)]
pub(super) struct RowHookSubscription {
    active: bool,
    pending: bool,
}

pub(super) fn set_hook_subscription(
    session: &mut Session,
    handle: &str,
    hook: BrowserHook,
    enabled: bool,
) -> BrokerResult<()> {
    match hook {
        BrowserHook::TabStripRows => {
            require(session, Capability::LayoutRows)?;
            check_handle(session, handle)?;
            let subscription = &mut session.row_hook;
            if subscription.active != enabled {
                subscription.active = enabled;
                // Deliver the initial observation only on a new subscription.
                subscription.pending = enabled;
            }
            Ok(())
        }
    }
}

impl Broker {
    /// Called by the trusted model-publication path, never by a guest frame.
    /// At most one pending notification exists for each scoped subscription.
    pub(super) fn publish_row_hooks(&mut self, window: WindowKey) {
        for session in self.sessions.values_mut() {
            if session.window == window
                && session.row_hook.active
                && session.grants.contains(&Capability::LayoutRows)
            {
                session.row_hook.pending = true;
            }
        }
    }

    /// Trusted host drains a coalesced notification for the authenticated
    /// session. The snapshot is read at delivery, not at queue time, so a
    /// newer revision or stock transition cannot leave a queued stale model.
    /// The host must not deliver it after session/target revocation.
    pub fn take_hook_event(
        &mut self,
        key: SessionKey,
        hook: BrowserHook,
    ) -> BrokerResult<Option<BrowserHookEvent>> {
        let session = self.sessions.get_mut(&key).ok_or(ErrorCode::ModDisabled)?;
        match hook {
            BrowserHook::TabStripRows => {
                require(session, Capability::LayoutRows)?;
                if !session.row_hook.active {
                    return Err(ErrorCode::PermissionDenied);
                }
                if !session.row_hook.pending {
                    return Ok(None);
                }
                let window = self
                    .windows
                    .get(&session.window)
                    .ok_or(ErrorCode::InvalidHandle)?;
                let event = BrowserHookEvent::TabStripRows {
                    revision: window.revision,
                    model: window.row_model.clone(),
                };
                if !event.valid() {
                    return Err(ErrorCode::Internal);
                }
                session.row_hook.pending = false;
                Ok(Some(event))
            }
        }
    }
}
