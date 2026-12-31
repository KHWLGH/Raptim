//! Concrete non-generic Fluent UI building blocks shared across Raptim views.
//!
//! Centralizing repetitive container/text/button/modal builder chains into concrete functions
//! taking `&str`, `f32`, `Color`, and `&mut dyn FnMut(&mut Ui<'_>)` avoids monomorphizing
//! generic CPUI builder chains across hundreds of call sites and keeps `.text` compact.

use crate::theme::FluentPalette;
use cpui::{Color, CursorIcon, FontWeight, IconName, Key, Place, Rect, Response, Sizing, Ui};
use raptim_core::{i18n, model::Collection};
use std::collections::HashSet;

/// Fully transparent color helper shared across views.
#[inline]
pub fn transparent() -> Color {
    Color::hex(0x000000).alpha(0.0)
}

/// Full-width horizontal hairline divider.
#[inline(never)]
pub fn hairline_h(ui: &mut Ui<'_>, palette: &FluentPalette, color: Color) {
    ui.row().w_fill().h(palette.hairline).bg(color);
}

/// Concrete styled text (`&str`) avoiding per-type `impl Display` / `impl Length` bloat.
#[inline(never)]
pub fn text_styled(ui: &mut Ui<'_>, text: &str, size: f32, semibold: bool, color: Color) {
    let mut el = ui.text(text).text_size(size).text_color(color);
    if semibold {
        el = el.font_semibold();
    }
    drop(el);
}

/// Concrete single-line truncated filling text (`&str`).
#[inline(never)]
pub fn text_truncate(ui: &mut Ui<'_>, text: &str, size: f32, semibold: bool, color: Color) {
    let mut el = ui
        .text(text)
        .text_size(size)
        .text_color(color)
        .w_fill()
        .truncate();
    if semibold {
        el = el.font_semibold();
    }
    drop(el);
}

/// Chrome icon button matching `ui/chrome.slint`'s `IconButton` (`28x28`, `rounded(6)`, `14px`
/// icon, transparent at rest, `0px` border, hover -> `danger_hover` / `hover`, active -> `active`,
/// checked -> `selection` bg + `accent` icon with no border, `danger && hovered` -> `danger` icon).
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub fn chrome_icon_button(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    icon: IconName,
    tooltip: &str,
    checked: bool,
    danger: bool,
    enabled: bool,
) -> Response {
    ui.row().disabled(!enabled).children(|ui| {
        let resp = ui
            .canvas(28, 28)
            .focusable()
            .keys(&[Key::Enter, Key::Space])
            .rounded(palette.radius_md)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(tooltip)
            .paint(|p| {
                let hovered = enabled && p.response().hovered();
                let pressed = enabled && p.response().pressed();
                let bg = if checked {
                    palette.selection
                } else if pressed {
                    palette.active
                } else if hovered {
                    if danger {
                        palette.danger_hover
                    } else {
                        palette.hover
                    }
                } else {
                    transparent()
                };
                if bg.a > 0.0 {
                    p.rounded(Rect::new(0.0, 0.0, 28.0, 28.0), palette.radius_md, bg);
                }
                let icon_color = if !enabled {
                    palette.muted
                } else if checked {
                    palette.accent
                } else if danger && hovered {
                    palette.danger
                } else {
                    palette.foreground
                };
                p.icon(icon, Rect::new(7.0, 7.0, 14.0, 14.0), icon_color);
            });
        if enabled && resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        if !tooltip.is_empty() {
            ui.tooltip(&resp, tooltip);
        }
        resp
    })
}

/// Width-capped Fluent titlebar search bar (`w x 28`), using the same
/// `canvas + visual row` pattern as `settings_view::scale_percent_box` so keyboard focus rings
/// appear only on `focus_visible()`.
#[inline(never)]
pub fn titlebar_search_pill(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    width: f32,
    placeholder: &str,
    tooltip: &str,
) -> Response {
    let resp = ui.stack().w(width).h(28).children(|ui| {
        let resp = ui
            .canvas(width, 28)
            .focusable()
            .keys(&[Key::Enter, Key::Space])
            .rounded(palette.radius_md)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(tooltip)
            .paint(|_| {});
        let hovered = resp.hovered();
        let pressed = resp.pressed();
        let bg = if pressed {
            palette.active
        } else if hovered {
            if palette.dark {
                palette.control_bg
            } else {
                palette.control_bg.mix(palette.foreground, 0.03)
            }
        } else if palette.dark {
            palette.elevated
        } else {
            palette.control_bg
        };
        let border = if resp.focus_visible() {
            palette.accent
        } else if hovered {
            palette.elevated_stroke
        } else {
            palette.stroke
        };
        let icon_color = if hovered {
            palette.foreground
        } else {
            palette.muted
        };
        ui.row()
            .fill()
            .px(10)
            .gap(7)
            .items_center()
            .bg(bg)
            .border(palette.hairline, border)
            .rounded(palette.radius_md)
            .children(|ui| {
                ui.icon(IconName::Search).size(13.5).text_color(icon_color);
                text_truncate(ui, placeholder, 12.5, false, palette.muted);
            });
        resp
    });
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if !tooltip.is_empty() {
        ui.tooltip(&resp, tooltip);
    }
    resp
}

