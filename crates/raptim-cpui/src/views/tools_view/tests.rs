use super::*;
use cpui::{App, Context, Offscreen};

struct ToolsControlsHarness {
    backdrop_clicks: u32,
    btn_clicks: u32,
    btn_rect: cpui::Rect,
}

impl App for ToolsControlsHarness {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let palette = FluentPalette::for_mode(false, 1.0);
        ui.stack().fill().bg(palette.canvas).children(|ui| {
            let clicked_bg = tools_modal_card(ui, &palette, (0.0, 0.0, 0.0, 0.0), 1.0, &mut |ui| {
                let (_, r) = ui.row().children_with_response(|ui| {
                    if compact_outline_button(ui, &palette, "重定位") {
                        self.btn_clicks += 1;
                    }
                });
                self.btn_rect = r.rect();
            });
            if clicked_bg {
                self.backdrop_clicks += 1;
            }
        });
    }
}

#[test]
fn tools_modal_and_compact_outline_button_support_keyboard_and_bounds() {
    let (light, _) = crate::theme::themes();
    let mut renderer = Offscreen::new(396.0, 540.0, 1.0).unwrap();
    let mut ctx = Context::new(light);
    let mut app = ToolsControlsHarness {
        backdrop_clicks: 0,
        btn_clicks: 0,
        btn_rect: cpui::Rect::default(),
    };

    ctx.frame(&mut renderer, &mut app);
    ctx.frame(&mut renderer, &mut app);
    assert!(
        app.btn_rect.w > 24.0 && (app.btn_rect.h - 24.0).abs() < 0.5,
        "compact_outline_button should size to text width and 24px height, got {:?}",
        app.btn_rect
    );

    // Tab focuses compact_outline_button and Enter/Space activates it.
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut app);
    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.btn_clicks, 1);

    ctx.input.keys.push(Key::Space);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.btn_clicks, 2);
}

#[test]
fn discover_overlay_accesskit_select_all_none_and_escape_close() {
    use crate::test_harness::{ViewHarness, first_group_and_category, new_headless_app};
    use cpui::accesskit::Role;
    use raptim_core::{model::Target, platform::DiscoveredApp};

    let mut app = new_headless_app(false, false);
    let (_, cat_id) = first_group_and_category(&app);
    let apps = (0..3)
        .map(|i| DiscoveredApp {
            name: format!("Demo App {i}"),
            detail: format!(r"C:\Program Files\Demo\app{i}.exe"),
            target: Target::File {
                path: format!(r"C:\Program Files\Demo\app{i}.exe"),
            },
            icon_source: None,
        })
        .collect();
    app.tools_state
        .open_preview_discover(cat_id, apps, vec![false; 3]);

    let mut h = ViewHarness::main(app, 396.0, 540.0);
    assert!(h.settle(30).is_ok(), "discover overlay must settle cleanly");
    h.assert_a11y_and_layout_invariants(396.0, 540.0);

    // Click Select All via AccessKit.
    assert!(
        h.a11y_click_bilingual(Some(Role::Button), "全选", "All"),
        "expected Select All button in AccessKit tree"
    );
    assert_eq!(h.tools_state.discovered_checked, vec![true, true, true]);

    // Click Select None via AccessKit.
    assert!(
        h.a11y_click_bilingual(Some(Role::Button), "全不选", "None"),
        "expected Select None button in AccessKit tree"
    );
    assert_eq!(h.tools_state.discovered_checked, vec![false, false, false]);

    // Exercise AccessKit SetValue on the discover filter input.
    let (filter_id, _) = h
        .a11y_nodes_by_role(Role::TextInput)
        .into_iter()
        .next()
        .expect("discover filter TextInput in AccessKit tree");
    assert!(h.a11y_set_value(filter_id, "App 1"));
    assert_eq!(h.tools_state.discover_filter, "App 1");

    // Escape closes the discover overlay and clears its buffers without hiding MainWindow.
    h.drain_events();
    h.press_key(Key::Escape);
    assert!(!h.tools_state.discover_open);
    assert!(h.tools_state.discovered.is_empty());
    assert!(
        !h.drain_events()
            .into_iter()
            .any(|ev| matches!(ev, AppEvent::UiCommand(UiCommand::CollapseOrHideOnEscape)))
    );
}

