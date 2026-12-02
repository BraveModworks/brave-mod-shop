//! A bounded, value-only bridge from a native layout observation to the
//! SDK's author-defined row policy. No browser pointers or user content.
use crate::{plan_visible, Member, Request, Response, CAPACITY};
use bms_sdk::{
    hooks::BrowserHookEvent,
    rows::{RowMember, RowModel},
    ValidatedMod,
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolicyMember {
    pub preferred: u16,
    pub minimum: u16,
    pub flags: u8,
    pub group: u8,
    pub reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PolicyObservation {
    pub version: u32,
    pub count: u32,
    pub width: u16,
    pub height: u16,
    pub gap: u8,
    pub row_gap: u8,
    pub reserved: u16,
    pub items: [PolicyMember; CAPACITY],
}

const _: () = {
    assert!(std::mem::size_of::<PolicyMember>() == 8);
    assert!(std::mem::size_of::<PolicyObservation>() == 272);
};

impl PolicyObservation {
    fn model(&self) -> Option<RowModel> {
        let count = self.count as usize;
        if self.version != 1
            || !(1..=CAPACITY).contains(&count)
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

/// Pure evaluation for the trusted caller. It does not confer a user grant,
/// authenticate a peer, or authorize any native mutation. A refused or
/// unsupported policy returns a completely zeroed plan.
pub fn plan_policy_rows(package: &ValidatedMod, observation: &PolicyObservation) -> Response {
    let Some(policy) = package.row_policy() else {
        return Response::default();
    };
    let Some(model) = observation.model() else {
        return Response::default();
    };
    let event = BrowserHookEvent::TabStripRows {
        revision: 1,
        model: Some(model.clone()),
    };
    let Ok(Some(intent)) = policy.evaluate(&event) else {
        return Response::default();
    };
    let Some(rows) = model.assignment_rows(&intent.rows) else {
        return Response::default();
    };
    let mut request = Request {
        version: 1,
        count: observation.count,
        width: observation.width,
        height: observation.height,
        gap: observation.gap,
        row_gap: observation.row_gap,
        rows,
        ..Request::default()
    };
    for (index, (&member, &row)) in model.items.iter().zip(&intent.rows).enumerate() {
        request.items[index] = Member {
            preferred: member.0,
            minimum: member.1,
            row,
            primary_only: u8::from(member.primary_only()),
            reserved: 0,
        };
    }
    plan_visible(&request)
}

// Explicit development builds only. The trusted builder chooses a reviewed,
// unsigned fixture; ordinary SDK builds contain neither this export nor a
// package. The browser never reads a package file or executes guest code.
#[cfg(feature = "synthetic-row-preview")]
mod preview {
    use super::*;
    use std::sync::OnceLock;

    static PACKAGE: OnceLock<Option<ValidatedMod>> = OnceLock::new();
    const BUNDLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/row-preview.bmsdev"));

    #[unsafe(no_mangle)]
    pub extern "C" fn bms_plan_preview_policy_rows_v1(observation: PolicyObservation) -> Response {
        match PACKAGE.get_or_init(|| bms_sdk::verify_package(BUNDLE).ok()) {
            Some(package) => plan_policy_rows(package, &observation),
            None => Response::default(),
        }
    }
}