/// Standard Fluent modal header row (bold 14px title + `28x28` danger-hover close chrome button).
///
/// Returns `true` if the close button was clicked.
#[inline(never)]
pub fn modal_header(ui: &mut Ui<'_>, palette: &FluentPalette, title: &str) -> bool {
    let close_label = i18n::t("关闭", "Close");
    ui.row()
        .w_fill()
        .h(28)
        .gap(8)
        .items_center()
        .children(|ui| {
            text_truncate(ui, title, 14.0, true, palette.foreground);
            chrome_icon_button(ui, palette, IconName::Close, close_label, false, true, true)
                .clicked()
        })
}

/// Full-window overlay scrim + elevated Fluent modal card fading in by `progress` (`0..=1`),
/// returning whether the outer backdrop was clicked.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub fn scrim_modal_animated(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    inset_px: f32,
    centered_card: bool,
    max_w: f32,
    pad: f32,
    gap: f32,
    progress: f32,
    panel: &mut dyn FnMut(&mut Ui<'_>),
) -> bool {
    let t = progress.clamp(0.0, 1.0);
    let mut scrim = ui
        .overlay(Place::Fill)
        .bg(palette.scrim.alpha(palette.scrim.a * t))
        .p(inset_px);
    scrim = if centered_card {
        scrim.center()
    } else {
        scrim.items_stretch().justify_center()
    };
    let (_, scrim_resp) = scrim.children_with_response(|ui| {
        let mut card = ui
            .column()
            .bg(palette.elevated)
            .border(palette.hairline, palette.elevated_stroke)
            .rounded(palette.radius_lg)
            .shadow(24, 8, palette.scrim.alpha(palette.scrim.a * t))
            .opacity(t)
            .offset(0.0, (1.0 - t) * 6.0)
            .p(pad)
            .gap(gap);
        card = if centered_card {
            card.w_fill().max_w(max_w)
        } else {
            card.fill()
        };
        let _ = card.children_with_response(|ui| {
            panel(ui);
        });
    });
    scrim_resp.clicked()
}

/// Elevated Fluent section card with optional header metadata text.
#[inline(never)]
pub fn section_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    meta: Option<&str>,
    pad: f32,
    gap: f32,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    ui.column().w_fill().gap(5).children(|ui| {
        if !title.is_empty() || meta.is_some() {
            ui.row()
                .w_fill()
                .px(4)
                .gap(8)
                .justify_between()
                .items_center()
                .children(|ui| {
                    text_styled(ui, title, 12.0, true, palette.muted);
                    if let Some(meta) = meta {
                        text_styled(ui, meta, 11.5, false, palette.muted);
                    }
                });
        }

        let mut card = ui
            .column()
            .w_fill()
            .bg(palette.elevated)
            .border(palette.hairline, palette.subtle_stroke)
            .rounded(palette.radius_lg);
        if pad > 0.0 {
            card = card.p(pad);
        }
        if gap > 0.0 {
            card = card.gap(gap);
        }
        card.children(|ui| body(ui));
    });
}

/// Inset hairline divider inside a settings card.
#[inline(never)]
pub fn card_divider(ui: &mut Ui<'_>, palette: &FluentPalette) {
    ui.row().w_fill().px(14).children(|ui| {
        hairline_h(ui, palette, palette.subtle_stroke);
    });
}

