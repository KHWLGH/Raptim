//! In-window Fluent modal overlays for `editor_view`:
//! - Unsaved changes discard confirmation (`discard_confirm`)
//! - Expandable Group -> Category tree selector (`collection_open`)
//! - Grouped System Action picker with live vector previews (`action_picker_open`)
//! - Searchable Installed Apps (AUMID) picker (`picker_open`)
//! - Async PE Icon Library gallery (`icon_picker_open`)

use super::logic::{
    build_category_tree_nodes, filter_installed_apps, key_picker_groups, resolve_target_pe_path,
    system_action_groups, system_icon_dll,
};
use super::{
    apply_pe_icon, close_app_picker, close_editor_clean, close_icon_picker, confirm_app_picker,
    load_pe_icons, select_category, select_system_action, start_browse_pe_source,
    toggle_category_group,
};
use crate::state::CpuiApp;
use crate::theme::FluentPalette;
use crate::ui_helpers::{self, transparent};
use cpui::{CursorIcon, IconName, Ui};
use raptim_core::{i18n, icons, model::SystemAction};

/// Renders the highest-priority active modal overlay on top of a full-window scrim.
#[inline(never)]
pub(super) fn render_active_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    if app.editor_state.discard_confirm {
        render_discard_modal(app, ui, palette, progress);
    } else if app.editor_state.collection_open {
        render_category_tree_modal(app, ui, palette, progress);
    } else if app.editor_state.action_picker_open {
        render_system_action_modal(app, ui, palette, progress);
    } else if app.editor_state.key_picker_open {
        render_key_picker_modal(app, ui, palette, progress);
    } else if app.editor_state.icon_picker_open {
        render_pe_icon_modal(app, ui, palette, progress);
    } else if app.editor_state.picker_open {
        render_app_picker_modal(app, ui, palette, progress);
    }
}

/// Renders a full-window modal scrim blocking background clicks and returns whether the backdrop
/// outside the modal panel was clicked.
fn render_scrim_modal(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    inset_px: f32,
    centered_card: bool,
    progress: f32,
    panel: impl FnOnce(&mut Ui<'_>),
) -> bool {
    let mut panel = Some(panel);
    let (pad, gap) = if centered_card {
        (16.0, 12.0)
    } else {
        (12.0, 8.0)
    };
    ui_helpers::scrim_modal_animated(
        ui,
        palette,
        inset_px,
        centered_card,
        380.0,
        pad,
        gap,
        progress,
        &mut |ui| {
            if let Some(panel) = panel.take() {
                panel(ui);
            }
        },
    )
}

fn modal_header(ui: &mut Ui<'_>, palette: &FluentPalette, title: &str) -> bool {
    ui_helpers::modal_header(ui, palette, title)
}

#[inline(never)]
fn render_discard_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let mut keep = false;
    let mut discard = false;

    let _ = render_scrim_modal(ui, palette, 18.0, true, progress, |ui| {
        ui_helpers::text_styled(
            ui,
            i18n::t("放弃未保存的更改？", "Discard unsaved changes?"),
            14.0,
            true,
            palette.foreground,
        );
        ui_helpers::text_styled(
            ui,
            i18n::t(
                "关闭后将丢失本次编辑的内容。",
                "Closing now will discard your edits.",
            ),
            12.0,
            false,
            palette.muted,
        );
        let (k, d) = ui_helpers::confirm_footer(
            ui,
            i18n::t("继续编辑", "Keep editing"),
            i18n::t("放弃更改", "Discard"),
            false,
            false,
            false,
        );
        keep = k;
        discard = d;
    });

    if keep {
        app.editor_state.discard_confirm = false;
        app.editor_state.focus_name_next = true;
    } else if discard {
        close_editor_clean(app);
    }
}

