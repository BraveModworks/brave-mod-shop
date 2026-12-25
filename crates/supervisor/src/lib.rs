//! Development-only trust and lifecycle components.
//! The Windows controllers support stock and opt-in isolated qualification;
//! production activation and daily-profile support remain disabled.
#[cfg(all(windows, feature = "isolated-tab-preview"))]
mod activation_pipe;
mod bridge_protocol;
mod coordinator;
mod host_state;
mod lifecycle;
#[cfg(all(windows, feature = "isolated-tab-preview"))]
mod mapped_image;
#[cfg(windows)]
mod native_peer_smoke;
mod registry;
#[cfg(windows)]
mod regular_stock;
#[cfg(any(all(windows, feature = "isolated-tab-preview"), test))]
mod runtime_tab_adapter;
#[cfg(any(all(windows, feature = "isolated-tab-preview"), test))]
mod runtime_tab_channel;
mod tab_group_bridge;
mod tab_package_offer;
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
pub use regular_stock::RegularStockSession;
#[cfg(all(windows, feature = "regular-profile-preview"))]
pub use runtime_tab_adapter::run_regular_runtime_tab_adapter;
#[cfg(all(windows, feature = "isolated-tab-preview"))]
pub use runtime_tab_adapter::{run_runtime_tab_adapter, RuntimeTabAction};
#[cfg(all(windows, feature = "regular-profile-preview"))]
/// Mods stay on until they are turned off, Brave closes or the manager exits.
/// This only keeps a session within what a signed registry can grant.
pub const REGULAR_PROFILE_LIMIT: std::time::Duration =
    std::time::Duration::from_secs(30 * 24 * 60 * 60);
#[cfg(all(windows, feature = "regular-profile-preview"))]
const _: () = assert!(REGULAR_PROFILE_LIMIT.as_secs() < registry::MAX_LIFETIME);
#[cfg(windows)]
pub use stock_identity::StockImages;
#[cfg(all(windows, feature = "regular-profile-preview"))]
pub use stock_process::RegularBuildDigests;
#[cfg(windows)]
pub use stock_process::{CheckedStockSession, StockExitOutcome, StockRunMode, StockSession};
#[cfg(all(windows, feature = "isolated-tab-preview"))]
pub use stock_process::{InteractivePreviewControl, InteractivePreviewState, RuntimeTabPreview};
pub use tab_group_bridge::{TabGroupBridge, TabGroupBridgeError};
pub use tab_package_offer::{TabPackageOffer, MAX_TAB_PACKAGE_BYTES};