#[inline(never)]
fn setting_row_inner(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    divider: bool,
    control_width: Option<f32>,
    control: &mut dyn FnMut(&mut Ui<'_>),
) {
    let has_desc = description.is_some_and(|d| !d.is_empty());
    let (min_h, py) = if has_desc { (52.0, 7.0) } else { (40.0, 6.0) };
    // Long segmented labels need the full card width at larger text sizes.
    let stacked = control_width.is_some() && ui.theme().text_scale > 1.15;
    let row = if stacked {
        ui.column().gap(6)
    } else {
        ui.row().gap(12).justify_between().items_center()
    };
    row.w_fill().min_h(min_h).px(14).py(py).children(|ui| {
        ui.column().w(Sizing::FILL).gap(2).children(|ui| {
            text_styled(ui, label, 13.0, false, palette.foreground);
            if let Some(desc) = description
                && !desc.is_empty()
            {
                text_styled(ui, desc, 11.5, false, palette.muted);
            }
        });
        let mut slot = ui.row().min_h(28).gap(6).items_center().justify_end();
        if stacked {
            slot = slot.w_fill();
        } else if let Some(w) = control_width {
            slot = slot.w(w);
        }
        slot.children(|ui| control(ui));
    });
    if divider {
        card_divider(ui, palette);
    }
}

/// Non-generic settings row (title + optional muted description + right-aligned control slot).
#[inline(never)]
pub fn setting_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    divider: bool,
    control: &mut dyn FnMut(&mut Ui<'_>),
) {
    setting_row_inner(ui, palette, label, description, divider, None, control);
}

/// Non-generic settings row with a uniform `210px` right-aligned control slot matching
/// `ui/chrome.slint`'s `SettingRow` (`control-width: 210px`).
#[inline(never)]
pub fn setting_row_210(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    divider: bool,
    control: &mut dyn FnMut(&mut Ui<'_>),
) {
    setting_row_inner(
        ui,
        palette,
        label,
        description,
        divider,
        Some(210.0),
        control,
    );
}

/// Elevated Fluent section card with title outside above (`editor_view` style).
#[inline(never)]
pub fn editor_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    ui.column().w_fill().gap(5).children(|ui| {
        if !title.is_empty() {
            ui.row().w_fill().px(4).items_center().children(|ui| {
                text_styled(ui, title, 12.0, true, palette.muted);
            });
        }
        ui.column()
            .w_fill()
            .px(14)
            .py(6)
            .gap(6)
            .bg(palette.elevated)
            .border(palette.hairline, palette.subtle_stroke)
            .rounded(palette.radius_lg)
            .children(|ui| body(ui));
    });
}

/// Non-generic editor form field row (fixed-width label + inline control slot).
#[inline(never)]
pub fn field_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label_width: f32,
    label: &str,
    control: &mut dyn FnMut(&mut Ui<'_>),
) {
    let stacked = ui.theme().text_scale > 1.15;
    let row = if stacked {
        ui.column().gap(4)
    } else {
        ui.row().gap(10).items_center()
    };
    row.w_fill().min_h(28).children(|ui| {
        ui.text(label)
            .text_size(13.0)
            .text_color(palette.foreground)
            .w(if stacked {
                Sizing::FILL
            } else {
                Sizing::Fixed(label_width)
            })
            .truncate();
        if stacked {
            ui.row().w_fill().items_center().children(|ui| control(ui));
        } else {
            control(ui);
        }
    });
}

/// Inline Fluent error banner with danger border.
#[inline(never)]
pub fn error_banner(ui: &mut Ui<'_>, palette: &FluentPalette, text: &str) {
    ui.row()
        .w_fill()
        .px(10)
        .py(6)
        .bg(palette.elevated)
        .border(palette.hairline, palette.danger)
        .rounded(palette.radius_sm)
        .children(|ui| {
            ui.text(text)
                .text_size(12.0)
                .text_color(palette.danger)
                .w_fill();
        });
}

/// Full-window centered confirmation modal card (`main_view` / `settings_view` style),
/// fading the scrim and easing the modal card in by `progress` (`0..=1`).
///
/// Uses a `Place::Fill` floating overlay + interactive card container so pointer clicks, hovers,
/// and wheel scroll events never leak through to underlying controls or scroll areas.
#[inline(never)]
pub fn centered_modal_card_animated(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    max_w: f32,
    progress: f32,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    let t = progress.clamp(0.0, 1.0);
    let _ = ui
        .overlay(Place::Fill)
        .center()
        .p(16)
        .bg(palette.scrim.alpha(palette.scrim.a * t))
        .children_with_response(|ui| {
            let _ = ui
                .column()
                .w_fill()
                .max_w(max_w)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .opacity(t)
                .offset(0.0, (1.0 - t) * 6.0)
                .children_with_response(|ui| body(ui));
        });
}

/// Subtle navigation-surface callout pill for displaying a target name, path, or summary inside modals.
#[inline(never)]
pub fn callout_box(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    text: &str,
    size: f32,
    semibold: bool,
    color: Color,
    truncate: bool,
) {
    ui.row()
        .w_fill()
        .px(10)
        .py(6)
        .bg(palette.navigation)
        .border(palette.hairline, palette.subtle_stroke)
        .rounded(palette.radius_sm)
        .children(|ui| {
            let mut el = ui.text(text).text_size(size).text_color(color);
            if semibold {
                el = el.font_semibold();
            }
            if truncate {
                el = el.truncate();
            }
            drop(el);
        });
}

/// Right-aligned Cancel (`outline`, `min_w(72)`) + Primary/Danger confirmation footer,
/// returning `(cancel, confirm)`.
///
/// The `_ghost_cancel` argument is kept for signature compatibility; Windows 11 Fluent dialogs
/// always render Cancel with `.outline()` rather than borderless `.ghost()`.
#[inline(never)]
pub fn confirm_footer(
    ui: &mut Ui<'_>,
    cancel_label: &str,
    confirm_label: &str,
    _ghost_cancel: bool,
    danger: bool,
    small: bool,
) -> (bool, bool) {
    let mut cancel = false;
    let mut confirm = false;
    ui.row().w_fill().gap(8).justify_end().children(|ui| {
        ui.column().min_w(72).children(|ui| {
            let mut c = ui.button(cancel_label).outline().w_fill();
            if small {
                c = c.small();
            }
            if c.clicked() {
                cancel = true;
            }
        });
        ui.column().min_w(72).children(|ui| {
            let mut ok = ui.button(confirm_label).w_fill();
            ok = if danger { ok.danger() } else { ok.primary() };
            if small {
                ok = ok.small();
            }
            if ok.clicked() {
                confirm = true;
            }
        });
    });
    (cancel, confirm)
}

/// Flattened row in an expandable Group -> Category tree picker (skipping read-only linked
/// categories and groups that have no writable subcategories).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryTreeNode {
    pub id: i64,
    /// `None` for a top-level group header; `Some(group_id)` for a selectable subcategory leaf.
    pub parent_id: Option<i64>,
    pub name: String,
    pub expanded: bool,
}

