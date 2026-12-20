//! Functional M2 MainWindow view:
//! - Dock overhang insets + collapsed edge strip
//! - Draggable custom titlebar (`begin_launcher_drag` threshold drag, search/add/pin/more/close)
//! - Inline search with `SearchIndex`, `highlight_parts`, `match_hint`, and IME composition guard
//! - Group tabs strip + category rail (and collapsible waterfall mode when rail is hidden)
//! - Clickable tile grid / list view with 1:1 physical `Bitmap` icons + tooltips
//! - Native `fluent_menu` right-click integration (titlebar, groups, categories, items, blank space)
//! - External OLE drop visual feedback + inline collection prompt + notice toast bar

use crate::icons::fallback_icon;
use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use crate::views::tools_view;
use cpui::{Align, CursorIcon, IconName, Key, Shortcut, Sizing, Ui};
use raptim_core::{
    docking::Edge,
    i18n,
    icons::target_physical_edge,
    model::{Entry, Target},
    paths, search,
    session::SearchScope,
};

/// Main launcher UI view state (owned by `views/main_view.rs`).
#[derive(Default)]
#[allow(dead_code)]
pub struct MainViewState {
    pub pinned: bool,
    pub search_open: bool,
    pub search_query: String,
    pub search_scope: SearchScope,
    pub focus_search_next: bool,
    pub composing: bool,
    pub selected_id: i64,
    pub keyboard_focus: bool,
    pub batch_mode: bool,
    pub busy: bool,
    pub more_open: bool,
    pub drop_hover: bool,
    pub external_pos: (f32, f32),
    pub external_category: i64,
    pub status: String,
    pub dock_edge: Option<Edge>,
    pub dock_overhang_dip: f32,
    pub edge_progress: f32,
    pub edge_strip_dip: f32,
    pub inline_kind: i32,
    pub inline_id: i64,
    pub inline_text: String,
    pub inline_error: String,
    pub confirm_delete: Option<(i64, String)>,
    pub confirm_action: Option<(i64, String)>,
    pub relocate_notice: Option<(i64, String, bool)>,
    pub titlebar_pressed: bool,
}

impl MainViewState {
    pub fn modal_open(&self) -> bool {
        self.confirm_delete.is_some()
            || self.confirm_action.is_some()
            || self.relocate_notice.is_some()
    }
}

fn emit(app: &CpuiApp, cmd: UiCommand) {
    app.events.send(AppEvent::UiCommand(cmd));
}

fn dock_insets(edge: Option<Edge>, overhang: f32) -> (f32, f32, f32, f32) {
    if overhang <= 0.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    match edge {
        Some(Edge::Left) => (overhang, 0.0, 0.0, 0.0),
        Some(Edge::Right) => (0.0, overhang, 0.0, 0.0),
        Some(Edge::Top) => (0.0, 0.0, overhang, 0.0),
        Some(Edge::TopLeft) => (overhang, 0.0, overhang, 0.0),
        Some(Edge::TopRight) => (0.0, overhang, overhang, 0.0),
        Some(Edge::BottomLeft) => (overhang, 0.0, 0.0, overhang),
        Some(Edge::BottomRight) => (0.0, overhang, 0.0, overhang),
        None => (0.0, 0.0, 0.0, 0.0),
    }
}

pub fn render(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let dark = ui.theme().is_dark();
    let palette = FluentPalette::for_mode(dark, ui.zoom());
    let composing = !ui.input().preedit.is_empty();
    app.main_view.composing = composing;

    handle_keyboard_shortcuts(app, ui, composing);

    let (pad_l, pad_r, pad_t, pad_b) =
        dock_insets(app.main_view.dock_edge, app.main_view.dock_overhang_dip);

    // Collapsed edge strip visual when resting at a docked edge.
    let show_edge_strip = app.main_view.dock_edge.is_some()
        && app.main_view.edge_progress >= 0.85
        && app.main_view.edge_strip_dip > 0.0;

    ui.column()
        .fill()
        .bg(if show_edge_strip {
            palette.accent
        } else {
            palette.canvas
        })
        .pl(pad_l)
        .pr(pad_r)
        .pt(pad_t)
        .pb(pad_b)
        .children(|ui| {
            if show_edge_strip {
                return;
            }
            ui.stack().fill().children(|ui| {
                ui.column()
                    .fill()
                    .bg(palette.canvas)
                    .border(palette.hairline, palette.stroke)
                    .children(|ui| {
                        render_titlebar(app, ui, &palette);
                        if app.main_view.search_open {
                            render_search_bar(app, ui, &palette);
                        }
                        if app.main_view.inline_kind != 0 {
                            render_inline_name_bar(app, ui, &palette);
                        }
                        render_group_tabs(app, ui, &palette);
                        render_body(app, ui, &palette);
                        if app.main_view.confirm_delete.is_some()
                            || app.main_view.confirm_action.is_some()
                        {
                            render_confirmation_bar(app, ui, &palette);
                        }
                        if !app.main_view.status.is_empty() {
                            render_status_bar(app, ui, &palette);
                        }
                    });

                if app.main_view.drop_hover {
                    render_drop_overlay(ui, &palette);
                }

                if app.tools_state.any_open() {
                    tools_view::render_overlays(app, ui, &palette);
                }
            });
        });
}

