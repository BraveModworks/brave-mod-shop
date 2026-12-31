//! Bounded tab-group value contract shared by the isolated ABI and the supervisor.
use crate::{
    native_command_runtime::{RuntimeError, Scope},
    native_tab_group_runtime::{
        TabGroupCallback, TabGroupEffect, TabGroupEvent, TabGroupPlan, TabGroupRuntime,
    },
};
use bms_sdk::tab_groups::{
    DragFeedback, DragHit, DragSample, DropEdge, DropTarget, Group, GroupAction, Tab,
    TabGroupModel, MAX_TABS,
};
use std::num::NonZeroU32;
mod wire;
pub use wire::{CAPTURE_BYTES, DECISION_BYTES};

pub const V1_MAX_TABS: usize = 128;
pub const CAPACITY_V2: usize = MAX_TABS;
const CANCEL: u32 = 0;
const COLLAPSE: u32 = 1;
const ACTIVATE: u32 = 2;
const APPEARANCE: u32 = 3;
const UNGROUP: u32 = 4;
const DRAG: u32 = 5;
const DROP: u32 = 6;
pub const READY: u32 = 7;
pub const DISABLE: u32 = 8;
pub const AVAILABLE: u32 = 18;
pub const RESTORE: u32 = 19;
const SINGLE_SELECTION: u32 = 1;
const EDITABLE: u32 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Item {
    pub id: u32,
    pub group: u32,
    pub flags: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Frame {
    pub version: u32,
    pub event: u32,
    pub lifetime: u64,
    pub revision: u64,
    pub at_ms: u64,
    pub flags: u32,
    pub count: u32,
    pub group_count: u32,
    pub active: u32,
    pub subject: u32,
    pub target: u32,
    pub hit: u32,
    pub remembered: u32,
    pub tabs: [Item; V1_MAX_TABS],
    pub groups: [Item; V1_MAX_TABS],
}

/// Expanded v2 value frame supporting up to `CAPACITY_V2` (512) tabs per window.
/// Always passed across FFI by pointer to avoid large UI-thread stack copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct FrameV2 {
    pub version: u32,
    pub event: u32,
    pub lifetime: u64,
    pub revision: u64,
    pub at_ms: u64,
    pub flags: u32,
    pub count: u32,
    pub group_count: u32,
    pub active: u32,
    pub subject: u32,
    pub target: u32,
    pub hit: u32,
    pub remembered: u32,
    pub tabs: [Item; CAPACITY_V2],
    pub groups: [Item; CAPACITY_V2],
}

