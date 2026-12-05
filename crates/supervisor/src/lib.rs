//! Development-only trust and lifecycle components.
//! The Windows stock controller can launch a disposable unmodified browser;
//! native activation and daily-profile support remain disabled.
mod bridge_protocol;
mod coordinator;
mod host_state;
mod lifecycle;
#[cfg(windows)]
mod native_peer_smoke;
mod registry;
mod tab_group_bridge;
pub use bms_sdk::row_layout;
#[cfg(windows)]
mod stock_identity;
#[cfg(windows)]
mod stock_process;

pub use bridge_protocol::{
    generate_material, BridgeEndpoint, BridgeMessage, Control, ProtocolError, Role, FRAME_LEN,
};
pub use coordinator::{Coordinator, CoordinatorError};
pub use host_state::{HostStore, StateError};
pub use lifecycle::{Fallback, LaunchMode, Phase, PreviewInput, Supervisor, TransitionError};
#[cfg(windows)]
pub use native_peer_smoke::verify_native_peer_fixture;
pub use registry::{AdapterArtifact, Checkpoint, RegistryError, VerifiedRegistry, SIGNING_DOMAIN};
#[cfg(windows)]
pub use stock_identity::StockImages;
#[cfg(windows)]
pub use stock_process::{CheckedStockSession, StockExitOutcome, StockRunMode, StockSession};
pub use tab_group_bridge::{TabGroupBridge, TabGroupBridgeError};