fn handle_keyboard_shortcuts(app: &mut CpuiApp, ui: &mut Ui<'_>, composing: bool) {
    if composing {
        return;
    }
    if ui.key_pressed(Key::Escape) {
        emit(app, UiCommand::CollapseOrHideOnEscape);
        return;
    }
    if ui.shortcut_pressed(Shortcut::command('f')) {
        if !app.main_view.search_open {
            app.main_view.search_open = true;
            app.main_view.focus_search_next = true;
            app.refresh_search_results();
        } else {
            app.main_view.focus_search_next = true;
        }
        return;
    }
    if ui.shortcut_pressed(Shortcut::command('n')) && app.main_view.inline_kind == 0 {
        emit(app, UiCommand::OpenEditor(0));
        return;
    }
    if ui.shortcut_pressed(Shortcut::command(',')) && app.main_view.inline_kind == 0 {
        emit(app, UiCommand::OpenSettings(None));
        return;
    }
    if ui.shortcut_pressed(Shortcut::command('=')) || ui.shortcut_pressed(Shortcut::command('+')) {
        emit(app, UiCommand::StepUiScale(1));
        return;
    }
    if ui.shortcut_pressed(Shortcut::command('-')) {
        emit(app, UiCommand::StepUiScale(-1));
        return;
    }
    if ui.shortcut_pressed(Shortcut::command('0')) {
        emit(app, UiCommand::StepUiScale(0));
        return;
    }

    // Type-to-search when browsing without an active text input.
    if app.settings.type_to_search
        && !app.main_view.search_open
        && app.main_view.inline_kind == 0
        && !app.main_view.modal_open()
        && !app.tools_state.any_open()
        && !ui.input().command
        && !ui.input().text.is_empty()
    {
        let typed = ui.input().text.trim();
        if !typed.is_empty() && !typed.chars().any(char::is_control) {
            app.main_view.search_open = true;
            app.main_view.search_query = typed.to_string();
            app.main_view.focus_search_next = true;
            app.refresh_search_results();
        }
    }

    // Search list Up/Down/Enter navigation.
    if app.main_view.search_open && !app.search_results.is_empty() {
        let len = app.search_results.len();
        let cur = app
            .search_results
            .iter()
            .position(|&id| id == app.main_view.selected_id);
        if ui.key_pressed(Key::Down) {
            let next = cur.map_or(0, |i| (i + 1).min(len - 1));
            app.main_view.selected_id = app.search_results[next];
        } else if ui.key_pressed(Key::Up) {
            let next = cur.map_or(len - 1, |i| i.saturating_sub(1));
            app.main_view.selected_id = app.search_results[next];
        } else if ui.key_pressed(Key::Enter) && app.main_view.selected_id != 0 {
            emit(
                app,
                UiCommand::LaunchEntry {
                    id: app.main_view.selected_id,
                    elevated: ui.input().shift,
                    confirmed: false,
                },
            );
        }
    }
}