#[test]
fn broken_and_conversion_overlays_pass_a11y_invariants_and_dismiss_on_escape() {
    use crate::test_harness::{ViewHarness, first_group_and_category, new_headless_app};
    use raptim_core::commands::ConversionPreview;

    let mut app = new_headless_app(false, false);
    let (group_id, cat_id) = first_group_and_category(&app);
    app.tools_state.open_preview_broken(vec![BrokenItem {
        id: 1,
        name: "Missing Tool".into(),
        target: r"C:\Missing\tool.exe".into(),
        reason: "File not found".into(),
        relocatable: true,
    }]);

    let mut h = ViewHarness::main(app, 396.0, 540.0);
    assert!(h.settle(30).is_ok(), "broken overlay must settle cleanly");
    h.assert_a11y_and_layout_invariants(396.0, 540.0);

    h.drain_events();
    h.press_key(Key::Escape);
    assert!(!h.tools_state.broken_open);
    assert!(
        !h.drain_events()
            .into_iter()
            .any(|ev| matches!(ev, AppEvent::UiCommand(UiCommand::CollapseOrHideOnEscape)))
    );

    // Open Batch Path Conversion overlay and verify invariants + Escape dismissal.
    h.tools_state.open_preview_conversion(
        true,
        HashSet::from([cat_id]),
        HashSet::from([group_id]),
        ConversionPreview {
            entries: Vec::new(),
            unchanged: 0,
            skipped: Vec::new(),
            selected: Vec::new(),
        },
    );
    assert!(
        h.settle(30).is_ok(),
        "conversion overlay must settle cleanly"
    );
    h.assert_a11y_and_layout_invariants(396.0, 540.0);

    h.drain_events();
    h.press_key(Key::Escape);
    assert!(!h.tools_state.conversion_open);
    assert!(
        !h.drain_events()
            .into_iter()
            .any(|ev| matches!(ev, AppEvent::UiCommand(UiCommand::CollapseOrHideOnEscape)))
    );
}

#[test]
fn import_overlay_lists_importers_guards_busy_escape_and_disables_buttons() {
    use crate::test_harness::{ViewHarness, new_headless_app};
    use cpui::accesskit::Role;

    let mut app = new_headless_app(false, false);
    app.tools_state.open_preview_import();
    let expected_importers = raptim_core::data_import::importers().len();
    assert!(expected_importers > 0);

    let mut h = ViewHarness::main(app, 396.0, 540.0);
    assert!(h.settle(30).is_ok(), "import overlay must settle cleanly");
    h.assert_a11y_and_layout_invariants(396.0, 540.0);

    let import_buttons: Vec<_> = h
        .a11y_nodes_by_role(Role::Button)
        .into_iter()
        .filter(|(_, node)| {
            node.label()
                .is_some_and(|l| l.contains("选择文件并导入") || l.contains("Choose file & import"))
        })
        .collect();
    assert_eq!(import_buttons.len(), expected_importers);
    assert!(import_buttons.iter().all(|(_, n)| !n.is_disabled()));

    // While an import is in flight, buttons disable in AccessKit and Escape must NOT close.
    h.import_apply_inflight = true;
    h.frames(2);
    let busy_buttons: Vec<_> = h
        .a11y_nodes_by_role(Role::Button)
        .into_iter()
        .filter(|(_, node)| {
            node.label()
                .is_some_and(|l| l.contains("选择文件并导入") || l.contains("Choose file & import"))
        })
        .collect();
    assert_eq!(busy_buttons.len(), expected_importers);
    assert!(busy_buttons.iter().all(|(_, n)| n.is_disabled()));
    h.press_key(Key::Escape);
    assert!(
        h.tools_state.import_open,
        "Escape must not dismiss import overlay while import_apply_inflight is true"
    );

    // Once idle again, Escape closes cleanly.
    h.import_apply_inflight = false;
    h.press_key(Key::Escape);
    assert!(!h.tools_state.import_open);
}
