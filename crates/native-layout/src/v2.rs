//! Expanded v2 row-policy layout ABI supporting up to `CAPACITY_V2` (512)
//! visible items and compressed overlap placement on crowded rows.
use crate::{row_policy::PolicyMember, Rect};
use bms_sdk::{
    hooks::BrowserHookEvent,
    row_layout::{plan_rows_compressed, RowIntent, RowItem},
    rows::{RowMember, RowModel, MAX_ROW_ITEMS},
    ValidatedMod,
};

pub const CAPACITY_V2: usize = MAX_ROW_ITEMS;
pub const ABI_VERSION_V2: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PolicyObservationV2 {
    pub version: u32,
    pub count: u32,
    pub width: u16,
    pub height: u16,
    pub gap: u8,
    pub row_gap: u8,
    pub reserved: u16,
    pub items: [PolicyMember; CAPACITY_V2],
}

impl Default for PolicyObservationV2 {
    fn default() -> Self {
        Self {
            version: ABI_VERSION_V2,
            count: 0,
            width: 0,
            height: 0,
            gap: 0,
            row_gap: 0,
            reserved: 0,
            items: [PolicyMember::default(); CAPACITY_V2],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResponseV2 {
    /// 0 means refused; 1 means a complete plan.
    pub accepted: u32,
    pub count: u32,
    pub height: u16,
    pub primary_right: u16,
    pub reserved: u32,
    /// Indexed in the same order as the input, not sorted by row.
    pub rects: [Rect; CAPACITY_V2],
}

impl Default for ResponseV2 {
    fn default() -> Self {
        Self {
            accepted: 0,
            count: 0,
            height: 0,
            primary_right: 0,
            reserved: 0,
            rects: [Rect::default(); CAPACITY_V2],
        }
    }
}

const _: () = {
    assert!(CAPACITY_V2 == 512);
    assert!(std::mem::size_of::<PolicyObservationV2>() == 16 + CAPACITY_V2 * 8);
    assert!(std::mem::size_of::<ResponseV2>() == 16 + CAPACITY_V2 * 8);
};

impl PolicyObservationV2 {
    fn model(&self) -> Option<RowModel> {
        let count = self.count as usize;
        if self.version != ABI_VERSION_V2
            || !(1..=CAPACITY_V2).contains(&count)
            || self.reserved != 0
            || self.items[count..]
                .iter()
                .any(|item| *item != PolicyMember::default())
            || self.items[..count].iter().any(|item| item.reserved != 0)
        {
            return None;
        }
        let model = RowModel {
            width_px: self.width,
            height_px: self.height,
            gap_px: self.gap,
            row_gap_px: self.row_gap,
            items: self.items[..count]
                .iter()
                .map(|item| RowMember(item.preferred, item.minimum, item.flags, item.group))
                .collect(),
        };
        model.valid().then_some(model)
    }
}

/// Pure evaluation for the trusted v2 caller. Supports up to 512 visible items
/// and compressed overlap placement on crowded rows. A refused observation
/// returns a zeroed response.
pub fn plan_policy_rows_v2(
    package: &ValidatedMod,
    observation: &PolicyObservationV2,
) -> ResponseV2 {
    let Some(policy) = package.row_policy() else {
        return ResponseV2::default();
    };
    let Some(model) = observation.model() else {
        return ResponseV2::default();
    };
    let event = BrowserHookEvent::TabStripRows {
        revision: 1,
        model: Some(model.clone()),
    };
    let Ok(Some(intent)) = policy.evaluate_compressed(&event) else {
        return ResponseV2::default();
    };
    let Some(rows) = model.assignment_rows(&intent.rows) else {
        return ResponseV2::default();
    };
    let row_intent = RowIntent {
        width_px: observation.width,
        height_px: observation.height,
        gap_px: observation.gap,
        row_gap_px: observation.row_gap,
        row_count: rows,
        items: model
            .items
            .iter()
            .zip(&intent.rows)
            .enumerate()
            .map(|(i, (member, &row))| RowItem {
                id: i as u32 + 1,
                row,
                preferred_width_px: member.0,
                min_width_px: member.1,
            })
            .collect(),
    };
    let Ok(plan) = plan_rows_compressed(&row_intent) else {
        return ResponseV2::default();
    };
    let mut out = ResponseV2 {
        accepted: 1,
        count: observation.count,
        height: plan.height_px,
        ..ResponseV2::default()
    };
    let mut primary_right = 0u16;
    for p in plan.placements {
        let index = (p.id - 1) as usize;
        out.rects[index] = Rect {
            x: p.x,
            y: p.y,
            width: p.width,
            height: p.height,
        };
        if p.row == 0 {
            primary_right = primary_right.max(p.x.saturating_add(p.width));
        }
    }
    out.primary_right = primary_right;
    out
}