fn render_titlebar(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    ui.column().w_fill().children(|ui| {
        ui.row()
            .w_fill()
            .h(36)
            .pl(12)
            .pr(6)
            .gap(2)
            .items_center()
            .bg(palette.canvas)
            .children(|ui| {
                // Draggable caption area: uses Raptim's threshold-based native `begin_launcher_drag`
                // so a simple titlebar click never detaches a docked window or enters Aero Snap.
                let (_, drag_resp) = ui
                    .row()
                    .w(Sizing::FILL)
                    .h(28)
                    .items_center()
                    .children_with_response(|ui| {
                        ui.text("Raptim")
                            .font_semibold()
                            .text_size(13)
                            .text_color(palette.foreground)
                            .truncate();
                    });
                if drag_resp.pressed() && !app.main_view.titlebar_pressed {
                    app.main_view.titlebar_pressed = true;
                    emit(app, UiCommand::StartTitleDrag);
                } else if !drag_resp.pressed() {
                    app.main_view.titlebar_pressed = false;
                }
                if drag_resp.secondary_clicked() {
                    emit(app, UiCommand::OpenNativeMenu { kind: 0, id: 0 });
                }

                // Search button
                let search_tip = i18n::t("搜索 (Ctrl+F)", "Search (Ctrl+F)");
                let search_btn = ui
                    .button(search_tip)
                    .icon(IconName::Search)
                    .icon_only()
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .tooltip(search_tip);
                if search_btn.clicked() {
                    emit(app, UiCommand::ToggleSearch);
                }

                // Add item button
                let add_tip = i18n::t("添加项目 (Ctrl+N)", "Add Item (Ctrl+N)");
                let add_btn = ui
                    .button(add_tip)
                    .icon(IconName::Plus)
                    .icon_only()
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .tooltip(add_tip);
                if add_btn.clicked() {
                    emit(app, UiCommand::OpenEditor(0));
                }

                // Pin button
                let pin_tip = if app.main_view.pinned {
                    i18n::t("取消临时置顶", "Unpin Window")
                } else {
                    i18n::t("临时置顶（暂停自动隐藏）", "Pin Window (Pause Auto-Hide)")
                };
                let pin_icon = if app.main_view.pinned {
                    IconName::Pin
                } else {
                    IconName::PinOff
                };
                let pin_btn = ui
                    .button(pin_tip)
                    .icon(pin_icon)
                    .icon_only()
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .tooltip(pin_tip);
                if pin_btn.clicked() {
                    emit(app, UiCommand::TogglePin);
                }

                // More menu button -> native Win32 Fluent context menu (kind = 0)
                let more_tip = i18n::t("更多", "More");
                let more_btn = ui
                    .button(more_tip)
                    .icon(IconName::More)
                    .icon_only()
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .tooltip(more_tip);
                if more_btn.clicked() {
                    emit(app, UiCommand::OpenNativeMenu { kind: 0, id: 0 });
                }

                // Close (hide to tray) button
                let close_tip = i18n::t("隐藏到托盘", "Hide to Tray");
                let close_btn = ui
                    .button(close_tip)
                    .icon(IconName::Close)
                    .icon_only()
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .tooltip(close_tip);
                if close_btn.clicked() {
                    emit(app, UiCommand::RequestHideMain);
                }
            });

        ui.row().w_fill().h(palette.hairline).bg(palette.stroke);
    });
}

fn render_search_bar(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let mut query_changed = false;
    let mut submitted = false;
    let mut next_scope = None;

    ui.row()
        .w_fill()
        .px(8)
        .py(6)
        .gap(6)
        .items_center()
        .bg(palette.navigation)
        .children(|ui| {
            let placeholder = i18n::t("搜索名称、拼音或别名…", "Search name, pinyin or alias…");
            let input_resp = ui
                .text_input(&mut app.main_view.search_query)
                .placeholder(placeholder)
                .small()
                .clearable()
                .w_fill()
                .response();

            if std::mem::take(&mut app.main_view.focus_search_next) {
                ui.focus(&input_resp);
            }
            if input_resp.changed() {
                query_changed = true;
            }
            if input_resp.submitted() && !app.main_view.composing {
                submitted = true;
            }

            // Compact scope cycle chip: All -> Group -> Category
            let scope_label = match app.main_view.search_scope {
                SearchScope::All => i18n::t("全部", "All"),
                SearchScope::Group => i18n::t("分组", "Group"),
                SearchScope::Category => i18n::t("分类", "Category"),
            };
            if ui
                .button(scope_label)
                .outline()
                .small()
                .tooltip(i18n::t("切换搜索范围", "Switch Search Scope"))
                .clicked()
            {
                next_scope = Some(match app.main_view.search_scope {
                    SearchScope::All => SearchScope::Group,
                    SearchScope::Group if !app.settings.hide_category_rail => SearchScope::Category,
                    _ => SearchScope::All,
                });
            }

            let close_tip = i18n::t("关闭搜索", "Close Search");
            if ui
                .button(close_tip)
                .icon(IconName::Close)
                .icon_only()
                .ghost()
                .small()
                .tooltip(close_tip)
                .clicked()
            {
                emit(app, UiCommand::CloseSearch);
            }
        });

    ui.row()
        .w_fill()
        .h(palette.hairline)
        .bg(palette.subtle_stroke);

    if let Some(scope) = next_scope {
        emit(app, UiCommand::SetSearchScope(scope));
    } else if query_changed {
        app.refresh_search_results();
    }
    if submitted {
        let launch_id = if app.main_view.selected_id != 0 {
            app.main_view.selected_id
        } else {
            app.search_results.first().copied().unwrap_or(0)
        };
        if launch_id != 0 {
            emit(
                app,
                UiCommand::LaunchEntry {
                    id: launch_id,
                    elevated: false,
                    confirmed: false,
                },
            );
        }
    }
}

