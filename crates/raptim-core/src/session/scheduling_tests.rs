#[test]
fn notices_coalesce_replace_and_lose_the_oldest_when_full() {
    use super::NoticeQueue;
    let mut queue = NoticeQueue::default();
    assert_eq!(queue.take(), "");
    queue.push("第一条".into());
    queue.push("第一条".into());
    assert_eq!(queue.take(), "第一条", "repeats do not duplicate");
    for index in 0..10 {
        queue.push(format!("提示{index}"));
    }
    let flushed = queue.take();
    assert!(flushed.starts_with("提示9"), "{flushed}");
    assert!(flushed.contains("另有 7 条"), "{flushed}");
    assert!(flushed.contains("已省略 2 条"), "{flushed}");
    assert_eq!(queue.take(), "", "one flush drains the queue");
}
#[test]
fn hidden_is_stopped_and_motion_has_priority() {
    use super::interaction_interval as interval;
    assert_eq!(interval(false, true, true, false), None);
    assert_eq!(interval(true, true, true, false), Some(8));
    assert_eq!(interval(true, false, true, false), Some(16));
    assert_eq!(interval(true, false, true, true), Some(32));
    assert_eq!(interval(true, false, false, true), None);
}

#[test]
fn folded_sections_leave_only_navigable_items_in_the_index() {
    use super::{GridLayout, GridNav};
    let layout = GridLayout::build_folded(
        &[(1, "A", 3), (2, "B", 5), (3, "C", 1)],
        2,
        90,
        30,
        true,
        false,
        &[2].into(),
    );
    assert_eq!(layout.total_items, 4);
    let folded = layout.rows.iter().find(|row| row.collapsed).unwrap();
    assert_eq!((folded.section_count, folded.item_count), (5, 0));
    assert_eq!(layout.navigate(Some(2), GridNav::Down), Some(3));
    assert_eq!(layout.category_at_y(216.), Some(2));
    assert_eq!(layout.rows[2].header_index, Some(0));
    assert_eq!(folded.header_index, Some(3));
    assert_eq!(layout.rows[5].header_index, Some(4));
    assert_eq!(layout.category_at_y(1000.), Some(3));
}

#[test]
fn waterfall_rows_reference_their_own_heading_except_spacers_and_plain_grids() {
    use super::GridLayout;
    let sections = [(10, "First", 9), (20, "Empty", 0), (30, "Last", 8)];
    for (columns, row_height) in [(1, 30), (1, 48), (4, 92)] {
        let layout = GridLayout::build(&sections, columns, row_height, 30, true, true);
        for (index, row) in layout.rows.iter().enumerate() {
            if row.spacer {
                assert_eq!(row.header_index, None);
                continue;
            }
            let header_index = row.header_index.unwrap();
            let header = &layout.rows[header_index];
            assert!(header.is_header && header_index <= index);
            assert_eq!(header.category_id, row.category_id);
            assert_eq!(header_index == index, row.is_header);
        }
        let plain = GridLayout::build(&sections[..1], columns, row_height, 30, false, false);
        assert!(plain.rows.iter().all(|row| row.header_index.is_none()));
    }
}
#[test]
fn waterfall_grid_layout_slices_navigates_and_resolves_visibility() {
    use super::{GridLayout, GridNav};
    let layout = GridLayout::build(
        &[(10, "Tools", 5), (20, "Empty", 0), (30, "Games", 3)],
        3,
        90,
        30,
        true,
        false,
    );
    assert_eq!(layout.total_items, 8);
    assert!(layout.has_headers);
    assert_eq!(layout.tail_category_id, 30);
    // Header(10) + 2 rows(3+2) + Header(20, empty) + EmptySlot(20) + Header(30) + 1 row(3) = 7 rows.
    assert_eq!(layout.rows.len(), 7);
    assert!(layout.rows[0].is_header && layout.rows[0].category_id == 10);
    assert_eq!(
        (layout.rows[1].item_start, layout.rows[1].item_count),
        (0, 3)
    );
    assert_eq!(
        (layout.rows[2].item_start, layout.rows[2].item_count),
        (3, 2)
    );
    assert!(layout.rows[3].is_header && layout.rows[3].empty && layout.rows[3].category_id == 20);
    assert!(layout.rows[4].empty_slot && layout.rows[4].category_id == 20);
    assert!(layout.rows[5].is_header && !layout.rows[5].empty && layout.rows[5].category_id == 30);
    assert_eq!(
        (layout.rows[6].item_start, layout.rows[6].item_count),
        (5, 3)
    );

    // Down from col 2 on row 1 (item 2) clamps to col 1 on ragged row 2 (item 4).
    assert_eq!(layout.navigate(Some(2), GridNav::Down), Some(4));
    // Down from item 4 skips empty section header(20), empty slot(20) and header(30) to col 1 on Games (item 6).
    assert_eq!(layout.navigate(Some(4), GridNav::Down), Some(6));
    // Up from item 7 (Games col 2) skips headers & empty slot back to ragged Tools col 1 (item 4).
    assert_eq!(layout.navigate(Some(7), GridNav::Up), Some(4));
    assert_eq!(layout.navigate(None, GridNav::Home), Some(0));
    assert_eq!(layout.navigate(None, GridNav::End), Some(7));

    // Visible item range at scroll 0, viewport 150px (covers header 0..30 + row1 30..120 + row2 120..210).
    assert_eq!(layout.visible_item_range(0.0, 150.0, 0.0), (0, 5));
    // Scrolled down past Tools & empty slot into Games (header 284..314, row 314..404).
    assert_eq!(layout.visible_item_range(-284.0, 200.0, 0.0), (5, 8));
    // Category hit-testing by content Y.
    assert_eq!(layout.category_at_y(15.0), Some(10));
    assert_eq!(layout.category_at_y(225.0), Some(20));
    assert_eq!(layout.category_at_y(260.0), Some(20));
    assert_eq!(layout.category_at_y(320.0), Some(30));
}