/// Keyboard navigation outcome inside an expandable Group -> Category tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeKeyStep {
    Cursor {
        index: usize,
        id: i64,
        is_leaf: bool,
    },
    ToggleGroup(i64),
    ActivateLeaf(i64),
}

/// Builds a flat expandable Group -> Category tree excluding subcategories rejected by `is_linked`
/// and groups that have no remaining writable subcategories.
#[inline(never)]
pub fn build_writable_category_tree(
    collections: &[Collection],
    expanded: &HashSet<i64>,
    is_linked: &mut dyn FnMut(i64) -> bool,
) -> Vec<CategoryTreeNode> {
    let mut nodes = Vec::new();
    for group in collections.iter().filter(|c| c.parent_id.is_none()) {
        let children: Vec<_> = collections
            .iter()
            .filter(|c| c.parent_id == Some(group.id) && !is_linked(c.id))
            .collect();
        if children.is_empty() {
            continue;
        }
        let is_expanded = expanded.contains(&group.id);
        nodes.push(CategoryTreeNode {
            id: group.id,
            parent_id: None,
            name: group.name.clone(),
            expanded: is_expanded,
        });
        if is_expanded {
            for child in children {
                nodes.push(CategoryTreeNode {
                    id: child.id,
                    parent_id: Some(group.id),
                    name: child.name.clone(),
                    expanded: false,
                });
            }
        }
    }
    nodes
}