fn render_inline_name_bar(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let title = match app.main_view.inline_kind {
        1 => i18n::t("重命名", "Rename"),
        3 => i18n::t("新建分组", "New Group"),
        _ => i18n::t("新建子分类", "New Category"),
    };
    ui.column()
        .w_fill()
        .px(10)
        .py(6)
        .gap(4)
        .bg(palette.surface)
        .children(|ui| {
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                ui.text(title)
                    .text_size(12)
                    .font_semibold()
                    .text_color(palette.muted);
                let resp = ui
                    .text_input(&mut app.main_view.inline_text)
                    .small()
                    .autofocus()
                    .w_fill()
                    .response();
                if resp.submitted() && !app.main_view.composing {
                    emit(app, UiCommand::CommitInlineName);
                }
                if ui.button(i18n::t("确定", "OK")).primary().small().clicked() {
                    emit(app, UiCommand::CommitInlineName);
                }
                if ui
                    .button(i18n::t("取消", "Cancel"))
                    .ghost()
                    .small()
                    .clicked()
                {
                    emit(app, UiCommand::CancelInlineName);
                }
            });
            if !app.main_view.inline_error.is_empty() {
                ui.text(&app.main_view.inline_error)
                    .text_size(12)
                    .text_color(palette.danger);
            }
        });
    ui.row()
        .w_fill()
        .h(palette.hairline)
        .bg(palette.subtle_stroke);
}

fn render_group_tabs(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let groups: Vec<(i64, &str)> = app
        .collections
        .iter()
        .filter(|c| c.parent_id.is_none())
        .map(|c| (c.id, c.name.as_str()))
        .collect();

    ui.column().w_fill().children(|ui| {
        ui.scroll()
            .flex_row()
            .w_fill()
            .h(34)
            .px(6)
            .gap(4)
            .items_center()
            .bg(palette.navigation)
            .children(|ui| {
                for (id, name) in groups {
                    let active = id == app.group;
                    ui.key(("group", id), |ui| {
                        let (_, resp) = ui
                            .column()
                            .px(10)
                            .py(4)
                            .rounded(palette.radius_sm)
                            .bg(if active {
                                palette.elevated
                            } else {
                                cpui::Color::hex(0x000000).alpha(0.0)
                            })
                            .hover(|s| if active { s } else { s.bg(palette.hover) })
                            .active(|s| s.bg(palette.active))
                            .children_with_response(|ui| {
                                ui.text(name)
                                    .text_size(12)
                                    .text_color(if active {
                                        palette.accent
                                    } else {
                                        palette.foreground
                                    })
                                    .font_weight(if active {
                                        cpui::FontWeight::SEMIBOLD
                                    } else {
                                        cpui::FontWeight::NORMAL
                                    })
                                    .truncate();
                            });
                        if resp.hovered() {
                            ui.set_cursor(CursorIcon::Pointer);
                        }
                        if resp.clicked() && !active {
                            emit(app, UiCommand::SelectGroup(id));
                        }
                        if resp.secondary_clicked() {
                            emit(app, UiCommand::OpenNativeMenu { kind: 2, id });
                        }
                    });
                }
            });
        ui.row()
            .w_fill()
            .h(palette.hairline)
            .bg(palette.subtle_stroke);
    });
}

fn render_body(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    ui.row().fill().children(|ui| {
        if !app.settings.hide_category_rail {
            render_category_rail(app, ui, palette);
            ui.column()
                .w(palette.hairline)
                .h_fill()
                .bg(palette.subtle_stroke);
        }

        if app.main_view.search_open {
            render_search_results(app, ui, palette);
        } else {
            render_entry_area(app, ui, palette);
        }
    });
}

