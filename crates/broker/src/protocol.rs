use super::{BrokerResult, ErrorCode, MAX_FRAME_BYTES};
use bms_sdk::{hooks::BrowserHook, SettingValue};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Frame {
    pub version: u32,
    pub request_id: u64,
    pub action: Action,
}

#[derive(Deserialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Action {
    ReadLayout {
        handle: String,
    },
    ClaimLayout {
        handle: String,
        revision: u64,
        tab_height_px: u16,
        tab_gap_px: u16,
    },
    ReadRows {
        handle: String,
    },
    ClaimRows {
        handle: String,
        revision: u64,
        rows: Vec<u8>,
    },
    ReleaseRows {
        handle: String,
        revision: u64,
    },
    ReadSetting {
        key: String,
    },
    WriteSetting {
        key: String,
        value: SettingValue,
    },
    SubscribeHook {
        handle: String,
        hook: BrowserHook,
    },
    UnsubscribeHook {
        handle: String,
        hook: BrowserHook,
    },
    SubscribeLayout {
        handle: String,
    },
    UnsubscribeLayout {
        handle: String,
    },
}

pub(super) fn parse_frame(bytes: &[u8]) -> BrokerResult<Frame> {
    if bytes.is_empty() || bytes.len() > MAX_FRAME_BYTES {
        return Err(ErrorCode::InvalidArgument);
    }
    let frame: Frame = serde_json::from_slice(bytes).map_err(|_| ErrorCode::InvalidArgument)?;
    if frame.version != 1 || frame.request_id == 0 {
        return Err(ErrorCode::InvalidArgument);
    }
    Ok(frame)
}
