//! Bounded data-only worker prototype. No general-purpose language, loops, imports,
//! process execution, filesystem, socket, clock, or browser APIs.
use super::{Broker, ErrorCode, Reply, SessionKey, MAX_FRAME_BYTES};
use serde::Deserialize;

pub const MAX_WORKER_BYTES: usize = 16 * 1024;
pub const MAX_WORKER_STEPS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerError {
    InvalidProgram,
    Denied { step: usize, code: ErrorCode },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Program {
    schema_version: u32,
    // Each frame is a JSON string. This preserves raw duplicate fields for the
    // authoritative broker parser instead of normalizing them through Value.
    frames: Vec<String>,
}

/// Interpret a finite list of request frames synchronously in the synthetic host.
/// The entire program is bounded before the first dispatch. No arbitrary code
/// is loaded. On denial, earlier successful operations remain applied; revoke
/// the session to restore stock if the surrounding host treats denial as a fault.
/// This is NOT operating-system isolation or a WASM runtime.
pub fn run_declarative_worker(
    broker: &mut Broker,
    session: SessionKey,
    bytes: &[u8],
    now_ms: u64,
) -> Result<Vec<Reply>, WorkerError> {
    if bytes.is_empty() || bytes.len() > MAX_WORKER_BYTES {
        return Err(WorkerError::InvalidProgram);
    }
    let program: Program =
        serde_json::from_slice(bytes).map_err(|_| WorkerError::InvalidProgram)?;
    if program.schema_version != 1
        || program.frames.is_empty()
        || program.frames.len() > MAX_WORKER_STEPS
        || program
            .frames
            .iter()
            .any(|f| f.is_empty() || f.len() > MAX_FRAME_BYTES)
    {
        return Err(WorkerError::InvalidProgram);
    }
    let mut replies = Vec::with_capacity(program.frames.len());
    for (index, frame) in program.frames.iter().enumerate() {
        replies.push(
            broker
                .dispatch(session, frame.as_bytes(), now_ms)
                .map_err(|code| WorkerError::Denied {
                    step: index + 1,
                    code,
                })?,
        );
    }
    Ok(replies)
}