fn render_category_rail(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let categories: Vec<(i64, &str, bool)> = app
        .collections
        .iter()
        .filter(|c| c.parent_id == Some(app.group))
        .map(|c| (c.id, c.name.as_str(), app.settings.is_linked_category(c.id)))
        .collect();

    ui.scroll()
        .w(88)
        .h_fill()
        .p(4)
        .gap(2)
        .bg(palette.navigation)
        .children(|ui| {
            for (id, name, linked) in categories {
                let active = id == app.collection;
                ui.key(("cat", id), |ui| {
                    let (_, resp) = ui
                        .row()
                        .w_fill()
                        .px(8)
                        .py(6)
                        .gap(4)
                        .items_center()
                        .rounded(palette.radius_sm)
                        .bg(if active {
                            palette.selection
                        } else {
                            cpui::Color::hex(0x000000).alpha(0.0)
                        })
                        .hover(|s| if active { s } else { s.bg(palette.hover) })
                        .active(|s| s.bg(palette.active))
                        .children_with_response(|ui| {
                            if linked {
                                ui.icon(IconName::Link).size(11).text_color(if active {
                                    palette.accent
                                } else {
                                    palette.muted
                                });
                            }
                            ui.text(name)
                                .text_size(12)
                                .w_fill()
                                .text_color(if active {
                                    palette.accent
                                } else {
                                    palette.foreground
                                })
                                .font_weight(if active {
                                    cpui::FontWeight::SEMIBOLD
                                } else {
                                    cpui::FontWeight::NORMAL
                                })
                                .truncate();
                        });
                    if resp.hovered() {
                        ui.set_cursor(CursorIcon::Pointer);
                    }
                    if resp.clicked() && !active {
                        emit(app, UiCommand::SelectCategory(id));
                    }
                    if resp.secondary_clicked() {
                        emit(app, UiCommand::OpenNativeMenu { kind: 3, id });
                    }
                });
            }
        });
}

fn render_search_results(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let query = app.main_view.search_query.trim();
    let scale = ui.scale_factor().max(0.5);
    let edge = target_physical_edge(24, scale);

    ui.scroll()
        .fill()
        .p(8)
        .gap(4)
        .bg(palette.canvas)
        .children(|ui| {
            if query.is_empty() && !app.search_results.is_empty() {
                ui.row()
                    .w_fill()
                    .px(4)
                    .pb(2)
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text(i18n::t("最近启动", "Recent"))
                            .text_size(12)
                            .font_semibold()
                            .text_color(palette.muted);
                        if ui
                            .button(i18n::t("清空", "Clear"))
                            .ghost()
                            .small()
                            .clicked()
                        {
                            emit(app, UiCommand::ClearRecent);
                        }
                    });
            }

            if app.search_results.is_empty() {
                let empty_msg = if query.is_empty() {
                    i18n::t(
                        "输入名称、拼音首字母或别名进行搜索",
                        "Type a name, pinyin or alias to search",
                    )
                } else {
                    i18n::t("没有匹配的项目", "No matching items")
                };
                ui.column().fill().center().p(16).children(|ui| {
                    ui.text(empty_msg)
                        .text_size(12)
                        .text_color(palette.muted)
                        .text_align(Align::Center);
                });
                return;
            }

            for &id in &app.search_results {
                let Some(entry) = app
                    .icon_index
                    .get(&id)
                    .and_then(|slot| app.entries.get(slot.index))
                else {
                    continue;
                };
                let selected = app.main_view.selected_id == id;
                let col_name = app.collection_name(entry.collection_id);
                let hint = search::match_hint(entry, query);
                let detail = match hint {
                    Some(h) => format!("{h} · {col_name}"),
                    None => col_name.to_string(),
                };
                ui.key(("sr", id), |ui| {
                    let (_, resp) = ui
                        .row()
                        .w_fill()
                        .px(8)
                        .py(6)
                        .gap(8)
                        .items_center()
                        .rounded(palette.radius_md)
                        .bg(if selected {
                            palette.selection
                        } else {
                            cpui::Color::hex(0x000000).alpha(0.0)
                        })
                        .hover(|s| if selected { s } else { s.bg(palette.hover) })
                        .active(|s| s.bg(palette.active))
                        .children_with_response(|ui| {
                            render_entry_icon(app, ui, entry, 24.0, edge, palette);
                            ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                                render_highlighted_name(ui, &entry.name, query, palette);
                                ui.text(&detail)
                                    .text_size(12)
                                    .text_color(palette.muted)
                                    .truncate();
                            });
                        });
                    attach_entry_tooltip(app, ui, &resp, entry);
                    if resp.hovered() {
                        ui.set_cursor(CursorIcon::Pointer);
                    }
                    if resp.clicked() {
                        emit(
                            app,
                            UiCommand::LaunchEntry {
                                id,
                                elevated: false,
                                confirmed: false,
                            },
                        );
                    }
                    if resp.secondary_clicked() {
                        emit(app, UiCommand::OpenNativeMenu { kind: 1, id });
                    }
                });
            }
        });
}

