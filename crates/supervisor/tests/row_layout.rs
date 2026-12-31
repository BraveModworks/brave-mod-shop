use bms_supervisor::row_layout::{
    plan_rows, plan_rows_json, RowIntent, RowItem, RowPlanError, MAX_INPUT_BYTES,
};

fn item(id: u32, row: u8, preferred: u16, min: u16) -> RowItem {
    RowItem {
        id,
        row,
        preferred_width_px: preferred,
        min_width_px: min,
    }
}
fn fixture() -> RowIntent {
    RowIntent {
        width_px: 320,
        height_px: 32,
        gap_px: 4,
        row_gap_px: 2,
        row_count: 2,
        items: vec![
            item(1, 0, 100, 100),
            item(2, 1, 200, 64),
            item(3, 0, 200, 64),
            item(4, 1, 200, 64),
        ],
    }
}
#[test]
fn every_item_has_one_nonoverlapping_bounded_placement() {
    let p = plan_rows(&fixture()).unwrap();
    assert_eq!(p.height_px, 66);
    assert_eq!(
        p.placements.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![1, 3, 2, 4]
    );
    assert_eq!((p.placements[0].x, p.placements[0].width), (0, 100));
    assert_eq!((p.placements[1].x, p.placements[1].width), (104, 200));
    assert_eq!((p.placements[2].y, p.placements[2].width), (34, 158));
    assert_eq!((p.placements[3].x, p.placements[3].width), (162, 158));
}
#[test]
fn proportional_shrink_preserves_fixed_and_minimum_widths() {
    let mut f = fixture();
    f.items = vec![
        item(1, 0, 100, 100),
        item(2, 0, 200, 100),
        item(3, 0, 120, 40),
    ];
    f.row_count = 1;
    let p = plan_rows(&f).unwrap();
    assert_eq!(p.placements[0].width, 100);
    assert!(p.placements[1].width >= 100 && p.placements[2].width >= 40);
    assert_eq!(p.placements[2].x + p.placements[2].width, 320);
}
#[test]
fn refuses_overflow_instead_of_hiding_items() {
    let mut f = fixture();
    f.width_px = 120;
    assert_eq!(plan_rows(&f), Err(RowPlanError::InsufficientSpace));
}
#[test]
fn rejects_duplicate_zero_and_out_of_range_ids_or_rows() {
    let mut f = fixture();
    f.items[1].id = 1;
    assert_eq!(plan_rows(&f), Err(RowPlanError::DuplicateId));
    f.items[1].id = 0;
    assert_eq!(plan_rows(&f), Err(RowPlanError::InvalidItem));
    f.items[1].id = 2;
    f.items[1].row = 2;
    assert_eq!(plan_rows(&f), Err(RowPlanError::InvalidItem));
}
#[test]
fn rejects_empty_rows_invalid_dimensions_and_item_bounds() {
    let mut f = fixture();
    f.row_count = 3;
    assert_eq!(plan_rows(&f), Err(RowPlanError::EmptyRow));
    f.row_count = 2;
    f.height_px = 65;
    assert_eq!(plan_rows(&f), Err(RowPlanError::InvalidGeometry));
    f.height_px = 32;
    f.items[0].min_width_px = 101;
    assert_eq!(plan_rows(&f), Err(RowPlanError::InvalidItem));
}
#[test]
fn bounded_json_refuses_unknown_fields_and_oversize() {
    assert_eq!(
        plan_rows_json(&vec![b' '; MAX_INPUT_BYTES + 1]),
        Err(RowPlanError::InvalidDocument)
    );
    assert_eq!(plan_rows_json(br#"{"widthPx":320,"heightPx":32,"gapPx":2,"rowGapPx":2,"rowCount":1,"items":[],"command":"test"}"#),Err(RowPlanError::InvalidDocument));
    assert_eq!(plan_rows_json(br#"{"widthPx":320,"widthPx":321,"heightPx":32,"gapPx":2,"rowGapPx":2,"rowCount":1,"items":[]}"#),Err(RowPlanError::InvalidDocument));
}
#[test]
fn max_count_and_width_arithmetic_are_bounded() {
    let mut f = fixture();
    f.row_count = 1;
    f.width_px = 16384;
    let max = bms_sdk::row_layout::MAX_ITEMS as u32;
    f.items = (1..=max).map(|id| item(id, 0, 1024, 16)).collect();
    let p = plan_rows(&f).unwrap();
    assert_eq!(p.placements.len(), max as usize);
    let last = p.placements.last().unwrap();
    assert_eq!(last.x + last.width, 16384);
    f.items.push(item(max + 1, 0, 100, 16));
    assert_eq!(plan_rows(&f), Err(RowPlanError::InvalidGeometry));
}
#[test]
fn generic_four_rows_are_not_a_tab_group_policy() {
    let mut f = fixture();
    f.row_count = 4;
    f.items = (0..4)
        .map(|row| item(u32::from(row) + 1, row, 100, 100))
        .collect();
    let plan = plan_rows(&f).unwrap();
    assert_eq!(plan.height_px, 134);
    assert_eq!(plan.placements[3].y, 102);
}
#[test]
fn many_valid_geometries_never_clip_or_overlap() {
    for width in [120, 160, 320, 800, 16384] {
        for count in 1..=128u32 {
            let f = RowIntent {
                width_px: width,
                height_px: 32,
                gap_px: 3,
                row_gap_px: 4,
                row_count: 1,
                items: (1..=count)
                    .map(|id| item(id, 0, 64 + (id % 16) as u16, 16))
                    .collect(),
            };
            let minimum = 16 * count + 3 * (count - 1);
            match plan_rows(&f) {
                Ok(p) => {
                    assert!(minimum <= u32::from(width));
                    assert_eq!(p.placements.len(), count as usize);
                    for (index, place) in p.placements.iter().enumerate() {
                        assert!(place.width >= 16);
                        assert!(u32::from(place.x) + u32::from(place.width) <= u32::from(width));
                        if index > 0 {
                            let prev = p.placements[index - 1];
                            assert_eq!(place.x, prev.x + prev.width + 3);
                        }
                    }
                }
                Err(e) => {
                    assert_eq!(e, RowPlanError::InsufficientSpace);
                    assert!(minimum > u32::from(width));
                }
            }
        }
    }
}