impl Default for FrameV2 {
    fn default() -> Self {
        Self {
            version: 2,
            event: 0,
            lifetime: 0,
            revision: 0,
            at_ms: 0,
            flags: 0,
            count: 0,
            group_count: 0,
            active: 0,
            subject: 0,
            target: 0,
            hit: 0,
            remembered: 0,
            tabs: [Item::default(); CAPACITY_V2],
            groups: [Item::default(); CAPACITY_V2],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Decision {
    pub kind: u32,
    pub subject: u32,
    pub target: u32,
    pub flags: u32,
}

const _: () = {
    assert!(std::mem::size_of::<Frame>() == 3136);
    assert!(std::mem::size_of::<FrameV2>() == 64 + 2 * CAPACITY_V2 * 12);
    assert!(std::mem::size_of::<FrameV2>() == 12352);
    assert!(std::mem::size_of::<Decision>() == 16);
};

impl Frame {
    fn header(&self) -> FrameHeader {
        FrameHeader {
            event: self.event,
            revision: self.revision,
            at_ms: self.at_ms,
            flags: self.flags,
            count: self.count,
            group_count: self.group_count,
            active: self.active,
            subject: self.subject,
            target: self.target,
            hit: self.hit,
            remembered: self.remembered,
        }
    }

    /// READY and explicit CANCEL are control captures, not tab observations.
    /// CANCEL may carry a revision; READY starts with revision zero.
    fn empty_control_payload(&self) -> bool {
        empty_control(self.header(), &self.tabs, &self.groups)
    }

    pub fn valid_ready(&self) -> bool {
        self.event == READY && self.revision == 0 && self.empty_control_payload()
    }
}

fn empty_control(header: FrameHeader, tabs: &[Item], groups: &[Item]) -> bool {
    header.at_ms == 0
        && header.flags == 0
        && header.count == 0
        && header.group_count == 0
        && header.active == 0
        && header.subject == 0
        && header.target == 0
        && header.hit == 0
        && header.remembered == 0
        && tabs
            .iter()
            .chain(groups)
            .all(|item| *item == Item::default())
}

fn items_slice(items: &[Item], count: u32, mask: u32) -> Option<&[Item]> {
    let (used, tail) = items.split_at_checked(count as usize)?;
    (tail.iter().all(|item| *item == Item::default())
        && used.iter().all(|item| item.flags & !mask == 0))
    .then_some(used)
}

#[derive(Clone, Copy)]
struct FrameHeader {
    event: u32,
    revision: u64,
    at_ms: u64,
    flags: u32,
    count: u32,
    group_count: u32,
    active: u32,
    subject: u32,
    target: u32,
    hit: u32,
    remembered: u32,
}

fn build_model(header: FrameHeader, tabs: &[Item], groups: &[Item]) -> Option<TabGroupModel> {
    let tabs = items_slice(tabs, header.count, 3)?
        .iter()
        .map(|item| {
            Some(Tab {
                id: NonZeroU32::new(item.id)?,
                group: NonZeroU32::new(item.group),
                pinned: item.flags & 1 != 0,
                split: item.flags & 2 != 0,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let groups = items_slice(groups, header.group_count, 7)?
        .iter()
        .map(|item| {
            if item.group != 0 {
                return None;
            }
            Some(Group {
                id: NonZeroU32::new(item.id)?,
                collapsed: item.flags & 1 != 0,
                named: item.flags & 2 != 0,
                saved: item.flags & 4 != 0,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let model = TabGroupModel {
        revision: header.revision,
        active: NonZeroU32::new(header.active)?,
        tabs,
        groups,
        single_selection: header.flags & SINGLE_SELECTION != 0,
        editable: header.flags & EDITABLE != 0,
    };
    model.valid().then_some(model)
}

fn build_sample(header: FrameHeader) -> Option<DragSample> {
    let target = NonZeroU32::new(header.target)?;
    let hit = match header.hit {
        1 => DragHit::PrimaryCenter(DropTarget::Tab(target)),
        2 => DragHit::PrimaryCenter(DropTarget::Group(target)),
        3 => DragHit::PrimaryEdge(DropTarget::Tab(target), DropEdge::Before),
        4 => DragHit::PrimaryEdge(DropTarget::Tab(target), DropEdge::After),
        5 => DragHit::PrimaryEdge(DropTarget::Group(target), DropEdge::Before),
        6 => DragHit::PrimaryEdge(DropTarget::Group(target), DropEdge::After),
        7 => DragHit::MemberEdge(target, DropEdge::Before),
        8 => DragHit::MemberEdge(target, DropEdge::After),
        _ => return None,
    };
    Some(DragSample {
        source: NonZeroU32::new(header.subject)?,
        hit,
        at_ms: header.at_ms,
    })
}

fn build_event(header: FrameHeader, empty_control: bool) -> Option<TabGroupEvent> {
    let subject = NonZeroU32::new(header.subject);
    let remembered = NonZeroU32::new(header.remembered);
    match header.event {
        CANCEL if empty_control => Some(TabGroupEvent::CancelDrag),
        COLLAPSE => Some(TabGroupEvent::ModelChanged),
        ACTIVATE => Some(TabGroupEvent::HeaderActivated {
            group: subject?,
            remembered,
        }),
        APPEARANCE => Some(TabGroupEvent::Appearance {
            group: subject?,
            remembered,
        }),
        UNGROUP => Some(TabGroupEvent::Ungroup(subject?)),
        DRAG | DROP if header.hit == 0 && header.target == 0 => {
            Some(TabGroupEvent::DragOutside(subject?))
        }
        DRAG => Some(TabGroupEvent::DragSample(build_sample(header)?)),
        DROP => Some(TabGroupEvent::Drop(build_sample(header)?)),
        _ => None,
    }
}

impl FrameV2 {
    fn header(&self) -> FrameHeader {
        FrameHeader {
            event: self.event,
            revision: self.revision,
            at_ms: self.at_ms,
            flags: self.flags,
            count: self.count,
            group_count: self.group_count,
            active: self.active,
            subject: self.subject,
            target: self.target,
            hit: self.hit,
            remembered: self.remembered,
        }
    }

    fn empty_control_payload(&self) -> bool {
        empty_control(self.header(), &self.tabs, &self.groups)
    }

    pub fn valid_ready(&self) -> bool {
        self.event == READY && self.revision == 0 && self.empty_control_payload()
    }

    pub fn valid_header(&self, lifetime: u64) -> bool {
        self.version == 2 && self.lifetime == lifetime && self.flags & !3 == 0
    }

    pub fn plan(
        &self,
        runtime: &mut TabGroupRuntime,
        scope: Scope,
        sequence: u64,
    ) -> Option<Decision> {
        if !self.valid_header(scope.target_generation) {
            return None;
        }
        plan_frame(
            self.header(),
            &self.tabs,
            &self.groups,
            runtime,
            scope,
            sequence,
        )
    }
}

fn plan_frame(
    header: FrameHeader,
    tabs: &[Item],
    groups: &[Item],
    runtime: &mut TabGroupRuntime,
    scope: Scope,
    sequence: u64,
) -> Option<Decision> {
    let event = build_event(header, empty_control(header, tabs, groups))
        .unwrap_or(TabGroupEvent::MalformedCapture);
    let model = build_model(header, tabs, groups);
    let callback = TabGroupCallback {
        scope,
        sequence,
        revision: header.revision,
        event,
    };
    match runtime.plan(callback, model.as_ref()) {
        Ok(plan) => Some(reply(plan)),
        Err(RuntimeError::Retired | RuntimeError::RecoveryRequired) => {
            Some(Decision::effect(RESTORE, 0, 0, 0))
        }
        Err(_) => None,
    }
}

impl Decision {
    pub fn effect(kind: u32, subject: u32, target: u32, flags: u32) -> Self {
        Self {
            kind,
            subject,
            target,
            flags,
        }
    }

    fn action(action: GroupAction) -> Self {
        match action {
            GroupAction::Create { source, target } => {
                Self::effect(10, source.get(), target.get(), 0)
            }
            GroupAction::MoveTo {
                source,
                group,
                dissolve_previous,
            } => Self::effect(11, source.get(), group.get(), u32::from(dissolve_previous)),
            GroupAction::Reorder {
                source,
                target,
                edge,
            } => Self::effect(
                12,
                source.get(),
                target.get(),
                u32::from(edge == DropEdge::After),
            ),
            GroupAction::Remove {
                source,
                anchor,
                edge,
                dissolve_previous,
            } => {
                let (anchor, group) = match anchor {
                    DropTarget::Tab(id) => (id, false),
                    DropTarget::Group(id) => (id, true),
                };
                let flags = u32::from(edge == DropEdge::After)
                    | (u32::from(group) << 1)
                    | (u32::from(dissolve_previous) << 2);
                Self::effect(13, source.get(), anchor.get(), flags)
            }
            GroupAction::Ungroup { group } => Self::effect(14, group.get(), 0, 0),
            GroupAction::SetCollapsed { group, collapsed } => {
                Self::effect(15, group.get(), 0, u32::from(collapsed))
            }
            GroupAction::Activate { group, member } => {
                Self::effect(16, group.get(), member.get(), 0)
            }
        }
    }
}

fn reply(plan: TabGroupPlan) -> Decision {
    match plan {
        TabGroupPlan::Stock => Decision::default(),
        TabGroupPlan::Drag(feedback) => {
            let kind = match feedback {
                DragFeedback::Stock => 0,
                DragFeedback::Reorder => 1,
                DragFeedback::Pending => 2,
                DragFeedback::Armed => 3,
            };
            Decision {
                kind,
                ..Decision::default()
            }
        }
        TabGroupPlan::Effect(TabGroupEffect::KeepGroup) => Decision::effect(4, 0, 0, 0),
        TabGroupPlan::Effect(TabGroupEffect::Action(intent)) => Decision::action(intent.action),
        TabGroupPlan::Effect(TabGroupEffect::Appearance { group, value }) => {
            value.map_or_else(Decision::default, |appearance| {
                Decision::effect(
                    17,
                    group.get(),
                    appearance.representative.map_or(0, NonZeroU32::get),
                    u32::from(appearance.member_count.unwrap_or(0)),
                )
            })
        }
    }
}

impl Frame {
    pub fn valid_header(&self, lifetime: u64) -> bool {
        self.version == 1 && self.lifetime == lifetime && self.flags & !3 == 0
    }

    /// The caller assigns scope and sequence from the owning session.
    pub fn plan(
        &self,
        runtime: &mut TabGroupRuntime,
        scope: Scope,
        sequence: u64,
    ) -> Option<Decision> {
        if !self.valid_header(scope.target_generation) {
            return None;
        }
        plan_frame(
            self.header(),
            &self.tabs,
            &self.groups,
            runtime,
            scope,
            sequence,
        )
    }
}