fn render_highlighted_name(ui: &mut Ui<'_>, name: &str, query: &str, palette: &FluentPalette) {
    if let Some((before, hit, after)) = search::highlight_parts(name, query) {
        ui.row().w_fill().gap(0).items_center().children(|ui| {
            if !before.is_empty() {
                ui.text(before)
                    .text_size(13)
                    .text_color(palette.foreground)
                    .truncate();
            }
            ui.text(hit)
                .text_size(13)
                .font_semibold()
                .text_color(palette.accent)
                .truncate();
            if !after.is_empty() {
                ui.text(after)
                    .text_size(13)
                    .text_color(palette.foreground)
                    .truncate();
            }
        });
    } else {
        ui.text(name)
            .text_size(13)
            .text_color(palette.foreground)
            .truncate();
    }
}

fn render_entry_area(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let scale = ui.scale_factor().max(0.5);
    let icon_logical = app.grid_icon_logical_px();
    let edge = target_physical_edge(icon_logical, scale);

    let (_, area_resp) = ui
        .scroll()
        .fill()
        .p(8)
        .gap(8)
        .bg(palette.canvas)
        .children_with_response(|ui| {
            if app.settings.hide_category_rail {
                let cats: Vec<(i64, &str)> = app
                    .collections
                    .iter()
                    .filter(|c| c.parent_id == Some(app.group))
                    .map(|c| (c.id, c.name.as_str()))
                    .collect();
                let show_headers = cats.len() > 1;
                for (cat_id, cat_name) in cats {
                    let entries: Vec<&Entry> = app
                        .entries
                        .iter()
                        .filter(|e| e.collection_id == cat_id)
                        .collect();
                    let collapsed = show_headers && app.browsing.collapsed.contains(&cat_id);
                    if show_headers {
                        ui.key(("sec", cat_id), |ui| {
                            let (_, hdr) = ui
                                .row()
                                .w_fill()
                                .px(6)
                                .py(4)
                                .gap(6)
                                .items_center()
                                .rounded(palette.radius_sm)
                                .hover(|s| s.bg(palette.hover))
                                .children_with_response(|ui| {
                                    ui.icon(if collapsed {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .size(12)
                                    .text_color(palette.muted);
                                    ui.text(cat_name)
                                        .text_size(12)
                                        .font_semibold()
                                        .text_color(palette.muted);
                                    ui.text(format!("({})", entries.len()))
                                        .text_size(12)
                                        .text_color(palette.muted);
                                });
                            if hdr.clicked() {
                                emit(app, UiCommand::ToggleWaterfallFold(cat_id));
                            }
                            if hdr.secondary_clicked() {
                                emit(
                                    app,
                                    UiCommand::OpenNativeMenu {
                                        kind: 3,
                                        id: cat_id,
                                    },
                                );
                            }
                        });
                    }
                    if !collapsed {
                        render_entry_collection(
                            app,
                            ui,
                            &entries,
                            icon_logical as f32,
                            edge,
                            palette,
                        );
                    }
                }
            } else {
                let entries: Vec<&Entry> = app
                    .entries
                    .iter()
                    .filter(|e| e.collection_id == app.collection)
                    .collect();
                if entries.is_empty() {
                    let empty = if app.settings.is_linked_category(app.collection) {
                        i18n::t("关联文件夹暂无可显示项目", "Linked folder has no items")
                    } else {
                        i18n::t(
                            "暂无项目 — 拖入文件、网址，或点击右上角 + 添加",
                            "No items — drop files/URLs here or click + above",
                        )
                    };
                    let (_, empty_resp) =
                        ui.column()
                            .fill()
                            .center()
                            .p(24)
                            .children_with_response(|ui| {
                                ui.text(empty)
                                    .text_size(12)
                                    .text_color(palette.muted)
                                    .text_align(Align::Center);
                            });
                    if empty_resp.secondary_clicked() {
                        emit(
                            app,
                            UiCommand::OpenNativeMenu {
                                kind: 4,
                                id: app.collection,
                            },
                        );
                    }
                } else {
                    render_entry_collection(app, ui, &entries, icon_logical as f32, edge, palette);
                }
            }
        });

    if area_resp.secondary_clicked() {
        emit(
            app,
            UiCommand::OpenNativeMenu {
                kind: 4,
                id: app.collection,
            },
        );
    }
}

fn render_entry_collection(
    app: &CpuiApp,
    ui: &mut Ui<'_>,
    entries: &[&Entry],
    icon_px: f32,
    edge: u32,
    palette: &FluentPalette,
) {
    if app.settings.list_view {
        ui.column().w_fill().gap(2).children(|ui| {
            for entry in entries {
                render_list_row(app, ui, entry, icon_px, edge, palette);
            }
        });
    } else {
        let tile_min_w = match app.settings.icon_size {
            0 => 64.0,
            1 => 76.0,
            _ => 92.0,
        };
        ui.grid(tile_min_w).w_fill().gap(6).children(|ui| {
            for entry in entries {
                render_grid_tile(app, ui, entry, icon_px, edge, palette);
            }
        });
    }
}

fn render_grid_tile(
    app: &CpuiApp,
    ui: &mut Ui<'_>,
    entry: &Entry,
    icon_px: f32,
    edge: u32,
    palette: &FluentPalette,
) {
    let selected = app.main_view.selected_id == entry.id;
    let tile_h = if app.settings.show_icon_labels {
        match app.settings.icon_size {
            0 => 74.0,
            1 => 86.0,
            _ => 100.0,
        }
    } else {
        match app.settings.icon_size {
            0 => 44.0,
            1 => 54.0,
            _ => 66.0,
        }
    };

    ui.key(("tile", entry.id), |ui| {
        let (_, resp) = ui
            .column()
            .w_fill()
            .h(tile_h)
            .p(6)
            .gap(4)
            .items_center()
            .justify_center()
            .rounded(palette.radius_md)
            .bg(if selected {
                palette.selection
            } else {
                cpui::Color::hex(0x000000).alpha(0.0)
            })
            .hover(|s| if selected { s } else { s.bg(palette.hover) })
            .active(|s| s.bg(palette.active))
            .children_with_response(|ui| {
                render_entry_icon(app, ui, entry, icon_px, edge, palette);
                if app.settings.show_icon_labels {
                    ui.text(&entry.name)
                        .text_size(12)
                        .text_color(palette.foreground)
                        .text_align(Align::Center)
                        .line_clamp(2)
                        .w_fill();
                }
            });
        attach_entry_tooltip(app, ui, &resp, entry);
        handle_entry_clicks(app, ui, &resp, entry.id);
    });
}

fn render_list_row(
    app: &CpuiApp,
    ui: &mut Ui<'_>,
    entry: &Entry,
    icon_px: f32,
    edge: u32,
    palette: &FluentPalette,
) {
    let selected = app.main_view.selected_id == entry.id;
    let compact = app.settings.compact_list;
    ui.key(("row", entry.id), |ui| {
        let (_, resp) = ui
            .row()
            .w_fill()
            .h(if compact { 30.0 } else { 46.0 })
            .px(8)
            .gap(8)
            .items_center()
            .rounded(palette.radius_md)
            .bg(if selected {
                palette.selection
            } else {
                cpui::Color::hex(0x000000).alpha(0.0)
            })
            .hover(|s| if selected { s } else { s.bg(palette.hover) })
            .active(|s| s.bg(palette.active))
            .children_with_response(|ui| {
                render_entry_icon(app, ui, entry, icon_px, edge, palette);
                if compact {
                    ui.text(&entry.name)
                        .text_size(13)
                        .text_color(palette.foreground)
                        .w_fill()
                        .truncate();
                } else {
                    ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                        ui.text(&entry.name)
                            .text_size(13)
                            .text_color(palette.foreground)
                            .truncate();
                        let detail = entry.list_detail();
                        if !detail.is_empty() {
                            ui.text(detail.as_ref())
                                .text_size(12)
                                .text_color(palette.muted)
                                .truncate();
                        }
                    });
                }
            });
        attach_entry_tooltip(app, ui, &resp, entry);
        handle_entry_clicks(app, ui, &resp, entry.id);
    });
}

