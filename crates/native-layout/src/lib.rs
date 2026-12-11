//! Trusted native layout ABI. Pure geometry, not an adapter loader or
//! browser access API. No pointers, allocation ownership, or strings cross
//! this interface. The native caller must establish its own UI lifetime.
pub mod row_policy;
#[cfg(feature = "runtime-tab-preview")]
pub mod runtime_preview;
#[cfg(feature = "runtime-tab-preview")]
pub mod runtime_preview_v2;
pub mod tab_session;
pub mod v2;

use bms_sdk::row_layout::{plan_rows, RowIntent, RowItem};
pub const CAPACITY: usize = 32;
pub const ABI_VERSION: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Member {
    pub preferred: u16,
    pub minimum: u16,
    pub row: u8,
    pub primary_only: u8,
    pub reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Request {
    pub version: u32,
    pub count: u32,
    pub width: u16,
    pub height: u16,
    pub gap: u8,
    pub row_gap: u8,
    pub rows: u8,
    pub reserved: u8,
    pub items: [Member; CAPACITY],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Response {
    /// 0 means refused; 1 means a complete plan.
    pub accepted: u32,
    pub count: u32,
    pub height: u16,
    pub primary_right: u16,
    pub reserved: u32,
    /// Indexed in the same order as the input, not sorted by row.
    pub rects: [Rect; CAPACITY],
}

const _: () = {
    assert!(std::mem::size_of::<Member>() == 8);
    assert!(std::mem::size_of::<Rect>() == 8);
    assert!(std::mem::size_of::<Request>() == 272);
    assert!(std::mem::size_of::<Response>() == 272);
};

/// The caller is a trusted, statically linked native adapter, never a mod.
/// A rejected request always returns a completely zeroed response.
pub fn plan_visible(request: &Request) -> Response {
    let count = request.count as usize;
    if request.version != ABI_VERSION
        || !(1..=CAPACITY).contains(&count)
        || request.reserved != 0
        || !(28..=48).contains(&request.height)
        || request.items[count..]
            .iter()
            .any(|item| *item != Member::default())
    {
        return Response::default();
    }
    if request.items[..count].iter().any(|item| {
        item.reserved != 0
            || item.primary_only > 1
            || (item.primary_only == 1 && (item.row != 0 || item.preferred != item.minimum))
    }) {
        return Response::default();
    }
    let intent = RowIntent {
        width_px: request.width,
        height_px: request.height,
        gap_px: request.gap,
        row_gap_px: request.row_gap,
        row_count: request.rows,
        items: request.items[..count]
            .iter()
            .enumerate()
            .map(|(i, item)| RowItem {
                id: i as u32 + 1,
                row: item.row,
                preferred_width_px: item.preferred,
                min_width_px: item.minimum,
            })
            .collect(),
    };
    let Ok(plan) = plan_rows(&intent) else {
        return Response::default();
    };
    let mut out = Response {
        accepted: 1,
        count: request.count,
        height: plan.height_px,
        ..Response::default()
    };
    for p in plan.placements {
        let index = (p.id - 1) as usize;
        out.rects[index] = Rect {
            x: p.x,
            y: p.y,
            width: p.width,
            height: p.height,
        };
        if p.row == 0 {
            out.primary_right = out.primary_right.max(p.x + p.width);
        }
    }
    out
}

/// Unique, versioned symbol. Only primitive integer POD fields by value.
#[unsafe(no_mangle)]
pub extern "C" fn bms_plan_visible_rows_v1(request: Request) -> Response {
    plan_visible(&request)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Request {
        let mut r = Request {
            version: 1,
            count: 4,
            width: 320,
            height: 32,
            gap: 2,
            row_gap: 4,
            rows: 2,
            ..Request::default()
        };
        r.items[..4].copy_from_slice(&[
            Member {
                preferred: 56,
                minimum: 56,
                primary_only: 1,
                ..Member::default()
            },
            Member {
                preferred: 200,
                minimum: 64,
                row: 1,
                ..Member::default()
            },
            Member {
                preferred: 200,
                minimum: 64,
                row: 1,
                ..Member::default()
            },
            Member {
                preferred: 140,
                minimum: 64,
                ..Member::default()
            },
        ]);
        r
    }
    #[test]
    fn reordered_plan_maps_back_to_input_positions() {
        let p = bms_plan_visible_rows_v1(sample());
        assert_eq!(
            (p.accepted, p.count, p.height, p.primary_right),
            (1, 4, 68, 198)
        );
        assert_eq!(
            p.rects[1],
            Rect {
                x: 0,
                y: 36,
                width: 159,
                height: 32
            }
        );
        assert_eq!(
            p.rects[2],
            Rect {
                x: 161,
                y: 36,
                width: 159,
                height: 32
            }
        );
        assert_eq!(p.rects[3].x, 58);
    }
    #[test]
    fn invalid_inputs_are_completely_zeroed() {
        let mut r = sample();
        r.count = 33;
        assert_eq!(plan_visible(&r), Response::default());
        r = sample();
        r.version = 2;
        assert_eq!(plan_visible(&r), Response::default());
        r = sample();
        r.items[0].row = 1;
        assert_eq!(plan_visible(&r), Response::default());
        r = sample();
        r.items[0].minimum = 16;
        assert_eq!(plan_visible(&r), Response::default());
        r = sample();
        r.items[31].preferred = 1;
        assert_eq!(plan_visible(&r), Response::default());
        r = sample();
        r.width = 120;
        assert_eq!(plan_visible(&r), Response::default());
        r = sample();
        r.items[1].reserved = 1;
        assert_eq!(plan_visible(&r), Response::default());
    }
    #[test]
    fn bounded_maximum_is_deterministic() {
        let mut r = sample();
        r.count = 32;
        r.rows = 1;
        r.width = 16384;
        r.items.fill(Member {
            preferred: 1024,
            minimum: 64,
            ..Member::default()
        });
        let p = plan_visible(&r);
        assert_eq!(p.accepted, 1);
        assert_eq!(p.primary_right, 16384);
        assert_eq!(plan_visible(&r), p);
        assert!(p.rects.iter().all(|x| x.width >= 64));
    }
}