#[inline(never)]
fn render_category_tree_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let nodes = build_category_tree_nodes(
        &app.collections,
        &app.settings,
        &app.editor_state.collection_expanded,
    );
    let current_id = app.editor_state.collection_id;
    let cursor = if nodes.is_empty() {
        0
    } else {
        app.editor_state.collection_cursor.min(nodes.len() - 1)
    };
    app.editor_state.collection_cursor = cursor;

    let mut close = false;
    let mut toggle_group = None;
    let mut pick_leaf = None;
    let mut next_cursor = None;

    let backdrop = render_scrim_modal(ui, palette, 12.0, false, progress, |ui| {
        if modal_header(ui, palette, i18n::t("选择所属分类", "Choose category")) {
            close = true;
        }
        ui.column()
            .fill()
            .bg(palette.navigation)
            .border(palette.hairline, palette.subtle_stroke)
            .rounded(palette.radius_md)
            .p(4)
            .overflow_hidden()
            .children(|ui| {
                if nodes.is_empty() {
                    ui.column().fill().center().p(16).children(|ui| {
                        ui.text(i18n::t(
                            "所有子分类均已关联文件夹（只读），请先新建普通子分类",
                            "All subcategories are linked folders (read-only); create a regular category first",
                        ))
                        .text_size(12)
                        .text_color(palette.muted);
                    });
                } else {
                    ui.scroll()
                        .fill()
                        .gap(2)
                        .scrollbar_gutter()
                        .children(|ui| {
                            for (idx, node) in nodes.iter().enumerate() {
                                let is_group = node.parent_id.is_none();
                                let is_selected = !is_group && node.id == current_id;
                                let is_cursor = idx == cursor;
                                let row_bg = if is_selected {
                                    palette.selection
                                } else if is_cursor {
                                    palette.hover
                                } else {
                                    transparent()
                                };
                                let border_color = if is_cursor {
                                    palette.accent
                                } else {
                                    transparent()
                                };
                                let (_, resp) = ui.key(("cat-node", node.id), |ui| {
                                    ui.row()
                                        .w_fill()
                                        .h(30)
                                        .pl(if is_group { 8 } else { 26 })
                                        .pr(8)
                                        .gap(6)
                                        .items_center()
                                        .bg(row_bg)
                                        .border(palette.hairline, border_color)
                                        .rounded(palette.radius_sm)
                                        .hover(|s| {
                                            if is_selected {
                                                s
                                            } else {
                                                s.bg(palette.hover)
                                            }
                                        })
                                        .children_with_response(|ui| {
                                            if is_group {
                                                ui.icon(if node.expanded {
                                                    IconName::ChevronDown
                                                } else {
                                                    IconName::ChevronRight
                                                })
                                                .size(13)
                                                .text_color(palette.muted);
                                                ui.icon(IconName::Folder)
                                                    .size(14)
                                                    .text_color(palette.muted);
                                                ui.text(&node.name)
                                                    .font_semibold()
                                                    .text_size(12)
                                                    .text_color(palette.foreground)
                                                    .w_fill()
                                                    .truncate();
                                            } else {
                                                ui.text(&node.name)
                                                    .text_size(12)
                                                    .text_color(if is_selected {
                                                        palette.accent
                                                    } else {
                                                        palette.foreground
                                                    })
                                                    .w_fill()
                                                    .truncate();
                                                if is_selected {
                                                    ui.icon(IconName::Check)
                                                        .size(14)
                                                        .text_color(palette.accent);
                                                }
                                            }
                                        })
                                });
                                if resp.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                if resp.clicked() {
                                    next_cursor = Some(idx);
                                    if is_group {
                                        toggle_group = Some(node.id);
                                    } else {
                                        pick_leaf = Some(node.id);
                                    }
                                }
                            }
                        });
                }
            });
        ui.row()
            .w_fill()
            .gap(8)
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.text(i18n::t(
                    "方向键浏览 · Enter 选择 · Esc 关闭",
                    "Arrows to navigate · Enter to select · Esc to close",
                ))
                .text_size(11)
                .text_color(palette.muted)
                .w_fill()
                .truncate();
                ui.column().min_w(72).children(|ui| {
                    if ui
                        .button(i18n::t("关闭", "Close"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
    });

    if let Some(idx) = next_cursor {
        app.editor_state.collection_cursor = idx;
    }
    if let Some(group_id) = toggle_group {
        toggle_category_group(app, group_id);
    } else if let Some(cat_id) = pick_leaf {
        select_category(app, cat_id);
    } else if close || backdrop {
        app.editor_state.collection_open = false;
        app.editor_state.focus_name_next = true;
    }
}

#[inline(never)]
fn render_system_action_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let current_action = SystemAction::from_index(app.editor_state.system_action_index);
    let icon_edge = icons::target_physical_edge(20, ui.scale_factor());
    let mut close = false;
    let mut picked: Option<SystemAction> = None;

    let backdrop = render_scrim_modal(ui, palette, 12.0, false, progress, |ui| {
        if modal_header(ui, palette, i18n::t("选择系统功能", "Choose system action")) {
            close = true;
        }
        let filter_resp = ui
            .text_input(&mut app.editor_state.action_filter)
            .placeholder(i18n::t("搜索 42 项系统功能…", "Search 42 system actions…"))
            .icon(IconName::Search)
            .clearable()
            .w_fill()
            .response();
        if std::mem::take(&mut app.editor_state.focus_action_filter_next) {
            ui.focus(&filter_resp);
        }

        let groups = system_action_groups(&app.editor_state.action_filter);
        let destructive_tag = i18n::t("需确认", "Confirm");
        ui.column()
            .fill()
            .bg(palette.navigation)
            .border(palette.hairline, palette.subtle_stroke)
            .rounded(palette.radius_md)
            .p(4)
            .overflow_hidden()
            .children(|ui| {
                if groups.is_empty() {
                    ui.column().fill().center().p(16).children(|ui| {
                        ui.text(i18n::t("没有匹配的系统功能", "No matching system actions"))
                            .text_size(12)
                            .text_color(palette.muted);
                    });
                } else {
                    ui.scroll().fill().gap(4).scrollbar_gutter().children(|ui| {
                        for (group_title, actions) in &groups {
                            ui.row().w_fill().px(8).pt(4).pb(2).children(|ui| {
                                ui.text(*group_title)
                                    .font_semibold()
                                    .text_size(11)
                                    .text_color(palette.muted);
                            });
                            for &action in actions {
                                let selected = action == current_action;
                                let bmp =
                                    app.icon_store.get_system_action_bitmap(action, icon_edge);
                                let (_, resp) = ui.key(("sys-act", action.index()), |ui| {
                                    ui.row()
                                        .w_fill()
                                        .h(30)
                                        .px(8)
                                        .gap(8)
                                        .items_center()
                                        .bg(if selected {
                                            palette.selection
                                        } else {
                                            transparent()
                                        })
                                        .rounded(palette.radius_sm)
                                        .hover(|s| if selected { s } else { s.bg(palette.hover) })
                                        .children_with_response(|ui| {
                                            ui.image(&bmp).size(18, 18);
                                            ui.text(action.label())
                                                .text_size(12)
                                                .text_color(if selected {
                                                    palette.accent
                                                } else {
                                                    palette.foreground
                                                })
                                                .w_fill()
                                                .truncate();
                                            if action.is_destructive() {
                                                ui.badge(destructive_tag).warning();
                                            }
                                            if selected {
                                                ui.icon(IconName::Check)
                                                    .size(14)
                                                    .text_color(palette.accent);
                                            }
                                        })
                                });
                                if resp.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                if resp.clicked() {
                                    picked = Some(action);
                                }
                            }
                        }
                    });
                }
            });

        ui.row().w_fill().justify_end().children(|ui| {
            ui.column().min_w(72).children(|ui| {
                if ui
                    .button(i18n::t("取消", "Cancel"))
                    .outline()
                    .w_fill()
                    .clicked()
                {
                    close = true;
                }
            });
        });
    });

    if let Some(action) = picked {
        select_system_action(app, action);
        app.editor_state.action_picker_open = false;
    } else if close || backdrop {
        app.editor_state.action_picker_open = false;
    }
}

#[inline(never)]
fn render_key_picker_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let current = app.editor_state.key_input.trim().to_ascii_uppercase();
    let en = i18n::is_en();
    let mut close = false;
    let mut clear_key = false;
    let mut picked: Option<&'static str> = None;

    let backdrop = render_scrim_modal(ui, palette, 12.0, false, progress, |ui| {
        if modal_header(ui, palette, i18n::t("选择按键", "Choose key")) {
            close = true;
        }
        let filter_resp = ui
            .text_input(&mut app.editor_state.key_picker_filter)
            .placeholder(i18n::t(
                "搜索按键，例如 E、F13、Tab、静音…",
                "Search keys, e.g. E, F13, Tab, Mute…",
            ))
            .icon(IconName::Search)
            .clearable()
            .w_fill()
            .response();
        if std::mem::take(&mut app.editor_state.focus_key_picker_filter_next) {
            ui.focus(&filter_resp);
        }
        let groups = key_picker_groups(&app.editor_state.key_picker_filter);
        ui.column()
            .fill()
            .bg(palette.navigation)
            .border(palette.hairline, palette.subtle_stroke)
            .rounded(palette.radius_md)
            .p(8)
            .overflow_hidden()
            .children(|ui| {
                if groups.is_empty() {
                    ui.column().fill().center().p(16).children(|ui| {
                        ui.text(i18n::t("没有匹配的按键", "No matching keys"))
                            .text_size(12)
                            .text_color(palette.muted);
                    });
                } else {
                    ui.scroll().fill().gap(8).scrollbar_gutter().children(|ui| {
                        for (group_title, items) in &groups {
                            ui.column().w_fill().gap(4).children(|ui| {
                                ui.text(*group_title)
                                    .font_semibold()
                                    .text_size(11)
                                    .text_color(palette.muted);
                                ui.row().w_fill().flex_wrap().gap(5).children(|ui| {
                                    for &(token, label_zh, label_en) in items {
                                        let selected = current == token.to_ascii_uppercase();
                                        let label = if en { label_en } else { label_zh };
                                        let btn = if selected {
                                            ui.button(label).primary().small()
                                        } else {
                                            ui.button(label).outline().small()
                                        };
                                        if btn.clicked() {
                                            picked = Some(token);
                                        }
                                    }
                                });
                            });
                        }
                    });
                }
            });
        ui.row().w_fill().gap(8).justify_end().children(|ui| {
            if !app.editor_state.key_input.is_empty()
                && ui
                    .button(i18n::t("清除主键", "Clear key"))
                    .outline()
                    .clicked()
            {
                clear_key = true;
            }
            ui.column().min_w(72).children(|ui| {
                if ui
                    .button(i18n::t("取消", "Cancel"))
                    .outline()
                    .w_fill()
                    .clicked()
                {
                    close = true;
                }
            });
        });
    });

    if let Some(token) = picked {
        app.editor_state.key_input = token.to_string();
        app.editor_state.error.clear();
        app.editor_state.key_picker_filter.clear();
        app.editor_state.key_picker_open = false;
    } else if clear_key {
        app.editor_state.key_input.clear();
        app.editor_state.error.clear();
        app.editor_state.key_picker_filter.clear();
        app.editor_state.key_picker_open = false;
    } else if close || backdrop {
        app.editor_state.key_picker_open = false;
    }
}

#[inline(never)]
fn render_app_picker_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let mut close = false;
    let mut confirm: Option<(String, String)> = None;
    let mut select_row: Option<(String, String)> = None;

    let backdrop = render_scrim_modal(ui, palette, 12.0, false, progress, |ui| {
        if modal_header(
            ui,
            palette,
            i18n::t("选择已安装应用", "Choose installed app"),
        ) {
            close = true;
        }
        let filter_resp = ui
            .text_input(&mut app.editor_state.picker_filter)
            .placeholder(i18n::t("按名称或应用标识筛选", "Filter by name or AUMID"))
            .icon(IconName::Search)
            .clearable()
            .w_fill()
            .response();
        if std::mem::take(&mut app.editor_state.focus_picker_filter_next) {
            ui.focus(&filter_resp);
        }

        let loading = app.editor_state.picker_loading;
        let filtered: Vec<(String, String)> = filter_installed_apps(
            &app.editor_state.installed_apps,
            &app.editor_state.picker_filter,
        )
        .into_iter()
        .cloned()
        .collect();
        let selected_aumid = app.editor_state.picker_selected_aumid.clone();

        ui.column()
            .fill()
            .bg(palette.navigation)
            .border(palette.hairline, palette.subtle_stroke)
            .rounded(palette.radius_md)
            .p(4)
            .overflow_hidden()
            .children(|ui| {
                if loading {
                    ui.column().fill().center().gap(8).children(|ui| {
                        ui.spinner();
                        ui.text(i18n::t("正在读取已安装应用…", "Loading installed apps…"))
                            .text_size(12)
                            .text_color(palette.muted);
                    });
                } else if filtered.is_empty() {
                    ui.column().fill().center().p(16).children(|ui| {
                        ui.text(i18n::t(
                            "没有找到匹配的已安装应用",
                            "No matching installed apps found",
                        ))
                        .text_size(12)
                        .text_color(palette.muted);
                    });
                } else {
                    ui.list(filtered.len())
                        .fill()
                        .row_height(44)
                        .scrollbar_gutter()
                        .show(|ui, idx| {
                            let (aumid, name) = &filtered[idx];
                            let is_selected = *aumid == selected_aumid;
                            let (_, resp) = ui
                                .column()
                                .w_fill()
                                .h(42)
                                .px(8)
                                .py(4)
                                .gap(1)
                                .justify_center()
                                .bg(if is_selected {
                                    palette.selection
                                } else {
                                    transparent()
                                })
                                .rounded(palette.radius_md)
                                .hover(|s| if is_selected { s } else { s.bg(palette.hover) })
                                .children_with_response(|ui| {
                                    ui.text(name)
                                        .font_medium()
                                        .text_size(12)
                                        .text_color(palette.foreground)
                                        .w_fill()
                                        .truncate();
                                    ui.text(aumid)
                                        .text_size(11)
                                        .text_color(palette.muted)
                                        .w_fill()
                                        .truncate();
                                });
                            if resp.hovered() {
                                ui.set_cursor(CursorIcon::Pointer);
                                ui.tooltip(&resp, aumid);
                            }
                            if resp.double_clicked() {
                                confirm = Some((aumid.clone(), name.clone()));
                            } else if resp.clicked() {
                                select_row = Some((aumid.clone(), name.clone()));
                            }
                        });
                }
            });

        let can_select = !app.editor_state.picker_selected_aumid.is_empty();
        ui.row()
            .w_fill()
            .gap(8)
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.text(if i18n::is_en() {
                    format!("{} app(s)", filtered.len())
                } else {
                    format!("共 {} 项", filtered.len())
                })
                .text_size(11)
                .text_color(palette.muted);
                ui.row().gap(8).children(|ui| {
                    ui.column().min_w(72).children(|ui| {
                        if ui
                            .button(i18n::t("取消", "Cancel"))
                            .outline()
                            .w_fill()
                            .clicked()
                        {
                            close = true;
                        }
                    });
                    ui.column().min_w(72).children(|ui| {
                        if ui
                            .button(i18n::t("选择", "Select"))
                            .primary()
                            .w_fill()
                            .disabled(!can_select)
                            .clicked()
                        {
                            confirm = Some((
                                app.editor_state.picker_selected_aumid.clone(),
                                app.editor_state.picker_selected_name.clone(),
                            ));
                        }
                    });
                });
            });
    });

    if let Some((aumid, name)) = confirm {
        confirm_app_picker(app, aumid, name);
    } else if let Some((aumid, name)) = select_row {
        app.editor_state.picker_selected_aumid = aumid;
        app.editor_state.picker_selected_name = name;
    } else if close || backdrop {
        close_app_picker(app);
    }
}