fn render_entry_icon(
    app: &CpuiApp,
    ui: &mut Ui<'_>,
    entry: &Entry,
    icon_px: f32,
    edge: u32,
    palette: &FluentPalette,
) {
    if let Some(bitmap) = app.icon_store.get_bitmap(entry.id, edge) {
        ui.image(&bitmap).size(icon_px, icon_px);
    } else if let Target::SystemAction { action } = entry.target {
        let bitmap = app.icon_store.get_system_action_bitmap(action, edge);
        ui.image(&bitmap).size(icon_px, icon_px);
    } else {
        ui.row()
            .size(icon_px, icon_px)
            .center()
            .rounded(palette.radius_sm)
            .bg(palette.surface)
            .children(|ui| {
                ui.icon(fallback_icon(&entry.target))
                    .size((icon_px * 0.62).max(14.0))
                    .text_color(palette.accent);
            });
    }
}

fn attach_entry_tooltip(app: &CpuiApp, ui: &mut Ui<'_>, resp: &cpui::Response, entry: &Entry) {
    if !resp.hovered() {
        return;
    }
    let path_str = paths::display_target(&entry.target, &app.data_dir);
    if entry.notes.is_empty() {
        ui.tooltip(resp, format!("{}\n{}", entry.name, path_str));
    } else {
        ui.tooltip(
            resp,
            format!("{}\n{}\n{}", entry.name, path_str, entry.notes),
        );
    }
}

