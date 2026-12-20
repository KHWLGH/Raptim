//! Concrete non-generic Fluent UI building blocks shared across Raptim views.
//!
//! Centralizing repetitive container/text/button/modal builder chains into concrete functions
//! taking `&str`, `f32`, `Color`, and `&mut dyn FnMut(&mut Ui<'_>)` avoids monomorphizing
//! generic CPUI builder chains across hundreds of call sites and keeps `.text` compact.

use crate::theme::FluentPalette;
use cpui::{Color, IconName, Place, Sizing, Ui};
use raptim_core::i18n;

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

/// Full-height vertical hairline divider.
#[inline(never)]
pub fn hairline_v(ui: &mut Ui<'_>, palette: &FluentPalette, color: Color) {
    ui.column().w(palette.hairline).h_fill().bg(color);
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

/// Small ghost icon-only button with tooltip (commonly used for modal close / rescan / inline actions).
#[inline(never)]
pub fn icon_button(
    ui: &mut Ui<'_>,
    icon: IconName,
    tooltip: &str,
    small: bool,
    ghost: bool,
    disabled: bool,
) -> bool {
    let mut btn = ui
        .button(tooltip)
        .icon(icon)
        .icon_only()
        .disabled(disabled)
        .tooltip(tooltip);
    btn = if ghost { btn.ghost() } else { btn.outline() };
    if small {
        btn = btn.small();
    }
    btn.clicked()
}

/// Standard Fluent modal header row (bold 14px title + small ghost close button).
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
            icon_button(ui, IconName::Close, close_label, true, true, false)
        })
}

/// Full-window overlay scrim + elevated Fluent modal card, returning whether the outer backdrop
/// was clicked.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub fn scrim_modal(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    inset_px: f32,
    centered_card: bool,
    max_w: f32,
    pad: f32,
    gap: f32,
    panel: &mut dyn FnMut(&mut Ui<'_>),
) -> bool {
    let mut scrim = ui.overlay(Place::Fill).bg(palette.scrim).p(inset_px);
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
            .shadow(24, 8, palette.scrim)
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
    ui.column().w_fill().gap(6).children(|ui| {
        ui.row()
            .w_fill()
            .px(2)
            .justify_between()
            .items_center()
            .children(|ui| {
                text_styled(ui, title, 12.0, true, palette.muted);
                if let Some(meta) = meta {
                    text_styled(ui, meta, 11.0, false, palette.muted);
                }
            });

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
    ui.row()
        .w_fill()
        .px(14)
        .py(9)
        .gap(10)
        .justify_between()
        .items_center()
        .children(|ui| {
            ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                text_styled(ui, label, 13.0, false, palette.foreground);
                if let Some(desc) = description
                    && !desc.is_empty()
                {
                    text_styled(ui, desc, 11.5, false, palette.muted);
                }
            });
            ui.row().gap(6).items_center().children(|ui| control(ui));
        });
    if divider {
        card_divider(ui, palette);
    }
}

/// Elevated Fluent section card with title inside (`editor_view` style).
#[inline(never)]
pub fn editor_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    ui.column()
        .w_fill()
        .p(12)
        .gap(8)
        .bg(palette.surface)
        .border(palette.hairline, palette.subtle_stroke)
        .rounded(palette.radius_lg)
        .children(|ui| {
            text_styled(ui, title, 12.0, true, palette.muted);
            body(ui);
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
    ui.row()
        .w_fill()
        .min_h(28)
        .gap(10)
        .items_center()
        .children(|ui| {
            ui.text(label)
                .text_size(13.0)
                .text_color(palette.foreground)
                .w(label_width)
                .truncate();
            control(ui);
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

/// Full-fill scrim overlay card used by tools and legal modals.
#[inline(never)]
pub fn overlay_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    max_w: Option<f32>,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    let mut scrim = ui.column().fill().p(12).bg(palette.scrim);
    if max_w.is_some() {
        scrim = scrim.center();
    }
    scrim.children(|ui| {
        let mut card = ui
            .column()
            .fill()
            .p(12)
            .gap(8)
            .bg(palette.elevated)
            .border(palette.hairline, palette.elevated_stroke)
            .rounded(palette.radius_lg);
        if let Some(w) = max_w {
            card = card.max_w(w);
        }
        card.children(|ui| body(ui));
    });
}

/// Full-window absolute centered confirmation modal card (`main_view` overlays style).
#[inline(never)]
pub fn centered_modal_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    max_w: f32,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    ui.column()
        .absolute()
        .inset(0)
        .center()
        .p(16)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(max_w)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children(|ui| body(ui));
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

/// Right-aligned Cancel + Primary/Danger confirmation footer, returning `(cancel, confirm)`.
#[inline(never)]
pub fn confirm_footer(
    ui: &mut Ui<'_>,
    cancel_label: &str,
    confirm_label: &str,
    ghost_cancel: bool,
    danger: bool,
    small: bool,
) -> (bool, bool) {
    let mut cancel = false;
    let mut confirm = false;
    ui.row().w_fill().gap(8).justify_end().children(|ui| {
        let mut c = ui.button(cancel_label);
        c = if ghost_cancel { c.ghost() } else { c.outline() };
        if small {
            c = c.small();
        }
        if c.clicked() {
            cancel = true;
        }
        let mut ok = ui.button(confirm_label);
        ok = if danger { ok.danger() } else { ok.primary() };
        if small {
            ok = ok.small();
        }
        if ok.clicked() {
            confirm = true;
        }
    });
    (cancel, confirm)
}