#[inline(never)]
fn render_pe_icon_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let target_pe = resolve_target_pe_path(
        app.editor_state.kind,
        &app.editor_state.target,
        &app.data_dir,
    );
    let preview_edge = icons::target_physical_edge(32, ui.scale_factor()).clamp(32, 64);
    let outcome = render_pe_icon_modal_ui(
        &mut app.editor_state,
        ui,
        palette,
        target_pe.is_some(),
        progress,
    );

    if let Some(idx) = outcome.select_index {
        app.editor_state.icon_picker_selected = idx;
    }
    if let Some(idx) = outcome.apply_index {
        apply_pe_icon(app, idx);
    } else if let Some(action) = outcome.source_action {
        match action {
            0 => start_browse_pe_source(app, preview_edge),
            1 => {
                if let Some(path) = target_pe {
                    load_pe_icons(app, path, preview_edge, false);
                }
            }
            2 => load_pe_icons(app, system_icon_dll("shell32.dll"), preview_edge, false),
            3 => load_pe_icons(app, system_icon_dll("imageres.dll"), preview_edge, false),
            _ => {}
        }
    } else if outcome.close {
        close_icon_picker(app);
    }
}

pub(super) struct PeIconModalOutcome {
    pub close: bool,
    pub source_action: Option<i32>,
    pub select_index: Option<i32>,
    pub apply_index: Option<i32>,
}

