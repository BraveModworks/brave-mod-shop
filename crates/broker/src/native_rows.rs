//! Trusted host-only native row projection. No OS calls or browser activation.
//! The adapter must assign fresh lifetime tokens on the owning UI thread.
//! Only RowModel metadata crosses the guest channel; tokens never do.
use super::{Broker, BrokerResult, ErrorCode, WindowKey};
use bms_sdk::{
    row_layout::Placement,
    rows::{RowModel, MAX_ROW_GROUPS},
};
use std::collections::BTreeSet;

/// A fresh observation of visible native items, in actual strip order.
/// Keys are host-issued lifetime tokens, not addresses, tab IDs or group IDs.
/// They must not be reused for a different native view in the same window.
#[derive(Clone, PartialEq, Eq)]
pub struct NativeRowModel {
    pub window: WindowKey,
    pub model: RowModel,
    pub item_keys: Vec<u64>,
}
impl NativeRowModel {
    fn valid(&self) -> bool {
        if !self.model.valid() || self.item_keys.len() != self.model.items.len() {
            return false;
        }
        let unique: BTreeSet<_> = self.item_keys.iter().copied().collect();
        if unique.contains(&0) || unique.len() != self.item_keys.len() {
            return false;
        }
        // An actual visible native group has a leading header followed by
        // its contiguous visible members; collapsed groups are header-only.
        let mut seen = [false; MAX_ROW_GROUPS + 1];
        let mut group = 0;
        for item in &self.model.items {
            if item.3 != group {
                group = item.3;
                if group != 0 {
                    if seen[usize::from(group)] || !item.group_header() {
                        return false;
                    }
                    seen[usize::from(group)] = true;
                }
            } else if item.group_header() {
                return false;
            }
        }
        true
    }
}

/// One complete broker-approved layout for the just-observed generation.
/// This is not a durable capability or native pointer. A caller must use it
/// synchronously on the owning UI thread after rechecking view lifetimes.
/// On any error, restore stock bounds; never reuse a cached plan.
pub struct NativeRowPlan {
    pub window: WindowKey,
    pub generation: u64,
    pub revision: u64,
    pub height_px: u16,
    /// In original observation order. Never returned to a guest.
    pub placements: Vec<(u64, Placement)>,
}

impl Broker {
    /// Trusted host publishes a changed native generation (or None when the
    /// native model is absent, unsupported, or mid-transition). If a window
    /// is no longer eligible for public access, close_window must revoke all
    /// its grants rather than merely remove the row model.
    /// Generation is window-local, monotonically increasing, never guest data.
    /// An invalid fresh capture invalidates old assignments, not just the new
    /// request. An old/duplicate capture cannot replace the current model.
    pub fn publish_native_rows(
        &mut self,
        window: WindowKey,
        generation: u64,
        capture: Option<NativeRowModel>,
    ) -> BrokerResult<()> {
        let w = self.windows.get(&window).ok_or(ErrorCode::InvalidHandle)?;
        if generation == 0 || generation <= w.native_generation {
            return Err(ErrorCode::StaleState);
        }
        let invalid = capture
            .as_ref()
            .is_some_and(|model| model.window != window || !model.valid());
        let capture = if invalid { None } else { capture };
        self.replace_row_model(window, capture.as_ref().map(|m| m.model.clone()))?;
        let w = self.windows.get_mut(&window).ok_or(ErrorCode::Internal)?;
        w.native_generation = generation;
        w.native_capture = capture;
        if invalid {
            Err(ErrorCode::InvalidArgument)
        } else {
            Ok(())
        }
    }

    /// Resolve the current authorized plan only if the trusted UI observation
    /// matches the generation, exact model, ordered lifetime tokens and
    /// broker revision. No native object is read or mutated by this method.
    /// Missing claim returns None; all mismatches require stock fallback.
    pub fn resolve_native_rows(
        &self,
        window: WindowKey,
        generation: u64,
        revision: u64,
        observed: &NativeRowModel,
    ) -> BrokerResult<Option<NativeRowPlan>> {
        let w = self.windows.get(&window).ok_or(ErrorCode::InvalidHandle)?;
        if generation != w.native_generation || revision != w.revision {
            return Err(ErrorCode::StaleState);
        }
        if w.native_capture.as_ref() != Some(observed) {
            return Err(ErrorCode::StaleState);
        }
        let Some(plan) = &w.row_plan else {
            return Ok(None);
        };
        let Some(owner) = w.owner else {
            return Err(ErrorCode::Internal);
        };
        if !self.sessions.get(&owner).is_some_and(|session| {
            session.window == window && session.grants.contains(&super::Capability::LayoutRows)
        }) {
            return Err(ErrorCode::Internal);
        }
        if w.row_model.as_ref() != Some(&observed.model)
            || plan.placements.len() != observed.item_keys.len()
        {
            return Err(ErrorCode::Internal);
        }
        let mut by_position = vec![None; observed.item_keys.len()];
        for &placement in &plan.placements {
            let index = placement.id.checked_sub(1).ok_or(ErrorCode::Internal)? as usize;
            if index >= observed.item_keys.len() || by_position[index].replace(placement).is_some()
            {
                return Err(ErrorCode::Internal);
            }
        }
        let mut placements = Vec::with_capacity(observed.item_keys.len());
        for (index, &key) in observed.item_keys.iter().enumerate() {
            placements.push((key, by_position[index].ok_or(ErrorCode::Internal)?));
        }
        Ok(Some(NativeRowPlan {
            window,
            generation,
            revision,
            height_px: plan.height_px,
            placements,
        }))
    }
}