#[test]
fn waterfall_collapse_clamps_and_anchors_scroll_and_slices_visible_rows() {
    use super::GridLayout;
    let mut collapsed = std::collections::HashSet::new();
    let sections = [
        (1, "Cat 1", 8),
        (2, "Cat 2", 8),
        (3, "Cat 3", 8),
        (4, "Cat 4", 8),
    ];
    // 4 cols, row_h=92, header_h=30 => each expanded section is 30 + 2*92 = 214px; total = 856px.
    let expanded = GridLayout::build_folded(&sections, 4, 92, 30, true, false, &collapsed);
    assert_eq!(expanded.total_height, 856);
    assert_eq!(expanded.sections.len(), 4);
    assert_eq!(expanded.section_y(4), Some(642));

    // Scrolled near bottom (viewport=400, scroll=-456); collapsing Cat 4 shrinks total to 672px.
    collapsed.insert(4);
    let folded_bottom = GridLayout::build_folded(&sections, 4, 92, 30, true, false, &collapsed);
    assert_eq!(folded_bottom.total_height, 672);
    let anchored = folded_bottom.anchored_scroll_y(&expanded, 4, -456.0, 400.0);
    assert_eq!(anchored, -272.0);

    // Collapsing while a section header was sticky (scrolled partway into Cat 3 at scroll=-520)
    // brings Cat 3's header cleanly to the top instead of leaving it off-screen above.
    collapsed.insert(3);
    let folded_sticky = GridLayout::build_folded(&sections, 4, 92, 30, true, false, &collapsed);
    assert_eq!(folded_sticky.total_height, 488);
    let sticky_anchored = folded_sticky.anchored_scroll_y(&expanded, 3, -520.0, 400.0);
    assert_eq!(sticky_anchored, -88.0);

    // Collapsing further until total_height (304px) < viewport (400px) always clamps back to 0.
    collapsed.insert(2);
    let shorter = GridLayout::build_folded(&sections, 4, 92, 30, true, false, &collapsed);
    assert_eq!(shorter.total_height, 304);
    assert_eq!(shorter.clamped_scroll_y(-456.0, 400.0), 0.0);
    assert_eq!(shorter.anchored_scroll_y(&expanded, 2, -456.0, 400.0), 0.0);

    // Row windowing slices exact intersecting rows with overscan.
    let (start, end) = expanded.visible_row_range(-214.0, 214.0, 0.0);
    assert_eq!((start, end), (3, 6));
}

#[test]
fn nav_drop_mode_and_tab_scroll_avoid_spurious_jumps() {
    use super::{nav_collection_drop_mode, reveal_tab_scroll_x};
    use crate::model::Collection;

    let cols = vec![
        Collection {
            id: 1,
            parent_id: None,
            name: "G1".into(),
            position: 0,
        },
        Collection {
            id: 2,
            parent_id: None,
            name: "G2".into(),
            position: 1,
        },
        Collection {
            id: 10,
            parent_id: Some(1),
            name: "C1".into(),
            position: 0,
        },
        Collection {
            id: 11,
            parent_id: Some(1),
            name: "C2".into(),
            position: 1,
        },
        Collection {
            id: 20,
            parent_id: Some(2),
            name: "C3".into(),
            position: 0,
        },
    ];

    // Self-drop is always rejected.
    assert_eq!(nav_collection_drop_mode(&cols, 1, 1), 0);
    assert_eq!(nav_collection_drop_mode(&cols, 10, 10), 0);
    // Same-level reorder returns 1 (never spring-loads).
    assert_eq!(nav_collection_drop_mode(&cols, 1, 2), 1);
    assert_eq!(nav_collection_drop_mode(&cols, 10, 11), 1);
    // Subcategory onto a different group returns 3; onto its current group is rejected.
    assert_eq!(nav_collection_drop_mode(&cols, 10, 2), 3);
    assert_eq!(nav_collection_drop_mode(&cols, 10, 1), 0);
    // Group onto subcategory or subcategory across parents is rejected.
    assert_eq!(nav_collection_drop_mode(&cols, 1, 10), 0);
    assert_eq!(nav_collection_drop_mode(&cols, 10, 20), 0);

    // Tab already fully visible inside [100, 400] (content_x = -100, visible_w = 300) must not jump.
    assert_eq!(
        reveal_tab_scroll_x(-100.0, 300.0, 600.0, 160.0, 70.0),
        -100.0
    );
    // Tab clipped on left scrolls minimally so left edge aligns.
    assert_eq!(reveal_tab_scroll_x(-100.0, 300.0, 600.0, 60.0, 70.0), -60.0);
    // Tab clipped on right scrolls minimally so right edge aligns.
    assert_eq!(
        reveal_tab_scroll_x(-100.0, 300.0, 600.0, 380.0, 70.0),
        -150.0
    );
    // Non-overflowing bar never scrolls.
    assert_eq!(reveal_tab_scroll_x(0.0, 300.0, 240.0, 120.0, 60.0), 0.0);

    // Horizontal wheel helper prefers dominant horizontal axis and maps vertical wheel-down to negative (pan right).
    assert_eq!(super::horizontal_wheel_delta(0.0, -1.0, 48.0), -48.0);
    assert_eq!(super::horizontal_wheel_delta(0.0, 1.0, 48.0), 48.0);
    assert_eq!(super::horizontal_wheel_delta(-2.0, 0.5, 48.0), -96.0);
    assert_eq!(super::horizontal_wheel_delta(f32::NAN, 1.0, 48.0), 0.0);
}
