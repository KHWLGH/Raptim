use super::*;
#[test]
fn selection_spans_filters_without_changing_hidden_checks() {
    let mut browsing = Browsing::default();
    browsing.toggle_visible(&[2, 4]);
    browsing.toggle_visible(&[1, 3]);
    assert_eq!(browsing.ordered_selection(&[3, 1], 1..=5), [3, 1, 2, 4]);
    browsing.toggle_visible(&[1, 3]);
    assert_eq!(browsing.ordered_selection(&[], 1..=5), [2, 4]);
    browsing.toggle(5, true, &[1, 5]);
    assert_eq!(browsing.ordered_selection(&[5], 1..=5), [5, 2, 4]);
}
#[test]
fn window_state_defaults_missing_fields() {
    let old: WindowState = serde_json::from_str(r#"{"width":440,"height":640}"#).unwrap();
    assert!(!old.always_on_top);
    assert!(old.collapsed.is_empty());
}
#[test]
fn search_scope_excludes_sibling_groups_and_stale_categories() {
    let collections = [
        (1, None),
        (2, Some(1)),
        (3, Some(1)),
        (4, None),
        (5, Some(4)),
    ]
    .into_iter()
    .map(|(id, parent_id)| crate::model::Collection {
        id,
        parent_id,
        name: id.to_string(),
        position: id,
    })
    .collect::<Vec<_>>();
    let eligible = |scope: SearchScope| {
        let includes = scope.category_filter(&collections, 1, 2);
        [2, 3, 5]
            .into_iter()
            .filter(|id| includes(*id))
            .collect::<Vec<_>>()
    };
    assert_eq!(eligible(SearchScope::All), [2, 3, 5]);
    assert_eq!(eligible(SearchScope::Group), [2, 3]);
    assert_eq!(eligible(SearchScope::Category), [2]);
    assert!(!SearchScope::Group.category_filter(&collections, 1, 2)(99));
    assert!(!SearchScope::Group.category_filter(&collections, 99, 2)(2));
}
#[test]
fn ranges_follow_display_order_and_ignore_stale_ids() {
    let mut b = Browsing::default();
    b.toggle(5, false, &[8, 5, 2, 9]);
    b.toggle(9, true, &[8, 5, 2, 9]);
    assert_eq!(b.selected, HashSet::from([5, 2, 9]));
    b.toggle(99, false, &[8, 5, 2, 9]);
    assert_eq!(b.selected.len(), 3);
    b.clear_selection();
    assert!(b.anchor.is_none());
}
#[test]
fn invalid_geometry_is_not_restored() {
    let mut s = WindowState {
        width: 320.,
        height: 360.,
        ..Default::default()
    };
    assert!(s.valid_geometry());
    for id in 0..=6 {
        s.edge = Some(id);
        assert!(s.valid_geometry());
    }
    s.edge = Some(7);
    assert!(!s.valid_geometry());
    s.edge = None;
    s.width = 319.;
    assert!(!s.valid_geometry());
    s.width = 320.;
    s.height = 359.;
    assert!(!s.valid_geometry());
    s.height = 360.;
    s.width = f32::NAN;
    assert!(!s.valid_geometry());
}

#[test]
fn main_window_phase_lifecycle_and_protection_resume_invariants() {
    use crate::docking::{DockAnchor, Edge};
    use crate::windowing::Rect;

    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(
        Edge::Right,
        Rect {
            x: 1520,
            y: 200,
            width: 400,
            height: 540,
        },
        work,
        1.5,
        r"\\.\DISPLAY1".into(),
    );

    let mut phase = MainWindowPhase::hidden(Some(Edge::Right));
    assert_eq!(phase.persisted_edge(), Some(Edge::Right));
    assert!(phase.dock_anchor().is_none());

    // Silent startup blocked by protection arms resume directly via fallback_anchor.
    phase.enter_protection(false, true, false, Some(anchor.clone()));
    assert!(phase.has_protection_resume());
    // Secondary Strict <-> Fullscreen transition does not overwrite existing resume_anchor.
    phase.enter_protection(false, true, false, None);
    assert!(phase.has_protection_resume());
    assert_eq!(
        phase.take_protection_resume(true, false),
        Some(anchor.clone())
    );
    assert!(!phase.has_protection_resume());
    assert_eq!(phase.persisted_edge(), Some(Edge::Right));

    // Active docked window preserves live anchor into protection and restores on release.
    phase.dock_at(anchor.clone(), false);
    assert_eq!(phase.dock_edge(), Some(Edge::Right));
    phase.enter_protection(true, true, false, None);
    assert_eq!(
        phase.take_protection_resume(true, false),
        Some(anchor.clone())
    );

    // Collapsed (SW_HIDE, visible == false) docked window also preserves its anchor across protection.
    phase.dock_at(anchor.clone(), true);
    assert!(phase.is_collapsed());
    phase.enter_protection(false, true, false, None);
    assert_eq!(
        phase.take_protection_resume(true, false),
        Some(anchor.clone())
    );

    // Pinned docked window does not auto-resume collapsed after protection.
    phase.dock_at(anchor.clone(), false);
    phase.enter_protection(true, true, true, None);
    assert!(phase.take_protection_resume(true, false).is_none());
    assert_eq!(phase.persisted_edge(), Some(Edge::Right));

    // Clicking X hides to tray while remembering the last docked edge; clearing dock memory
    // wipes it completely.
    phase.dock_at(anchor.clone(), false);
    phase.hide_to_tray();
    assert_eq!(
        phase,
        MainWindowPhase::Hidden {
            last_dock: Some(Edge::Right)
        }
    );
    phase.clear_dock_memory();
    assert_eq!(phase, MainWindowPhase::Hidden { last_dock: None });

    // DragState tracks pending vs active cleanly.
    let mut drag = DragState::Idle;
    assert!(!drag.is_engaged());
    drag = DragState::Pending {
        start_cursor: (100, 100),
        threshold_px: 6,
        saved_anchor: Some(anchor),
    };
    assert!(drag.is_engaged());
    assert!(!drag.is_active());
}