#[inline(never)]
pub(super) fn render_pe_icon_modal_ui(
    state: &mut super::EditorState,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    has_target_pe: bool,
    progress: f32,
) -> PeIconModalOutcome {
    let loading = state.icon_picker_loading;
    let selected = state.icon_picker_selected;
    let source_text = state
        .icon_picker_source
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let error_text = state.icon_picker_error.clone();
    let item_count = state.icon_picker_items.len();

    let mut close = false;
    let mut source_action: Option<i32> = None;
    let mut select_index: Option<i32> = None;
    let mut apply_index: Option<i32> = None;

    let backdrop = render_scrim_modal(ui, palette, 12.0, false, progress, |ui| {
        if modal_header(ui, palette, i18n::t("选择图标资源", "Choose icon resource")) {
            close = true;
        }
        ui.row().w_fill().gap(6).children(|ui| {
            if has_target_pe
                && ui
                    .button(i18n::t("当前目标", "Target"))
                    .outline()
                    .w_fill()
                    .disabled(loading)
                    .clicked()
            {
                source_action = Some(1);
            }
            if ui
                .button("shell32")
                .outline()
                .w_fill()
                .disabled(loading)
                .clicked()
            {
                source_action = Some(2);
            }
            if ui
                .button("imageres")
                .outline()
                .w_fill()
                .disabled(loading)
                .clicked()
            {
                source_action = Some(3);
            }
            if ui
                .button(i18n::t("浏览…", "Browse…"))
                .outline()
                .w_fill()
                .disabled(loading)
                .clicked()
            {
                source_action = Some(0);
            }
        });

        if !source_text.is_empty() {
            let src_resp = ui
                .text(&source_text)
                .text_size(11)
                .text_color(palette.muted)
                .w_fill()
                .truncate()
                .response();
            if src_resp.hovered() {
                ui.tooltip(&src_resp, &source_text);
            }
        }

        if item_count > 0 && !error_text.is_empty() {
            ui_helpers::callout_box(ui, palette, &error_text, 12.0, false, palette.danger, true);
        }

        ui.column()
            .fill()
            .bg(palette.navigation)
            .border(palette.hairline, palette.subtle_stroke)
            .rounded(palette.radius_md)
            .p(4)
            .overflow_hidden()
            .children(|ui| {
                if loading {
                    ui.column().fill().center().gap(8).children(|ui| {
                        ui.spinner();
                        ui.text(i18n::t("正在读取图标…", "Loading icons…"))
                            .text_size(12)
                            .text_color(palette.muted);
                    });
                } else if item_count == 0 {
                    ui.column().fill().center().p(16).children(|ui| {
                        let msg = if error_text.is_empty() {
                            i18n::t("该文件不包含可用图标", "No icons found in this file")
                        } else {
                            error_text.as_str()
                        };
                        ui.text(msg)
                            .text_size(12)
                            .text_color(if error_text.is_empty() {
                                palette.muted
                            } else {
                                palette.danger
                            });
                    });
                } else {
                    let avail = ui.available_width().max(200.0);
                    let cell = 44.0_f32;
                    let gap = 4.0_f32;
                    let cols = (((avail - 8.0 + gap) / (cell + gap)).floor() as usize).max(4);
                    let row_count = item_count.div_ceil(cols);
                    let hover_border = ui.theme().border;
                    let list_resp =
                        ui.list(row_count)
                            .fill()
                            .row_height(cell + gap)
                            .show(|ui, row_idx| {
                                let start = row_idx * cols;
                                let end = (start + cols).min(item_count);
                                ui.row()
                                    .w_fill()
                                    .h(cell + gap)
                                    .px(4)
                                    .gap(gap)
                                    .items_center()
                                    .children(|ui| {
                                        for item in &state.icon_picker_items[start..end] {
                                            let is_selected = item.index == selected;
                                            ui.column().w_fill().h(cell).center().children(|ui| {
                                                let (_, resp) =
                                                    ui.key(("pe-icon", item.index), |ui| {
                                                        ui.column()
                                                            .size(cell, cell)
                                                            .center()
                                                            .rounded(palette.radius_md)
                                                            .bg(if is_selected {
                                                                palette.selection
                                                            } else {
                                                                transparent()
                                                            })
                                                            .border(
                                                                if is_selected {
                                                                    1.5
                                                                } else {
                                                                    palette.hairline
                                                                },
                                                                if is_selected {
                                                                    palette.accent
                                                                } else {
                                                                    transparent()
                                                                },
                                                            )
                                                            .hover(|s| {
                                                                if is_selected {
                                                                    s
                                                                } else {
                                                                    s.bg(palette.hover).border(
                                                                        palette.hairline,
                                                                        hover_border,
                                                                    )
                                                                }
                                                            })
                                                            .children_with_response(|ui| {
                                                                ui.image(&item.bitmap).size(32, 32);
                                                            })
                                                    });
                                                if resp.hovered() {
                                                    ui.set_cursor(CursorIcon::Pointer);
                                                    ui.tooltip(
                                                        &resp,
                                                        format_args!("#{}", item.index),
                                                    );
                                                }
                                                if resp.double_clicked() {
                                                    select_index = Some(item.index);
                                                    apply_index = Some(item.index);
                                                } else if resp.clicked() {
                                                    select_index = Some(item.index);
                                                }
                                            });
                                        }
                                        // Pad partial final row so columns stay aligned
                                        for _ in (end - start)..cols {
                                            ui.column().w_fill().h(cell);
                                        }
                                    });
                            });
                    if std::mem::take(&mut state.icon_picker_reset_scroll) {
                        ui.set_scroll_offset(&list_resp, 0);
                    }
                }
            });

        ui.row().w_fill().gap(8).justify_end().children(|ui| {
            ui.column().min_w(72).children(|ui| {
                if ui
                    .button(i18n::t("取消", "Cancel"))
                    .outline()
                    .w_fill()
                    .clicked()
                {
                    close = true;
                }
            });
            ui.column().min_w(72).children(|ui| {
                if ui
                    .button(i18n::t("应用", "Apply"))
                    .primary()
                    .w_fill()
                    .disabled(loading || selected < 0)
                    .clicked()
                {
                    apply_index = Some(selected);
                }
            });
        });
    });

    PeIconModalOutcome {
        close: close || backdrop,
        source_action,
        select_index,
        apply_index,
    }
}