/// Steps keyboard focus in an expandable Group -> Category tree (`-1` Up, `1` Down, `2` Right,
/// `-2` Left, `0` Enter/Space).
pub fn step_category_tree(
    nodes: &[CategoryTreeNode],
    cursor: usize,
    direction: i32,
) -> Option<TreeKeyStep> {
    if nodes.is_empty() {
        return None;
    }
    let idx = cursor.min(nodes.len() - 1);
    let node = &nodes[idx];
    let last = nodes.len() - 1;
    match direction {
        -1 | 1 => {
            let next = if direction > 0 {
                (idx + 1).min(last)
            } else {
                idx.saturating_sub(1)
            };
            let target = &nodes[next];
            Some(TreeKeyStep::Cursor {
                index: next,
                id: target.id,
                is_leaf: target.parent_id.is_some(),
            })
        }
        2 if node.parent_id.is_none() => {
            if node.expanded {
                (idx + 1 < nodes.len()).then(|| {
                    let target = &nodes[idx + 1];
                    TreeKeyStep::Cursor {
                        index: idx + 1,
                        id: target.id,
                        is_leaf: target.parent_id.is_some(),
                    }
                })
            } else {
                Some(TreeKeyStep::ToggleGroup(node.id))
            }
        }
        -2 if node.parent_id.is_some() => {
            let parent = node.parent_id?;
            nodes
                .iter()
                .position(|n| n.id == parent)
                .map(|parent_idx| TreeKeyStep::Cursor {
                    index: parent_idx,
                    id: parent,
                    is_leaf: false,
                })
        }
        -2 if node.expanded => Some(TreeKeyStep::ToggleGroup(node.id)),
        0 => {
            if node.parent_id.is_none() {
                Some(TreeKeyStep::ToggleGroup(node.id))
            } else {
                Some(TreeKeyStep::ActivateLeaf(node.id))
            }
        }
        _ => None,
    }
}