fn handle_entry_clicks(app: &CpuiApp, ui: &mut Ui<'_>, resp: &cpui::Response, id: i64) {
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    let trigger = if app.settings.double_click {
        resp.double_clicked()
    } else {
        resp.clicked()
    };
    if trigger {
        emit(
            app,
            UiCommand::LaunchEntry {
                id,
                elevated: false,
                confirmed: false,
            },
        );
    }
    if resp.secondary_clicked() {
        emit(app, UiCommand::OpenNativeMenu { kind: 1, id });
    }
    if resp.middle_clicked() && app.settings.middle_reveal {
        emit(app, UiCommand::ItemAction { id, action: 0 });
    }
}

fn render_confirmation_bar(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    ui.row()
        .w_fill()
        .h(palette.hairline)
        .bg(palette.subtle_stroke);
    if let Some((id, name)) = &app.main_view.confirm_delete {
        let msg = if i18n::is_en() {
            format!("Delete \"{name}\"?")
        } else {
            format!("确定删除“{name}”？")
        };
        ui.row()
            .w_fill()
            .px(10)
            .py(6)
            .gap(6)
            .items_center()
            .bg(palette.elevated)
            .children(|ui| {
                ui.text(&msg)
                    .text_size(12)
                    .w_fill()
                    .text_color(palette.foreground)
                    .truncate();
                if ui
                    .button(i18n::t("删除", "Delete"))
                    .danger()
                    .small()
                    .clicked()
                {
                    emit(app, UiCommand::RemoveEntry(*id));
                }
                if ui
                    .button(i18n::t("取消", "Cancel"))
                    .ghost()
                    .small()
                    .clicked()
                {
                    emit(app, UiCommand::CancelDeleteEntry);
                }
            });
    } else if let Some((_, label)) = &app.main_view.confirm_action {
        let msg = if i18n::is_en() {
            format!("Confirm action: {label}?")
        } else {
            format!("确认执行系统动作：{label}？")
        };
        ui.row()
            .w_fill()
            .px(10)
            .py(6)
            .gap(6)
            .items_center()
            .bg(palette.elevated)
            .children(|ui| {
                ui.text(&msg)
                    .text_size(12)
                    .w_fill()
                    .text_color(palette.danger)
                    .truncate();
                if ui.button(i18n::t("执行", "Run")).danger().small().clicked() {
                    emit(app, UiCommand::ConfirmDestructiveAction);
                }
                if ui
                    .button(i18n::t("取消", "Cancel"))
                    .ghost()
                    .small()
                    .clicked()
                {
                    emit(app, UiCommand::CancelDestructiveAction);
                }
            });
    }
}

fn render_status_bar(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    ui.row()
        .w_fill()
        .h(palette.hairline)
        .bg(palette.subtle_stroke);
    ui.row()
        .w_fill()
        .px(10)
        .py(5)
        .gap(6)
        .items_center()
        .bg(palette.elevated)
        .children(|ui| {
            ui.icon(IconName::Info).size(13).text_color(palette.accent);
            ui.text(&app.main_view.status)
                .text_size(12)
                .w_fill()
                .text_color(palette.foreground)
                .truncate();
            let dismiss = i18n::t("关闭提示", "Dismiss");
            if ui
                .button(dismiss)
                .icon(IconName::Close)
                .icon_only()
                .ghost()
                .small()
                .tooltip(dismiss)
                .clicked()
            {
                emit(app, UiCommand::DismissStatus);
            }
        });
}

fn render_drop_overlay(ui: &mut Ui<'_>, palette: &FluentPalette) {
    ui.column()
        .fill()
        .p(12)
        .center()
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .px(20)
                .py(14)
                .gap(6)
                .items_center()
                .bg(palette.elevated)
                .border(1.5, palette.accent)
                .border_dashed()
                .rounded(palette.radius_lg)
                .children(|ui| {
                    ui.icon(IconName::PlusCircle)
                        .size(24)
                        .text_color(palette.accent);
                    ui.text(i18n::t(
                        "松开鼠标以添加到当前分类",
                        "Drop here to add to the current category",
                    ))
                    .text_size(13)
                    .font_semibold()
                    .text_color(palette.foreground);
                });
        });
}
