//! Evaluate an independently packaged, declarative row policy on trusted
//! native captures. No mod code runs in the browser or broker.
use super::{require, Broker, BrokerResult, Capability, ErrorCode, SessionKey, WindowKey};
use bms_sdk::hooks::BrowserHookEvent;

impl Broker {
    pub(super) fn declared_row_window(&self, key: SessionKey) -> BrokerResult<WindowKey> {
        let session = self.sessions.get(&key).ok_or(ErrorCode::ModDisabled)?;
        require(session, Capability::LayoutRows)?;
        if session.row_policy.is_none() {
            return Err(ErrorCode::InvalidArgument);
        }
        let window = self
            .windows
            .get(&session.window)
            .ok_or(ErrorCode::InvalidHandle)?;
        window.check_row_owner(key)?;
        Ok(session.window)
    }

    /// Only the trusted native reconciliation path calls this method, after
    /// verifying the current observation or restoring stock on a fresh model.
    pub(super) fn apply_declared_row_policy(&mut self, key: SessionKey) -> BrokerResult<bool> {
        let window_key = self.declared_row_window(key)?;
        let session = self.sessions.get(&key).ok_or(ErrorCode::ModDisabled)?;
        let window = self
            .windows
            .get_mut(&window_key)
            .ok_or(ErrorCode::InvalidHandle)?;
        let capture = window
            .native_capture
            .as_ref()
            .ok_or(ErrorCode::UnsupportedBuild)?;
        let event = BrowserHookEvent::TabStripRows {
            revision: window.revision,
            model: Some(capture.model.clone()),
        };
        let policy = session
            .row_policy
            .as_ref()
            .ok_or(ErrorCode::InvalidArgument)?;
        let intent = policy
            .evaluate(&event)
            .map_err(|_| ErrorCode::InvalidArgument)?;
        let changed = match intent {
            Some(intent) => window.claim_rows(key, intent.revision, intent.rows)?,
            None if window.owner == Some(key) => window.release_rows(key, window.revision)?,
            None => false,
        };
        if changed {
            let snapshot = window.snapshot();
            self.publish(window_key, snapshot);
        }
        Ok(changed)
    }
}