/// Renders a scrollable expandable Group -> Category tree list shared by MainWindow batch Move/Copy
/// and EditorWindow category selection, returning `Some((clicked_index, node_id, is_group))`.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub fn render_category_tree_list(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    nodes: &[CategoryTreeNode],
    selected_leaf: i64,
    cursor: usize,
    show_check: bool,
    empty_text: &str,
) -> Option<(usize, i64, bool)> {
    let mut clicked = None;
    ui.column()
        .w_fill()
        .h(Sizing::FILL)
        .bg(palette.navigation)
        .border(palette.hairline, palette.subtle_stroke)
        .rounded(palette.radius_md)
        .p(4)
        .overflow_hidden()
        .children(|ui| {
            if nodes.is_empty() {
                ui.column().fill().center().p(12).children(|ui| {
                    ui.text(empty_text).text_size(12).text_color(palette.muted);
                });
            } else {
                ui.scroll().fill().gap(2).scrollbar_gutter().children(|ui| {
                    for (idx, node) in nodes.iter().enumerate() {
                        let is_group = node.parent_id.is_none();
                        let is_selected =
                            !is_group && selected_leaf != 0 && node.id == selected_leaf;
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
                        let (_, resp) = ui.key(("cat-tree", node.id), |ui| {
                            ui.row()
                                .w_fill()
                                .h(28)
                                .pl(if is_group { 8 } else { 24 })
                                .pr(8)
                                .gap(6)
                                .items_center()
                                .bg(row_bg)
                                .border(palette.hairline, border_color)
                                .rounded(palette.radius_sm)
                                .hover(|s| if is_selected { s } else { s.bg(palette.hover) })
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
                                            .size(13)
                                            .text_color(palette.muted);
                                        ui.text(&node.name)
                                            .font_semibold()
                                            .text_size(12.5)
                                            .text_color(palette.foreground)
                                            .w_fill()
                                            .truncate();
                                    } else {
                                        if !show_check {
                                            ui.icon(IconName::Folder).size(13).text_color(
                                                if is_selected {
                                                    palette.accent
                                                } else {
                                                    palette.foreground
                                                },
                                            );
                                        }
                                        ui.text(&node.name)
                                            .text_size(12.5)
                                            .font_weight(if is_selected {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if is_selected {
                                                palette.accent
                                            } else {
                                                palette.foreground
                                            })
                                            .w_fill()
                                            .truncate();
                                        if show_check && is_selected {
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
                            clicked = Some((idx, node.id, is_group));
                        }
                    }
                });
            }
        });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct ChromeBtnHarness {
        enabled: bool,
        focused: bool,
        clicks: u32,
    }

    impl App for ChromeBtnHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = FluentPalette::for_mode(false, 1.0);
            let resp = chrome_icon_button(
                ui,
                &palette,
                IconName::Close,
                "Close",
                false,
                true,
                self.enabled,
            );
            self.focused = resp.focused();
            if resp.clicked() {
                self.clicks += 1;
            }
        }
    }

    #[test]
    fn chrome_icon_button_supports_keyboard_focus_and_activation_when_enabled() {
        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(120.0, 60.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut app = ChromeBtnHarness {
            enabled: true,
            focused: false,
            clicks: 0,
        };

        ctx.frame(&mut renderer, &mut app);
        assert!(!app.focused);

        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        assert!(app.focused, "Tab should focus enabled chrome_icon_button");

        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.clicks, 1, "Enter should activate focused button");

        ctx.input.keys.push(Key::Space);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.clicks, 2, "Space should activate focused button");

        app.enabled = false;
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        assert!(!app.focused, "Disabled button must not keep keyboard focus");

        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.clicks, 2, "Disabled button must not activate on Enter");
    }

    #[test]
    fn centered_modal_card_blocks_background_clicks_scroll_and_tab_focus() {
        struct ModalBlockHarness {
            modal_open: bool,
            bg_clicks: u32,
            bg_btn_rect: Rect,
            bg_scroll_offset: f32,
            modal_btn_focused: bool,
        }

        impl App for ModalBlockHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let palette = FluentPalette::for_mode(false, 1.0);
                ui.stack().fill().children(|ui| {
                    ui.column().fill().disabled(self.modal_open).children(|ui| {
                        let (_, scroll_resp) =
                            ui.scroll().fill().gap(4).children_with_response(|ui| {
                                let btn = ui.button("Background").response();
                                self.bg_btn_rect = btn.rect();
                                if btn.clicked() {
                                    self.bg_clicks += 1;
                                }
                                for i in 0..20 {
                                    ui.row().w_fill().h(30).children(|ui| {
                                        ui.text(format!("Row {i}"));
                                    });
                                }
                            });
                        self.bg_scroll_offset = ui.scroll_offset(&scroll_resp);
                    });

                    if self.modal_open {
                        centered_modal_card_animated(ui, &palette, 240.0, 1.0, &mut |ui| {
                            let ok = ui.button("ModalOK").response();
                            self.modal_btn_focused = ok.focused();
                        });
                    }
                });
            }
        }

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(400.0, 300.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut app = ModalBlockHarness {
            modal_open: true,
            bg_clicks: 0,
            bg_btn_rect: Rect::default(),
            bg_scroll_offset: 0.0,
            modal_btn_focused: false,
        };

        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);

        // Clicking directly over the background button position must be blocked by the modal scrim.
        let bx = app.bg_btn_rect.x + app.bg_btn_rect.w * 0.5;
        let by = app.bg_btn_rect.y + app.bg_btn_rect.h * 0.5;
        ctx.input.pointer = Some((bx, by));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.released = false;
        assert_eq!(
            app.bg_clicks, 0,
            "scrim must block clicks to background button"
        );

        // Wheel scroll over the scrim must not scroll the background scroll area.
        ctx.input.pointer = Some((20.0, 20.0));
        ctx.input.scroll = 120.0;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.scroll = 0.0;
        ctx.frame(&mut renderer, &mut app);
        assert!(
            app.bg_scroll_offset.abs() < 0.01,
            "scrim must block wheel scroll to background scroll area, got {}",
            app.bg_scroll_offset
        );

        // Tab must stay inside the modal (focusing ModalOK, never the disabled background button).
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        assert!(app.modal_btn_focused);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        assert!(
            app.modal_btn_focused,
            "Tab must cycle within modal and never leak to disabled background"
        );
    }

    #[test]
    fn titlebar_search_pill_supports_pointer_and_keyboard_activation() {
        struct PillHarness {
            rect: Rect,
            focused: bool,
            clicks: u32,
        }

        impl App for PillHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let palette = FluentPalette::for_mode(false, 1.0);
                let resp = titlebar_search_pill(ui, &palette, 260.0, "Search", "Search · Ctrl+F");
                self.rect = resp.rect();
                self.focused = resp.focused();
                if resp.clicked() {
                    self.clicks += 1;
                }
            }
        }

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(320.0, 60.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut app = PillHarness {
            rect: Rect::default(),
            focused: false,
            clicks: 0,
        };

        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        assert!((app.rect.w - 260.0).abs() < 0.5 && (app.rect.h - 28.0).abs() < 0.5);

        let cx = app.rect.x + app.rect.w * 0.5;
        let cy = app.rect.y + app.rect.h * 0.5;
        ctx.input.pointer = Some((cx, cy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.released = false;
        ctx.input.pointer = None;
        assert_eq!(app.clicks, 1);

        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        assert!(app.focused);

        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.clicks, 2);

        ctx.input.keys.push(Key::Space);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.clicks, 3);
    }
}
