//! Full M4 SettingsWindow view (472x492 on-demand child window with 0.80 damped per-window
//! `window_zoom`, destroyed on close, remembers last selected tab).

mod logic;

use crate::icons::display_bitmap;
use crate::shell;
use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use crate::ui_helpers;
use cpui::{Bitmap, Color, CursorIcon, IconName, Key, Scrollbar, Shortcut, Sizing, Ui};
use logic::{
    CaptureAction, SAVED_INDICATOR_DURATION, SettingErrorTarget, URL_CHANGELOG, URL_CPUI,
    URL_ISSUES, URL_REPO, URL_RUST,
};
use raptim_core::{
    diagnostics, hotkey, i18n,
    model::{
        DEFAULT_UI_SCALE_PERCENT, Settings, UI_SCALE_UI_MAX_PERCENT, UI_SCALE_UI_MIN_PERCENT,
        step_ui_scale_percent,
    },
    paths, platform,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, atomic::AtomicBool},
    time::Instant,
};

const APP_LOGO_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app_logo.png"));

/// Returns the cached 64x64 Raptim logo `Bitmap` decoded once from `OUT_DIR/app_logo.png`.
fn app_logo_bitmap() -> Option<Bitmap> {
    static LOGO: OnceLock<Option<Bitmap>> = OnceLock::new();
    LOGO.get_or_init(|| display_bitmap(APP_LOGO_PNG)).clone()
}

fn color_to_rgb(c: Color) -> [u8; 3] {
    [
        (c.r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c.g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c.b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
    ]
}

type BrandBitmapCache<K> = OnceLock<Mutex<HashMap<K, Bitmap>>>;

/// Returns a cached HiDPI `Bitmap` of the official Rust logo colorized to `rgb`.
fn rust_logo_bitmap(rgb: [u8; 3], edge: u32) -> Option<Bitmap> {
    static CACHE: BrandBitmapCache<([u8; 3], u32)> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap();
    if let Some(bmp) = guard.get(&(rgb, edge)) {
        return Some(bmp.clone());
    }
    if guard.len() >= 16 {
        guard.clear();
    }
    let (w, h, rgba) = raptim_icons_vec::rasterize_rust_logo_rgba(edge, rgb);
    let bmp = Bitmap::from_rgba(w, h, Arc::<[u8]>::from(rgba))?;
    guard.insert((rgb, edge), bmp.clone());
    Some(bmp)
}

/// Returns a cached HiDPI `Bitmap` of the official CPUI isometric 3D "C" logo for `dark` mode.
fn cpui_logo_bitmap(dark: bool, edge: u32) -> Option<Bitmap> {
    static CACHE: BrandBitmapCache<(bool, u32)> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap();
    if let Some(bmp) = guard.get(&(dark, edge)) {
        return Some(bmp.clone());
    }
    if guard.len() >= 16 {
        guard.clear();
    }
    let (w, h, rgba) = raptim_icons_vec::rasterize_cpui_logo_rgba(edge, dark);
    let bmp = Bitmap::from_rgba(w, h, Arc::<[u8]>::from(rgba))?;
    guard.insert((dark, edge), bmp.clone());
    Some(bmp)
}

/// Crisp Fluent control border visible on both light (`#DDDDDD`) and dark (`#484848` over `#3A3A3A`).
#[inline]
fn control_border(ui: &Ui<'_>, palette: &FluentPalette) -> Color {
    if palette.dark {
        ui.theme().border
    } else {
        palette.stroke
    }
}

/// Transient state machine for direct-connection in-place updates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateInstallPhase {
    #[default]
    Idle,
    DownloadingChecksums,
    DownloadingPackage {
        downloaded: u64,
        total: Option<u64>,
    },
    Verifying,
    Extracting,
    SelfChecking,
    BackingUp,
    Restarting,
}

impl UpdateInstallPhase {
    pub fn can_cancel(self) -> bool {
        !matches!(self, Self::Idle | Self::BackingUp | Self::Restarting)
    }

    pub fn progress_ratio(self) -> f32 {
        match self {
            Self::Idle => 0.0,
            Self::DownloadingChecksums => 0.08,
            Self::DownloadingPackage { downloaded, total } => match total {
                Some(t) if t > 0 => {
                    0.10 + 0.72 * ((downloaded as f32) / (t as f32)).clamp(0.0, 1.0)
                }
                _ => 0.38,
            },
            Self::Verifying => 0.85,
            Self::Extracting => 0.90,
            Self::SelfChecking => 0.95,
            Self::BackingUp => 0.98,
            Self::Restarting => 1.0,
        }
    }
}

/// Settings child window state (owned by `views/settings_view.rs`).
#[derive(Default)]
#[allow(dead_code)]
pub struct SettingsState {
    pub open: bool,
    pub page: i32,
    pub status: String,
    pub recording_hotkey: bool,
    pub recording_pin_shortcut: bool,
    pub restore_confirm: bool,
    pub legal_open: bool,
    pub checking_update: bool,
    pub update_version: String,
    pub update_release_url: Option<String>,
    pub update_release: Option<platform::ReleaseInfo>,
    pub update_install: UpdateInstallPhase,

    // Extended M4 internal state (all `Default`-initialized).
    pub(crate) active_hwnd: isize,
    pub(crate) saved_until: Option<Instant>,
    pub(crate) hotkey_error: String,
    pub(crate) pin_shortcut_error: String,
    pub(crate) protected_input: String,
    pub(crate) protected_error: String,
    pub(crate) autostart_warning: String,
    pub(crate) has_error_log: bool,
    pub(crate) ui_scale_draft: Option<u16>,
    pub(crate) strip_width_draft: Option<u32>,
    pub(crate) hover_delay_draft: Option<u32>,
    pub(crate) edge_reveal_delay_draft: Option<u32>,
    pub(crate) edge_collapse_delay_draft: Option<u32>,
    pub(crate) legal_tab: i32,
    pub(crate) legal_show_raw_notices: bool,
    pub(crate) legal_license_lines: Vec<&'static str>,
    pub(crate) legal_notices_lines: Vec<&'static str>,
    pub(crate) update_check_generation: u64,
    pub(crate) update_install_generation: u64,
    pub(crate) update_cancel: Option<Arc<AtomicBool>>,
    pub(crate) update_notice_expires: Option<Instant>,
    pub(crate) last_locale_en: Option<bool>,
    pub(crate) was_composing: bool,
}

impl SettingsState {
    pub fn is_updating(&self) -> bool {
        self.update_install != UpdateInstallPhase::Idle
    }
    /// Seeds preview locale so `settings_view::render` skips registry autostart probing offscreen.
    #[inline(never)]
    pub fn set_preview_locale(&mut self, en: bool) {
        self.last_locale_en = Some(en);
    }

    /// Displays the transient "Saved" header badge for headless offscreen previews.
    #[inline(never)]
    pub fn show_preview_saved(&mut self) {
        self.mark_saved();
    }

    /// Opens the in-window Apache-2.0 / Third-party legal modal (`0 = License`, `1 = Notices`).
    #[inline(never)]
    pub fn open_preview_legal(&mut self, tab: i32) {
        self.open_legal(tab);
    }

    pub(crate) fn clear_slider_drafts(&mut self) {
        self.ui_scale_draft = None;
        self.strip_width_draft = None;
        self.hover_delay_draft = None;
        self.edge_reveal_delay_draft = None;
        self.edge_collapse_delay_draft = None;
    }

    pub(crate) fn mark_saved(&mut self) {
        self.saved_until = Some(Instant::now() + SAVED_INDICATOR_DURATION);
    }

    pub(crate) fn open_legal(&mut self, tab: i32) {
        let tab = tab.clamp(0, 1);
        self.legal_tab = tab;
        self.legal_open = true;
        if tab == 0 && self.legal_license_lines.is_empty() {
            self.legal_license_lines = logic::license_text().lines().collect();
        } else if tab == 1 && self.legal_notices_lines.is_empty() {
            self.legal_notices_lines = logic::third_party_notices_text().lines().collect();
        }
    }

    pub(crate) fn close_legal(&mut self) {
        self.legal_open = false;
        self.status.clear();
        self.legal_show_raw_notices = false;
        self.legal_license_lines.clear();
        self.legal_license_lines.shrink_to_fit();
        self.legal_notices_lines.clear();
        self.legal_notices_lines.shrink_to_fit();
    }

    pub(crate) fn has_inline_error(&self) -> bool {
        !self.status.is_empty()
            || !self.hotkey_error.is_empty()
            || !self.pin_shortcut_error.is_empty()
            || !self.protected_error.is_empty()
    }
}

fn commit(
    app: &mut CpuiApp,
    draft: Settings,
    error_target: SettingErrorTarget,
    force_hotkey_retry: bool,
) {
    app.defer_control(move |app, ctrl| {
        logic::commit_settings(app, ctrl, draft, error_target, force_hotkey_retry);
    });
}

fn request_close_settings(app: &mut CpuiApp) {
    if app.settings_state.is_updating() {
        app.settings_state.status = i18n::t(
            "正在下载或应用更新，请等待完成或先取消",
            "Update in progress; wait or cancel first",
        )
        .into();
        return;
    }
    logic::stop_recording(app);
    logic::dismiss_update_notice(app, true);
    app.settings_state.close_legal();
    logic::cancel_restore(app);
    app.settings_state.hotkey_error.clear();
    app.settings_state.pin_shortcut_error.clear();
    app.settings_state.protected_error.clear();
    app.settings_state.saved_until = None;
    app.settings_state.clear_slider_drafts();
    app.settings_state.was_composing = false;
    app.events
        .send(AppEvent::UiCommand(UiCommand::CloseSettings));
}

fn sync_window_session(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let hwnd = shell::hwnd_from_ui(ui);
    let en = i18n::is_en();

    if hwnd != 0 && hwnd != app.settings_state.active_hwnd {
        app.settings_state.active_hwnd = hwnd;
        app.settings_state.page = app.settings_state.page.clamp(0, 3);
        app.settings_state.hotkey_error.clear();
        app.settings_state.pin_shortcut_error.clear();
        app.settings_state.protected_error.clear();
        app.settings_state.protected_input.clear();
        app.settings_state.saved_until = None;
        app.settings_state.clear_slider_drafts();
        app.settings_state.was_composing = false;
        app.settings_state.close_legal();
        logic::dismiss_update_notice(app, true);
        logic::refresh_autostart_warning(app);
        logic::refresh_error_log_flag(app);
        ui.set_title(i18n::t("设置 · Raptim", "Settings · Raptim"));
        app.settings_state.last_locale_en = Some(en);
    } else if app.settings_state.last_locale_en != Some(en) {
        app.settings_state.last_locale_en = Some(en);
        ui.set_title(i18n::t("设置 · Raptim", "Settings · Raptim"));
        logic::refresh_autostart_warning(app);
    }

    // Drive transient "Saved" badge expiration cleanly without polling.
    if let Some(until) = app.settings_state.saved_until {
        let now = Instant::now();
        if now >= until {
            app.settings_state.saved_until = None;
        } else {
            ui.request_repaint_after(until.saturating_duration_since(now));
        }
    }

    // Drive 30s update banner auto-dismissal cleanly without polling.
    if !app.settings_state.is_updating()
        && let Some(expires) = app.settings_state.update_notice_expires
    {
        let now = Instant::now();
        if now >= expires {
            logic::dismiss_update_notice(app, false);
        } else {
            ui.request_repaint_after(expires.saturating_duration_since(now));
        }
    }
}

fn handle_pre_render_keyboard(app: &mut CpuiApp, ui: &mut Ui<'_>, composing_blocked: bool) {
    if composing_blocked {
        return;
    }

    if app.settings_state.recording_hotkey || app.settings_state.recording_pin_shortcut {
        let modal_open = app.settings_state.restore_confirm || app.settings_state.legal_open;
        let disabled = (app.settings_state.recording_hotkey && !app.settings.hotkey_enabled)
            || (app.settings_state.recording_pin_shortcut && !app.settings.pin_shortcut_enabled);
        if modal_open || disabled {
            logic::stop_recording(app);
            return;
        }
        ui.clear_focus();
        let is_pin = app.settings_state.recording_pin_shortcut;
        if let Some(&sc) = ui.input().shortcuts.first() {
            let native_mods = platform::key_modifiers();
            match logic::capture_shortcut(sc, native_mods) {
                CaptureAction::Cancel => {
                    logic::stop_recording(app);
                    let _ = ui.take_key(Key::Escape);
                }
                CaptureAction::Captured(raw) => {
                    if let cpui::KeyCode::Named(key) = sc.key {
                        let _ = ui.take_key(key);
                    }
                    logic::apply_captured_shortcut(app, raw, is_pin);
                }
                CaptureAction::Ignore => {}
            }
        }
        return;
    }

    if !app.settings_state.legal_open && !app.settings_state.restore_confirm {
        if ui.shortcut_pressed(Shortcut::command('='))
            || ui.shortcut_pressed(Shortcut::command('+'))
        {
            app.settings_state.ui_scale_draft = None;
            app.events
                .send(AppEvent::UiCommand(UiCommand::StepUiScale(1)));
        } else if ui.shortcut_pressed(Shortcut::command('-')) {
            app.settings_state.ui_scale_draft = None;
            app.events
                .send(AppEvent::UiCommand(UiCommand::StepUiScale(-1)));
        } else if ui.shortcut_pressed(Shortcut::command('0')) {
            app.settings_state.ui_scale_draft = None;
            app.events
                .send(AppEvent::UiCommand(UiCommand::StepUiScale(0)));
        }
    }
}

#[inline(never)]
pub fn render(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    sync_window_session(app, ui);

    let dark = ui.theme().is_dark();
    let palette = FluentPalette::for_mode(dark, ui.zoom());

    let composing = !ui.input().preedit.is_empty();
    let composing_blocked = composing
        || (app.settings_state.was_composing
            && (!ui.input().text.is_empty()
                || ui.input().ime_committed
                || ui.input().keys.contains(&Key::Escape)));
    let was_recording =
        app.settings_state.recording_hotkey || app.settings_state.recording_pin_shortcut;

    handle_pre_render_keyboard(app, ui, composing_blocked);

    let modal_open = app.settings_state.restore_confirm || app.settings_state.legal_open;
    let mut widget_ime_active = false;

    ui.stack()
        .fill()
        .bg(palette.navigation)
        .border(palette.hairline, palette.stroke)
        .children(|ui| {
            ui.column().fill().disabled(modal_open).children(|ui| {
                render_header(app, ui, &palette);

                let page = app.settings_state.page.clamp(0, 3);
                ui.key(("settings_page", page), |ui| {
                    ui.scroll()
                        .fill()
                        .mr(5)
                        .pl(14)
                        .pr(0)
                        .pt(6)
                        .pb(14)
                        .gap(12)
                        .scrollbar(Scrollbar::Auto)
                        .scrollbar_gutter()
                        .children(|ui| match page {
                            0 => render_general_tab(app, ui, &palette),
                            1 => render_summon_window_tab(app, ui, &palette),
                            2 => {
                                widget_ime_active =
                                    render_dnd_tab(app, ui, &palette, composing_blocked);
                            }
                            _ => render_data_about_tab(app, ui, &palette),
                        });
                });
            });

            let overlay_motion = crate::theme::motion_overlay();
            let modal_t = ui.animate_enter("settings_modal", modal_open, overlay_motion);
            let toast_visible = !app.settings_state.status.is_empty()
                && (!app.settings_state.restore_confirm || app.settings_state.legal_open);
            let toast_t = ui.animate_enter("settings_toast", toast_visible, overlay_motion);

            if !app.settings_state.status.is_empty()
                && !app.settings_state.restore_confirm
                && !app.settings_state.legal_open
            {
                render_status_toast(app, ui, &palette, toast_t);
            }

            if app.settings_state.restore_confirm {
                render_restore_confirm_modal(app, ui, &palette, modal_t);
            }

            if app.settings_state.legal_open {
                render_legal_modal(app, ui, &palette, modal_t);
                if !app.settings_state.status.is_empty() {
                    render_status_toast(app, ui, &palette, toast_t);
                }
            }
        });

    // Handle top-level Escape AFTER rendering tabs & modals so nested overlays consume Escape first.
    if !was_recording
        && !composing_blocked
        && !app.settings_state.recording_hotkey
        && !app.settings_state.recording_pin_shortcut
        && ui.key_pressed(Key::Escape)
    {
        let _ = ui.take_key(Key::Escape);
        if app.settings_state.legal_open {
            app.settings_state.close_legal();
        } else if app.settings_state.restore_confirm {
            logic::cancel_restore(app);
        } else {
            request_close_settings(app);
        }
    }

    let now_recording =
        app.settings_state.recording_hotkey || app.settings_state.recording_pin_shortcut;
    if was_recording || now_recording {
        crate::shell::set_recording_shortcut(crate::shell::hwnd_from_ui(ui), now_recording);
    }

    app.settings_state.was_composing = composing || widget_ime_active;
}

#[inline(never)]
fn header_tab_pill(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    tooltip: &str,
    width: f32,
    active: bool,
) -> (bool, i32, cpui::Response) {
    let resp = ui.stack().w(width).h(26).children(|ui| {
        let resp = ui
            .canvas(width, 26)
            .focusable()
            .keys(&[Key::Enter, Key::Space, Key::Left, Key::Right])
            .rounded(5)
            .aria_role(cpui::accesskit::Role::Tab)
            .aria_label(label)
            .paint(|_| {});
        let bg = if active {
            ui_helpers::transparent()
        } else if resp.hovered() {
            palette.surface
        } else {
            ui_helpers::transparent()
        };
        // Rely solely on the focusable canvas's outer `focus_ring` (`response.ring > 0.0`)
        // for keyboard focus so mouse clicks never draw a blue box and Tab focus renders one
        // clean focus ring with no double border. Active fill/border is drawn by the sliding pill.
        let pill = ui.row().fill().px(4).center().rounded(5).bg(bg);
        pill.children(|ui| {
            let mut txt = ui
                .text(label)
                .text_size(12)
                .text_color(if active {
                    palette.foreground
                } else {
                    palette.muted
                })
                .truncate();
            if active {
                txt = txt.font_semibold();
            }
            drop(txt);
        });
        resp
    });
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if !tooltip.is_empty() {
        ui.tooltip(&resp, tooltip);
    }
    let mut step = 0;
    let mut activated = resp.clicked();
    if resp.focused() {
        if ui.take_key(Key::Enter) || ui.take_key(Key::Space) {
            activated = true;
        } else if ui.take_key(Key::Left) {
            step = -1;
        } else if ui.take_key(Key::Right) {
            step = 1;
        }
    }
    (activated, step, resp)
}

#[inline(never)]
fn render_header(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let current_page = app.settings_state.page.clamp(0, 3);
    let mut next_page = current_page;
    let saved_visible =
        app.settings_state.saved_until.is_some() && !app.settings_state.has_inline_error();
    let en = i18n::is_en();
    let tabs: [(i32, &str, &str, f32); 4] = if en {
        [
            (0, "General", "General", 64.0),
            (1, "Window", "Summon & Window", 66.0),
            (2, "DND", "Do Not Disturb", 48.0),
            (3, "Data & About", "Data & About", 94.0),
        ]
    } else {
        [
            (0, "常规", "常规", 52.0),
            (1, "呼出与窗口", "呼出与窗口", 86.0),
            (2, "勿扰", "游戏勿扰", 52.0),
            (3, "数据与关于", "数据与关于", 86.0),
        ]
    };

    ui.row()
        .w_fill()
        .h(46)
        .pl(14)
        .pr(14)
        .pt(8)
        .pb(6)
        .gap(8)
        .items_center()
        .bg(palette.navigation)
        .children(|ui| {
            // Compact 4-pill track matching `ui/app.slint` SettingsWindow header, with a
            // sliding active raised pill underneath the tabs.
            let target_x: f32 = tabs[..current_page as usize]
                .iter()
                .map(|t| t.3 + 2.0)
                .sum();
            let target_w = tabs[current_page as usize].3;
            let border_col = control_border(ui, palette);
            let prev_en = ui.local("settings_tabs_en", || en);
            ui.row()
                .h(30)
                .p(2)
                .items_center()
                .bg(palette.hover)
                .border(palette.hairline, palette.subtle_stroke)
                .rounded(7)
                .children(|ui| {
                    if prev_en != en {
                        ui.snap_length("settings_tab_x", target_x);
                        ui.snap_length("settings_tab_w", target_w);
                    }
                    let slide = crate::theme::motion_nav_slide();
                    let anim_x = ui.animate_length_with("settings_tab_x", target_x, slide);
                    let anim_w = ui.animate_length_with("settings_tab_w", target_w, slide);
                    ui.stack().h(26).children(|ui| {
                        ui.row()
                            .absolute()
                            .left(anim_x)
                            .top(0)
                            .w(anim_w)
                            .h(26)
                            .rounded(5)
                            .bg(palette.control_bg)
                            .border(palette.hairline, border_col);
                        ui.row().h(26).gap(2).items_center().children(|ui| {
                            for &(idx, label, tip, width) in &tabs {
                                let (activated, step, _) = header_tab_pill(
                                    ui,
                                    palette,
                                    label,
                                    tip,
                                    width,
                                    idx == current_page,
                                );
                                if activated {
                                    next_page = idx;
                                } else if step != 0 {
                                    next_page = (current_page + step + 4) % 4;
                                }
                            }
                        });
                    });
                });
            ui.local_mut("settings_tabs_en", || en, |v| *v = en);

            // Draggable titlebar spacer + transient "Saved" indicator.
            ui.row()
                .w(Sizing::FILL)
                .h(30)
                .pr(2)
                .gap(3)
                .justify_end()
                .items_center()
                .drag_window()
                .children(|ui| {
                    if saved_visible {
                        ui.icon(IconName::Check).size(13).text_color(palette.accent);
                        ui.text(i18n::t("已保存", "Saved"))
                            .text_size(11.5)
                            .text_color(palette.muted);
                    }
                });

            let close = i18n::t("关闭", "Close");
            if ui_helpers::chrome_icon_button(
                ui,
                palette,
                IconName::Close,
                close,
                false,
                true,
                true,
            )
            .clicked()
            {
                request_close_settings(app);
            }
        });

    if next_page != current_page {
        if next_page != 3
            && !app.settings_state.is_updating()
            && (app.settings_state.checking_update || !app.settings_state.update_version.is_empty())
        {
            logic::dismiss_update_notice(app, true);
        }
        logic::stop_recording(app);
        app.settings_state.clear_slider_drafts();
        if next_page == 0 {
            logic::refresh_autostart_warning(app);
        } else if next_page == 3 {
            logic::refresh_error_log_flag(app);
        }
        app.settings_state.page = next_page;
    }
}

// =============================================================================
// Shared Fluent Card & Row Building Blocks
// =============================================================================

fn settings_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    meta: Option<&str>,
    body: impl FnOnce(&mut Ui<'_>),
) {
    let mut body = Some(body);
    ui_helpers::section_card(ui, palette, title, meta, 0.0, 0.0, &mut |ui| {
        if let Some(body) = body.take() {
            body(ui);
        }
    });
}

fn card_divider(ui: &mut Ui<'_>, palette: &FluentPalette) {
    ui_helpers::card_divider(ui, palette);
}

fn setting_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    divider: bool,
    control: impl FnOnce(&mut Ui<'_>),
) {
    let mut control = Some(control);
    ui_helpers::setting_row(ui, palette, label, description, divider, &mut |ui| {
        if let Some(control) = control.take() {
            control(ui);
        }
    });
}

fn setting_row_210(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    divider: bool,
    control: impl FnOnce(&mut Ui<'_>),
) {
    let mut control = Some(control);
    ui_helpers::setting_row_210(ui, palette, label, description, divider, &mut |ui| {
        if let Some(control) = control.take() {
            control(ui);
        }
    });
}

/// Compact `26x28` Fluent stepper button (`−` / `+`) matching `ui/chrome.slint`'s `StepperButton`.
#[inline(never)]
fn stepper_button(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    symbol: &str,
    tooltip: &str,
    enabled: bool,
) -> bool {
    let border_col = control_border(ui, palette);
    ui.row().disabled(!enabled).children(|ui| {
        let resp = ui.stack().w(26).h(28).children(|ui| {
            let resp = ui
                .canvas(26, 28)
                .focusable()
                .keys(&[Key::Enter, Key::Space])
                .rounded(palette.radius_sm)
                .aria_role(cpui::accesskit::Role::Button)
                .aria_label(tooltip)
                .paint(|_| {});
            let hovered = enabled && resp.hovered();
            let pressed = enabled && resp.pressed();
            let bg = if !enabled {
                palette.navigation
            } else if pressed {
                palette.selection
            } else if hovered {
                palette.navigation
            } else {
                palette.control_bg
            };
            let stroke = if enabled && resp.focus_visible() {
                palette.accent
            } else if enabled {
                border_col
            } else {
                palette.subtle_stroke
            };
            ui.row()
                .fill()
                .center()
                .bg(bg)
                .border(1, stroke)
                .rounded(palette.radius_sm)
                .children(|ui| {
                    ui.text(symbol).text_size(13).text_color(if enabled {
                        palette.foreground
                    } else {
                        palette.muted
                    });
                });
            resp
        });
        if enabled && resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        if !tooltip.is_empty() {
            ui.tooltip(&resp, tooltip);
        }
        enabled && resp.clicked()
    })
}

/// `48x28` UI scale percentage box matching `ui/app.slint` (navigation bg + hairline/stroke border;
/// accent semibold text and click-to-reset when `!= 100%`, never a solid blue primary button).
#[inline(never)]
fn scale_percent_box(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    shown_scale: u16,
    applied_scale: u16,
) -> bool {
    let can_reset = applied_scale != DEFAULT_UI_SCALE_PERCENT;
    let accent_text = shown_scale != DEFAULT_UI_SCALE_PERCENT;
    let pct_text = format!("{shown_scale}%");
    let tooltip = if can_reset {
        i18n::t("点击重置为 100%", "Click to reset to 100%")
    } else {
        i18n::t("100% 默认 · Ctrl+0 重置", "100% Default · Ctrl+0 to reset")
    };
    let aria = i18n::t("重置界面大小为 100%", "Reset UI size to 100%");
    let rest_border = if can_reset {
        control_border(ui, palette)
    } else {
        palette.subtle_stroke
    };
    let resp = ui.stack().w(48).h(28).children(|ui| {
        let mut canvas = ui
            .canvas(48, 28)
            .rounded(palette.radius_sm)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(aria)
            .aria_value(&pct_text);
        if can_reset {
            canvas = canvas.focusable().keys(&[Key::Enter, Key::Space]);
        }
        let resp = canvas.paint(|_| {});
        let bg = if can_reset && resp.hovered() {
            palette.hover
        } else {
            palette.navigation
        };
        let border = if can_reset && resp.focus_visible() {
            palette.accent
        } else {
            rest_border
        };
        ui.row()
            .fill()
            .center()
            .bg(bg)
            .border(1, border)
            .rounded(palette.radius_sm)
            .children(|ui| {
                let mut txt = ui
                    .text(&pct_text)
                    .text_size(12)
                    .tabular_nums(true)
                    .text_color(if accent_text {
                        palette.accent
                    } else {
                        palette.foreground
                    });
                if accent_text {
                    txt = txt.font_semibold();
                }
                drop(txt);
            });
        resp
    });
    ui.tooltip(&resp, tooltip);
    if can_reset && resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    can_reset && resp.clicked()
}

/// `48x28` integer value box for edge strip width (`1..=12`, no `"px"` suffix).
#[inline(never)]
fn strip_width_value_box(ui: &mut Ui<'_>, palette: &FluentPalette, value: u32, enabled: bool) {
    let text = format!("{value}");
    let border_col = if enabled {
        control_border(ui, palette)
    } else {
        palette.subtle_stroke
    };
    let (_, resp) = ui
        .row()
        .w(48)
        .h(28)
        .center()
        .bg(if enabled {
            palette.control_bg
        } else {
            palette.navigation
        })
        .border(1, border_col)
        .rounded(palette.radius_sm)
        .children_with_response(|ui| {
            ui.text(&text)
                .text_size(12.5)
                .tabular_nums(true)
                .text_color(if enabled {
                    palette.foreground
                } else {
                    palette.muted
                });
        });
    ui.tooltip(&resp, i18n::t("1–12 个物理像素", "1–12 physical pixels"));
}

struct DelaySliderSpec<'a> {
    label: &'a str,
    description: Option<&'a str>,
    min: u32,
    max: u32,
    step: u32,
    default: u32,
    dec_tooltip: &'a str,
    inc_tooltip: &'a str,
    enabled: bool,
    divider: bool,
}

/// `56x28` millisecond delay value box with click/keyboard reset to default when non-default.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn delay_ms_value_box(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    shown: u32,
    applied: u32,
    min: u32,
    max: u32,
    default: u32,
    enabled: bool,
) -> bool {
    let can_reset = enabled && applied != default;
    let accent_text = enabled && shown != default;
    let text = format!("{shown} ms");
    let tooltip = if can_reset {
        if i18n::is_en() {
            format!("Click to reset to {default} ms")
        } else {
            format!("点击重置为 {default} ms")
        }
    } else if i18n::is_en() {
        format!("{min}–{max} ms (Default {default} ms)")
    } else {
        format!("{min}–{max} ms（默认 {default} ms）")
    };
    let aria = if i18n::is_en() {
        format!("Reset delay to {default} ms")
    } else {
        format!("重置延迟为 {default} ms")
    };
    let rest_border = if can_reset {
        control_border(ui, palette)
    } else {
        palette.subtle_stroke
    };
    let resp = ui.stack().w(56).h(28).children(|ui| {
        let mut canvas = ui
            .canvas(56, 28)
            .rounded(palette.radius_sm)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(&aria)
            .aria_value(&text);
        if can_reset {
            canvas = canvas.focusable().keys(&[Key::Enter, Key::Space]);
        }
        let resp = canvas.paint(|_| {});
        let bg = if can_reset && resp.hovered() {
            palette.hover
        } else {
            palette.navigation
        };
        let border = if can_reset && resp.focus_visible() {
            palette.accent
        } else {
            rest_border
        };
        ui.row()
            .fill()
            .center()
            .bg(bg)
            .border(1, border)
            .rounded(palette.radius_sm)
            .children(|ui| {
                let mut txt =
                    ui.text(&text)
                        .text_size(12)
                        .tabular_nums(true)
                        .text_color(if !enabled {
                            palette.muted
                        } else if accent_text {
                            palette.accent
                        } else {
                            palette.foreground
                        });
                if accent_text {
                    txt = txt.font_semibold();
                }
                drop(txt);
            });
        resp
    });
    ui.tooltip(&resp, &tooltip);
    if can_reset && resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    can_reset && resp.clicked()
}

/// Non-generic `210px` millisecond delay row (`88px` slider + `6px` gap + `116px` stepper group).
#[inline(never)]
fn delay_slider_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    spec: DelaySliderSpec<'_>,
    applied: u32,
    draft_slot: &mut Option<u32>,
) -> Option<u32> {
    let applied_clamped = applied.clamp(spec.min, spec.max);
    let mut draft_val = draft_slot
        .unwrap_or(applied_clamped)
        .clamp(spec.min, spec.max);
    let mut committed = None;

    setting_row_210(
        ui,
        palette,
        spec.label,
        spec.description,
        spec.divider,
        |ui| {
            let resp = ui
                .slider(&mut draft_val, spec.min..=spec.max)
                .step(spec.step)
                .w(88)
                .min_h(28)
                .aria_label(spec.label)
                .disabled(!spec.enabled)
                .response();
            if spec.enabled && resp.pressed() {
                *draft_slot = Some(draft_val);
            }
            if spec.enabled && (resp.released() || (resp.changed() && !resp.pressed())) {
                *draft_slot = None;
                if draft_val != applied_clamped {
                    committed = Some(draft_val);
                }
            } else if !spec.enabled || !resp.pressed() {
                *draft_slot = None;
            }

            let shown = draft_slot.unwrap_or(applied_clamped);
            ui.row().w(116).h(28).gap(4).items_center().children(|ui| {
                if stepper_button(
                    ui,
                    palette,
                    "−",
                    spec.dec_tooltip,
                    spec.enabled && applied_clamped > spec.min,
                ) {
                    *draft_slot = None;
                    committed = Some(logic::step_delay_ms(
                        applied_clamped,
                        -1,
                        spec.min,
                        spec.max,
                        spec.step,
                        spec.default,
                    ));
                }

                if delay_ms_value_box(
                    ui,
                    palette,
                    shown,
                    applied_clamped,
                    spec.min,
                    spec.max,
                    spec.default,
                    spec.enabled,
                ) {
                    *draft_slot = None;
                    committed = Some(spec.default);
                }

                if stepper_button(
                    ui,
                    palette,
                    "+",
                    spec.inc_tooltip,
                    spec.enabled && applied_clamped < spec.max,
                ) {
                    *draft_slot = None;
                    committed = Some(logic::step_delay_ms(
                        applied_clamped,
                        1,
                        spec.min,
                        spec.max,
                        spec.step,
                        spec.default,
                    ));
                }
            });
        },
    );

    committed
}

#[inline(never)]
fn switch_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    checked: bool,
    enabled: bool,
    divider: bool,
) -> Option<bool> {
    let mut val = checked;
    let mut toggled = None;
    setting_row(ui, palette, label, description, divider, |ui| {
        if ui
            .switch(&mut val, "")
            .aria_label(label)
            .disabled(!enabled)
            .changed()
        {
            toggled = Some(val);
        }
    });
    toggled
}

// =============================================================================
// Tab 0 — General
// =============================================================================

#[inline(never)]
fn render_general_tab(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Card 1: Appearance
    settings_card(ui, palette, i18n::t("外观", "Appearance"), None, |ui| {
        // Theme mode
        let mut theme_mode = app.settings.theme_mode.min(2);
        setting_row_210(
            ui,
            palette,
            i18n::t("外观主题", "Theme"),
            None,
            true,
            |ui| {
                if ui
                    .segmented(&mut theme_mode)
                    .w_fill()
                    .aria_label(i18n::t("外观主题", "Theme"))
                    .children(|g| {
                        g.item(0, i18n::t("自动", "Auto"));
                        g.item(1, i18n::t("浅色", "Light"));
                        g.item(2, i18n::t("深色", "Dark"));
                    })
                {
                    let mut draft = app.settings.clone();
                    draft.theme_mode = theme_mode;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            },
        );

        // Language
        let mut lang = app.settings.language.min(2);
        setting_row_210(
            ui,
            palette,
            i18n::t("界面语言", "Language"),
            None,
            true,
            |ui| {
                if ui
                    .segmented(&mut lang)
                    .w_fill()
                    .aria_label(i18n::t("界面语言", "Language"))
                    .children(|g| {
                        g.item(0, i18n::t("自动", "Auto"));
                        g.item(1, "中文");
                        g.item(2, "EN");
                    })
                {
                    let mut draft = app.settings.clone();
                    draft.language = lang;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            },
        );

        // UI Scale (80%–150%, 5% step, slider preview-on-drag & commit-on-release + -/+ + reset)
        let applied_scale = app.settings.ui_scale_percent;
        let mut draft_scale = app
            .settings_state
            .ui_scale_draft
            .unwrap_or(applied_scale)
            .clamp(UI_SCALE_UI_MIN_PERCENT, UI_SCALE_UI_MAX_PERCENT);

        setting_row_210(
            ui,
            palette,
            i18n::t("界面大小", "UI Scale"),
            None,
            true,
            |ui| {
                let slider_resp = ui
                    .slider(
                        &mut draft_scale,
                        UI_SCALE_UI_MIN_PERCENT..=UI_SCALE_UI_MAX_PERCENT,
                    )
                    .step(5)
                    .w(96)
                    .min_h(28)
                    .response();
                if slider_resp.pressed() {
                    app.settings_state.ui_scale_draft = Some(draft_scale);
                }
                if slider_resp.released() || (slider_resp.changed() && !slider_resp.pressed()) {
                    app.settings_state.ui_scale_draft = None;
                    if draft_scale != applied_scale {
                        let mut draft = app.settings.clone();
                        draft.ui_scale_percent = draft_scale;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                } else if !slider_resp.pressed() {
                    app.settings_state.ui_scale_draft = None;
                }

                let shown_scale = app.settings_state.ui_scale_draft.unwrap_or(applied_scale);
                ui.row().w(108).h(28).gap(4).items_center().children(|ui| {
                    if stepper_button(
                        ui,
                        palette,
                        "−",
                        i18n::t("缩小界面大小", "Decrease UI scale"),
                        applied_scale > UI_SCALE_UI_MIN_PERCENT,
                    ) {
                        let next = step_ui_scale_percent(applied_scale, -1);
                        let mut draft = app.settings.clone();
                        draft.ui_scale_percent = next;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }

                    if scale_percent_box(ui, palette, shown_scale, applied_scale) {
                        let mut draft = app.settings.clone();
                        draft.ui_scale_percent = DEFAULT_UI_SCALE_PERCENT;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }

                    if stepper_button(
                        ui,
                        palette,
                        "+",
                        i18n::t("放大界面大小", "Increase UI scale"),
                        applied_scale < UI_SCALE_UI_MAX_PERCENT,
                    ) {
                        let next = step_ui_scale_percent(applied_scale, 1);
                        let mut draft = app.settings.clone();
                        draft.ui_scale_percent = next;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                });
            },
        );

        // Global default view mode (used by collections without an independent override)
        let mut default_mode: u8 = if app.settings.list_view {
            if app.settings.compact_list { 3 } else { 2 }
        } else if app.settings.tile_view {
            1
        } else {
            0
        };
        setting_row_210(
            ui,
            palette,
            i18n::t("默认视图模式", "Default view mode"),
            None,
            true,
            |ui| {
                if ui
                    .segmented(&mut default_mode)
                    .w_fill()
                    .aria_label(i18n::t("默认视图模式", "Default view mode"))
                    .children(|g| {
                        g.item(0u8, i18n::t("图标", "Grid"));
                        g.item(1u8, i18n::t("平铺", "Tile"));
                        g.item(2u8, i18n::t("列表", "List"));
                        g.item(3u8, i18n::t("紧凑", "Slim"));
                    })
                {
                    let mut draft = app.settings.clone();
                    match default_mode {
                        1 => {
                            draft.list_view = false;
                            draft.tile_view = true;
                        }
                        2 => {
                            draft.list_view = true;
                            draft.compact_list = false;
                            draft.tile_view = false;
                        }
                        3 => {
                            draft.list_view = true;
                            draft.compact_list = true;
                            draft.tile_view = false;
                        }
                        _ => {
                            draft.list_view = false;
                            draft.tile_view = false;
                        }
                    }
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            },
        );

        // Global default icon size (shown when default view is icon grid)
        if default_mode == 0 {
            let mut default_icon_size = app.settings.icon_size.min(2);
            setting_row_210(
                ui,
                palette,
                i18n::t("默认图标大小", "Default icon size"),
                None,
                true,
                |ui| {
                    if ui
                        .segmented(&mut default_icon_size)
                        .w_fill()
                        .aria_label(i18n::t("默认图标大小", "Default icon size"))
                        .children(|g| {
                            g.item(0u8, i18n::t("小", "Small"));
                            g.item(1u8, i18n::t("中", "Medium"));
                            g.item(2u8, i18n::t("大", "Large"));
                        })
                    {
                        let mut draft = app.settings.clone();
                        draft.icon_size = default_icon_size;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                },
            );
        }

        // Show icon labels (icon mode)
        if let Some(v) = switch_row(
            ui,
            palette,
            i18n::t("显示图标名称（图标模式）", "Show icon labels (grid view)"),
            None,
            app.settings.show_icon_labels,
            true,
            true,
        ) {
            let mut draft = app.settings.clone();
            draft.show_icon_labels = v;
            commit(app, draft, SettingErrorTarget::Status, false);
        }

        // Waterfall mode (`hide_category_rail`)
        if let Some(v) = switch_row(
            ui,
            palette,
            i18n::t(
                "瀑布流显示（隐藏左侧分类栏）",
                "Waterfall view (hide sidebar)",
            ),
            None,
            app.settings.hide_category_rail,
            true,
            true,
        ) {
            let mut draft = app.settings.clone();
            draft.hide_category_rail = v;
            commit(app, draft, SettingErrorTarget::Status, false);
        }

        // Seamless borderless workspace (`hide_workspace_frame`)
        if let Some(v) = switch_row(
            ui,
            palette,
            i18n::t(
                "隐藏内容区边框（一体背景）",
                "Hide workspace border (seamless background)",
            ),
            None,
            app.settings.hide_workspace_frame,
            true,
            false,
        ) {
            let mut draft = app.settings.clone();
            draft.hide_workspace_frame = v;
            commit(app, draft, SettingErrorTarget::Status, false);
        }

        // Per-collection view overrides note & reset
        ui.column().w_fill().gap(8).px(14).pt(8).pb(10).children(|ui| {
            ui_helpers::text_styled(
                ui,
                i18n::t(
                    "「视图」菜单与 Ctrl+滚轮仅调整当前分类（瀑布流下为当前分组）的视图；以上默认视图模式、图标大小与图标名称为未单独设置分类的全局默认。",
                    "The View menu and Ctrl+wheel only change the current category (or group in waterfall mode); default view mode, icon size, and icon labels above apply to categories without their own override.",
                ),
                11.5,
                false,
                palette.muted,
            );
            if !app.settings.collection_views.is_empty()
                && ui
                    .button(i18n::t("重置各分类独立视图", "Reset per-category views"))
                    .outline()
                    .clicked()
            {
                let mut draft = app.settings.clone();
                draft.collection_views.clear();
                commit(app, draft, SettingErrorTarget::Status, false);
            }
        });
    });

    // Card 2: Launch & System
    settings_card(
        ui,
        palette,
        i18n::t("启动与系统", "Launch & System"),
        None,
        |ui| {
            // Launch mode
            let mut dbl = app.settings.double_click;
            setting_row_210(
                ui,
                palette,
                i18n::t("启动方式", "Launch mode"),
                None,
                true,
                |ui| {
                    if ui
                        .segmented(&mut dbl)
                        .w_fill()
                        .aria_label(i18n::t("启动方式", "Launch mode"))
                        .children(|g| {
                            g.item(false, i18n::t("单击", "Single click"));
                            g.item(true, i18n::t("双击", "Double click"));
                        })
                    {
                        let mut draft = app.settings.clone();
                        draft.double_click = dbl;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                },
            );

            // Hide after launch
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("打开项目后隐藏", "Hide after launch"),
                None,
                app.settings.hide_after_launch,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.hide_after_launch = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            // Launch on cursor screen
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "在光标所在屏幕打开目标程序",
                    "Open launched apps on cursor screen",
                ),
                Some(i18n::t(
                    "已有窗口和管理员窗口除外",
                    "Excludes existing and elevated windows",
                )),
                app.settings.launch_on_cursor_screen,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.launch_on_cursor_screen = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            // Autostart + live red mismatch warning banner
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("开机自动启动", "Launch at startup"),
                None,
                app.settings.autostart,
                true,
                false,
            ) {
                let mut draft = app.settings.clone();
                draft.autostart = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if !app.settings_state.autostart_warning.is_empty() {
                ui.row().w_fill().px(14).pb(10).children(|ui| {
                    ui.row()
                        .w_fill()
                        .px(10)
                        .py(6)
                        .gap(6)
                        .items_center()
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.danger)
                        .rounded(palette.radius_sm)
                        .children(|ui| {
                            ui.icon(IconName::Warning)
                                .size(14)
                                .text_color(palette.danger);
                            ui.text(&app.settings_state.autostart_warning)
                                .text_size(12)
                                .text_color(palette.danger)
                                .w_fill();
                        });
                });
            }
        },
    );

    // Card 3: Search & Mouse
    settings_card(
        ui,
        palette,
        i18n::t("搜索与鼠标", "Search & Mouse"),
        None,
        |ui| {
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("获焦后直接打字搜索", "Type to search when focused"),
                None,
                app.settings.type_to_search,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.type_to_search = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("显示最近使用", "Show recent items"),
                Some(i18n::t(
                    "仅保留本次运行的最近 10 项，关闭即清空",
                    "Last 10 launches this session; off clears history",
                )),
                app.settings.recent_items,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.recent_items = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("双击项目区空白添加项目", "Double-click empty space to add"),
                None,
                app.settings.double_click_add,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.double_click_add = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            let middle_reveal_enabled = !app.settings.middle_click_summon;
            let middle_reveal_desc = app.settings.middle_click_summon.then(|| {
                i18n::t(
                    "请先关闭鼠标中键呼出与隐藏",
                    "Disable middle-click summon first",
                )
            });
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("中键打开项目所在位置", "Middle-click to reveal location"),
                middle_reveal_desc,
                app.settings.middle_reveal,
                middle_reveal_enabled,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.middle_reveal = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("导航栏滚轮循环切页", "Switch tabs with scroll wheel"),
                None,
                app.settings.wheel_switch_tabs,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.wheel_switch_tabs = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            let hover_on = app.settings.hover_switch;
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("悬停切换分类", "Switch categories on hover"),
                None,
                hover_on,
                true,
                hover_on,
            ) {
                let mut draft = app.settings.clone();
                draft.hover_switch = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if hover_on {
                let applied = app.settings.hover_delay_ms;
                if let Some(next_ms) = delay_slider_row(
                    ui,
                    palette,
                    DelaySliderSpec {
                        label: i18n::t("悬停延迟", "Hover delay"),
                        description: None,
                        min: Settings::HOVER_DELAY_MIN_MS,
                        max: Settings::HOVER_DELAY_MAX_MS,
                        step: Settings::HOVER_DELAY_STEP_MS,
                        default: Settings::DEFAULT_HOVER_DELAY_MS,
                        dec_tooltip: i18n::t("缩短悬停延迟", "Decrease hover delay"),
                        inc_tooltip: i18n::t("延长悬停延迟", "Increase hover delay"),
                        enabled: true,
                        divider: false,
                    },
                    applied,
                    &mut app.settings_state.hover_delay_draft,
                ) {
                    let mut draft = app.settings.clone();
                    draft.hover_delay_ms = next_ms;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            } else {
                app.settings_state.hover_delay_draft = None;
            }
        },
    );
}

// =============================================================================
// Tab 1 — Summon & Window
// =============================================================================

fn should_show_unregistered_hotkey_warning(
    hotkey_enabled: bool,
    policy_allows: bool,
    recording_any: bool,
    registration_failed: bool,
) -> bool {
    hotkey_enabled && policy_allows && !recording_any && registration_failed
}

#[inline(never)]
fn render_summon_window_tab(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Card 1: Keyboard Summon
    settings_card(
        ui,
        palette,
        i18n::t("键盘呼出", "Keyboard Summon"),
        None,
        |ui| {
            let recording_any = app.settings_state.recording_hotkey
                || app.settings_state.recording_pin_shortcut
                || app.editor_state.recording_keystroke;
            let show_warning = !app.settings_state.hotkey_error.is_empty()
                || should_show_unregistered_hotkey_warning(
                    app.settings.hotkey_enabled,
                    app.policy.hotkey_enabled(),
                    recording_any,
                    app.hotkey
                        .as_ref()
                        .is_some_and(|hk| hk.is_registration_failed()),
                );
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("启用呼出热键", "Enable global hotkey"),
                None,
                app.settings.hotkey_enabled,
                true,
                app.settings.hotkey_enabled || show_warning,
            ) {
                let mut draft = app.settings.clone();
                draft.hotkey_enabled = v;
                if !v {
                    logic::stop_recording(app);
                }
                commit(app, draft, SettingErrorTarget::Hotkey, v);
            }

            if app.settings.hotkey_enabled {
                let recording = app.settings_state.recording_hotkey;
                let rec_label = if recording {
                    i18n::t("按组合键 · Esc", "Press keys · Esc").to_string()
                } else {
                    app.settings.hotkey.clone()
                };
                setting_row_210(
                    ui,
                    palette,
                    i18n::t("呼出热键", "Global hotkey"),
                    None,
                    show_warning,
                    |ui| {
                        let rec_btn = ui.button(&rec_label).w(128);
                        let rec_btn = if recording {
                            rec_btn.primary()
                        } else {
                            rec_btn.outline()
                        };
                        if rec_btn.clicked() {
                            logic::begin_recording(app, false);
                        }
                        if ui
                            .button(i18n::t("恢复默认", "Reset"))
                            .outline()
                            .w(76)
                            .clicked()
                        {
                            logic::stop_recording(app);
                            let mut draft = app.settings.clone();
                            draft.hotkey = hotkey::DEFAULT.to_string();
                            commit(app, draft, SettingErrorTarget::Hotkey, true);
                        }
                    },
                );
            }

            if !app.settings_state.hotkey_error.is_empty() {
                ui.row().w_fill().px(14).py(4).children(|ui| {
                    ui.text(&app.settings_state.hotkey_error)
                        .text_size(12)
                        .text_color(palette.danger)
                        .w_fill();
                });
            } else if should_show_unregistered_hotkey_warning(
                app.settings.hotkey_enabled,
                app.policy.hotkey_enabled(),
                recording_any,
                app.hotkey
                    .as_ref()
                    .is_some_and(|hk| hk.is_registration_failed()),
            ) {
                ui.row()
                    .w_fill()
                    .px(14)
                    .py(4)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        ui.text(i18n::t(
                            "当前呼出热键未注册，可能已被其他程序占用。",
                            "Global hotkey is not registered; it may be occupied by another app.",
                        ))
                        .text_size(12)
                        .text_color(palette.danger)
                        .w_fill();
                        if ui
                            .button(i18n::t("重试", "Retry"))
                            .outline()
                            .small()
                            .clicked()
                        {
                            commit(app, app.settings.clone(), SettingErrorTarget::Hotkey, true);
                        }
                    });
            }
        },
    );

    // Card 2: Mouse Summon
    settings_card(
        ui,
        palette,
        i18n::t("鼠标呼出", "Mouse Summon"),
        None,
        |ui| {
            let mid_on = app.settings.middle_click_summon;
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("鼠标中键呼出与隐藏", "Middle-click summon"),
                None,
                mid_on,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.middle_click_summon = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if mid_on {
                let mut long_press = app.settings.middle_click_long_press;
                setting_row_210(
                    ui,
                    palette,
                    i18n::t("触发方式", "Trigger mode"),
                    None,
                    true,
                    |ui| {
                        if ui
                            .segmented(&mut long_press)
                            .w_fill()
                            .aria_label(i18n::t("触发方式", "Trigger mode"))
                            .children(|g| {
                                g.item(true, i18n::t("长按（推荐）", "Long press"));
                                g.item(false, i18n::t("单击", "Click"));
                            })
                        {
                            let mut draft = app.settings.clone();
                            draft.middle_click_long_press = long_press;
                            commit(app, draft, SettingErrorTarget::Status, false);
                        }
                    },
                );

                let mut scope = app.settings.middle_click_scope.min(1);
                setting_row_210(
                    ui,
                    palette,
                    i18n::t("生效范围", "Scope"),
                    None,
                    true,
                    |ui| {
                        if ui
                            .segmented(&mut scope)
                            .w_fill()
                            .aria_label(i18n::t("生效范围", "Scope"))
                            .children(|g| {
                                g.item(
                                    Settings::MIDDLE_CLICK_SCOPE_GLOBAL,
                                    i18n::t("全局", "Anywhere"),
                                );
                                g.item(
                                    Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
                                    i18n::t("桌面与任务栏", "Desktop"),
                                );
                            })
                        {
                            let mut draft = app.settings.clone();
                            draft.middle_click_scope = scope;
                            commit(app, draft, SettingErrorTarget::Status, false);
                        }
                    },
                );
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "双击桌面空白处呼出与隐藏",
                    "Double-click blank desktop to summon",
                ),
                Some(i18n::t(
                    "仅在桌面空白处生效，不影响双击打开桌面图标",
                    "Only on blank desktop space; desktop icons work normally",
                )),
                app.settings.double_click_desktop_summon,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.double_click_desktop_summon = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "双击任务栏空白处呼出与隐藏",
                    "Double-click blank taskbar to summon",
                ),
                Some(i18n::t(
                    "仅在任务栏空白处生效，不影响任务栏按钮与托盘",
                    "Only on blank taskbar space; taskbar buttons and tray work normally",
                )),
                app.settings.double_click_taskbar_summon,
                true,
                false,
            ) {
                let mut draft = app.settings.clone();
                draft.double_click_taskbar_summon = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }
        },
    );

    // Card 3: Summon Position & Edge Docking
    settings_card(
        ui,
        palette,
        i18n::t("呼出位置与贴边收纳", "Summon Position & Edge Docking"),
        None,
        |ui| {
            let mut summon_pos = app.settings.effective_summon_position();
            setting_row_210(
                ui,
                palette,
                i18n::t("呼出位置", "Summon position"),
                None,
                true,
                |ui| {
                    if ui
                        .segmented(&mut summon_pos)
                        .w_fill()
                        .aria_label(i18n::t("呼出位置", "Summon position"))
                        .children(|g| {
                            g.item(
                                Settings::SUMMON_POSITION_REMEMBER,
                                i18n::t("上次位置", "Last"),
                            );
                            g.item(
                                Settings::SUMMON_POSITION_CURSOR_SCREEN,
                                i18n::t("屏幕居中", "Center"),
                            );
                            g.item(
                                Settings::SUMMON_POSITION_AT_CURSOR,
                                i18n::t("跟随光标", "Cursor"),
                            );
                        })
                    {
                        let mut draft = app.settings.clone();
                        draft.summon_position = Some(summon_pos);
                        draft.summon_at_cursor = summon_pos == Settings::SUMMON_POSITION_AT_CURSOR;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                },
            );

            let edge_on = app.settings.effective_edge_hide();
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("边缘与四角自动收纳", "Edge & corner auto-hide"),
                None,
                edge_on,
                true,
                edge_on,
            ) {
                let mut draft = app.settings.clone();
                draft.edge_hide = v;
                draft.legacy_corner_enabled = false;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if edge_on {
                if let Some(v) = switch_row(
                    ui,
                    palette,
                    i18n::t("保持贴边/四角收纳位置", "Keep docked edge/corner position"),
                    Some(i18n::t(
                        "呼出可居中或跟随光标，隐藏后回到原收纳边/角；手动拖离或重停靠时更新",
                        "Summon to center/cursor and return to saved edge/corner on hide; manual drag updates it",
                    )),
                    app.settings.keep_dock_on_summon,
                    true,
                    true,
                ) {
                    let mut draft = app.settings.clone();
                    draft.keep_dock_on_summon = v;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

                let strip_vis = app.settings.edge_strip_visible;
                if let Some(v) = switch_row(
                    ui,
                    palette,
                    i18n::t("显示露边", "Show edge strip"),
                    None,
                    strip_vis,
                    true,
                    true,
                ) {
                    let mut draft = app.settings.clone();
                    draft.edge_strip_visible = v;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

                let strip_desc = if app.settings.edge_hover_reveal {
                    i18n::t(
                        "物理像素；关闭后悬停边缘仍可展开",
                        "Physical px; hover expands when off",
                    )
                } else {
                    i18n::t(
                        "物理像素；关闭悬停呼出时仅作停靠提示",
                        "Physical px; dock indicator when hover reveal is off",
                    )
                };
                let applied_width = app.settings.edge_strip_width_px.clamp(1, 12);
                let mut draft_width = app
                    .settings_state
                    .strip_width_draft
                    .unwrap_or(applied_width)
                    .clamp(1, 12);
                setting_row_210(
                    ui,
                    palette,
                    i18n::t("露边宽度", "Strip width"),
                    Some(strip_desc),
                    true,
                    |ui| {
                        let resp = ui
                            .slider(&mut draft_width, 1u32..=12u32)
                            .step(1)
                            .w(96)
                            .min_h(28)
                            .disabled(!strip_vis)
                            .response();
                        if resp.pressed() {
                            app.settings_state.strip_width_draft = Some(draft_width);
                        }
                        if resp.released() || (resp.changed() && !resp.pressed()) {
                            app.settings_state.strip_width_draft = None;
                            if draft_width != applied_width {
                                let mut draft = app.settings.clone();
                                draft.edge_strip_width_px = draft_width;
                                commit(app, draft, SettingErrorTarget::Status, false);
                            }
                        } else if !resp.pressed() {
                            app.settings_state.strip_width_draft = None;
                        }
                        let shown_w = app
                            .settings_state
                            .strip_width_draft
                            .unwrap_or(applied_width);
                        ui.row().w(108).h(28).gap(4).items_center().children(|ui| {
                            if stepper_button(
                                ui,
                                palette,
                                "−",
                                i18n::t("减小露边宽度", "Decrease strip width"),
                                strip_vis && applied_width > 1,
                            ) {
                                let mut draft = app.settings.clone();
                                draft.edge_strip_width_px = applied_width.saturating_sub(1).max(1);
                                commit(app, draft, SettingErrorTarget::Status, false);
                            }
                            strip_width_value_box(ui, palette, shown_w, strip_vis);
                            if stepper_button(
                                ui,
                                palette,
                                "+",
                                i18n::t("增大露边宽度", "Increase strip width"),
                                strip_vis && applied_width < 12,
                            ) {
                                let mut draft = app.settings.clone();
                                draft.edge_strip_width_px = (applied_width + 1).min(12);
                                commit(app, draft, SettingErrorTarget::Status, false);
                            }
                        });
                    },
                );

                // Dedicated hover reveal switch paired with continuous delay slider (`0..=1000 ms`, 20 ms step).
                let hover_reveal = app.settings.edge_hover_reveal;
                if let Some(v) = switch_row(
                    ui,
                    palette,
                    i18n::t("悬停边缘呼出", "Hover to reveal"),
                    Some(i18n::t(
                        "关闭后仅通过热键、中键或托盘主动呼出",
                        "When off, summon manually via hotkey, middle-click, or tray",
                    )),
                    hover_reveal,
                    true,
                    true,
                ) {
                    let mut draft = app.settings.clone();
                    draft.edge_hover_reveal = v;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

                let applied_reveal = app.settings.edge_reveal_delay_ms;
                if let Some(next_ms) = delay_slider_row(
                    ui,
                    palette,
                    DelaySliderSpec {
                        label: i18n::t("悬停呼出延迟", "Hover reveal delay"),
                        description: None,
                        min: Settings::EDGE_REVEAL_DELAY_MIN_MS,
                        max: Settings::EDGE_REVEAL_DELAY_MAX_MS,
                        step: Settings::EDGE_REVEAL_DELAY_STEP_MS,
                        default: Settings::DEFAULT_EDGE_REVEAL_DELAY_MS,
                        dec_tooltip: i18n::t("缩短悬停呼出延迟", "Decrease reveal delay"),
                        inc_tooltip: i18n::t("延长悬停呼出延迟", "Increase reveal delay"),
                        enabled: hover_reveal,
                        divider: true,
                    },
                    applied_reveal,
                    &mut app.settings_state.edge_reveal_delay_draft,
                ) {
                    let mut draft = app.settings.clone();
                    draft.edge_reveal_delay_ms = next_ms;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

                // Collapse delay slider (`100..=2000 ms`, 50 ms step).
                let applied_collapse = app.settings.edge_collapse_delay_ms;
                if let Some(next_ms) = delay_slider_row(
                    ui,
                    palette,
                    DelaySliderSpec {
                        label: i18n::t("收起延迟", "Collapse delay"),
                        description: None,
                        min: Settings::EDGE_COLLAPSE_DELAY_MIN_MS,
                        max: Settings::EDGE_COLLAPSE_DELAY_MAX_MS,
                        step: Settings::EDGE_COLLAPSE_DELAY_STEP_MS,
                        default: Settings::DEFAULT_EDGE_COLLAPSE_DELAY_MS,
                        dec_tooltip: i18n::t("缩短收起延迟", "Decrease collapse delay"),
                        inc_tooltip: i18n::t("延长收起延迟", "Increase collapse delay"),
                        enabled: true,
                        divider: false,
                    },
                    applied_collapse,
                    &mut app.settings_state.edge_collapse_delay_draft,
                ) {
                    let mut draft = app.settings.clone();
                    draft.edge_collapse_delay_ms = next_ms;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            } else {
                app.settings_state.strip_width_draft = None;
                app.settings_state.edge_reveal_delay_draft = None;
                app.settings_state.edge_collapse_delay_draft = None;
            }
        },
    );

    // Card 3: Window & Pin
    settings_card(
        ui,
        palette,
        i18n::t("窗口与固定", "Window & Pin"),
        None,
        |ui| {
            // Always on top (persisted independently in local_state, uses platform::topmost only)
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("窗口始终置顶", "Always on top"),
                None,
                app.saved_window.always_on_top,
                true,
                true,
            ) {
                app.defer_control(move |app, ctrl| {
                    logic::apply_keep_topmost(app, ctrl, v);
                });
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("失去焦点时隐藏", "Hide on focus loss"),
                None,
                app.settings.hide_on_focus_loss,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.hide_on_focus_loss = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("启用临时固定快捷键", "Enable pin shortcut"),
                None,
                app.settings.pin_shortcut_enabled,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.pin_shortcut_enabled = v;
                if !v {
                    logic::stop_recording(app);
                }
                commit(app, draft, SettingErrorTarget::PinShortcut, false);
            }

            if app.settings.pin_shortcut_enabled {
                let recording = app.settings_state.recording_pin_shortcut;
                let rec_label = if recording {
                    i18n::t("按按键 · Esc", "Press key · Esc").to_string()
                } else {
                    app.settings.pin_shortcut.clone()
                };
                setting_row_210(
                    ui,
                    palette,
                    i18n::t("固定快捷键", "Pin shortcut"),
                    None,
                    true,
                    |ui| {
                        let rec_btn = ui.button(&rec_label).w(128);
                        let rec_btn = if recording {
                            rec_btn.primary()
                        } else {
                            rec_btn.outline()
                        };
                        if rec_btn.clicked() {
                            logic::begin_recording(app, true);
                        }
                        if ui
                            .button(i18n::t("恢复默认", "Reset"))
                            .outline()
                            .w(76)
                            .clicked()
                        {
                            logic::stop_recording(app);
                            app.settings_state.pin_shortcut_error.clear();
                            let mut draft = app.settings.clone();
                            draft.pin_shortcut = hotkey::DEFAULT_PIN.to_string();
                            commit(app, draft, SettingErrorTarget::PinShortcut, false);
                        }
                    },
                );
            }

            if !app.settings_state.pin_shortcut_error.is_empty() {
                ui.row().w_fill().px(14).py(4).children(|ui| {
                    ui.text(&app.settings_state.pin_shortcut_error)
                        .text_size(12)
                        .text_color(palette.danger)
                        .w_fill();
                });
                card_divider(ui, palette);
            }

            setting_row_210(
                ui,
                palette,
                i18n::t("主窗口位置", "Main window position"),
                None,
                false,
                |ui| {
                    if ui
                        .button(i18n::t("恢复窗口位置", "Restore window position"))
                        .outline()
                        .w(210)
                        .clicked()
                    {
                        app.events
                            .send(AppEvent::UiCommand(UiCommand::RestoreMainPosition));
                    }
                },
            );
        },
    );
}

// =============================================================================
// Tab 2 — Do Not Disturb
// =============================================================================

#[inline(never)]
fn render_dnd_tab(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    composing_blocked: bool,
) -> bool {
    let mut ime_active = false;
    // Card 1: Protection policy
    settings_card(
        ui,
        palette,
        i18n::t("保护策略", "Protection"),
        None,
        |ui| {
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("全屏保护", "Fullscreen protection"),
                None,
                app.settings.fullscreen_protection,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.fullscreen_protection = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            // Pause Game DND (session-only, synced with tray & DisplayPolicy)
            let bypass = app.policy.bypass();
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("暂停游戏勿扰", "Pause Game DND"),
                Some(i18n::t(
                    "仅本次运行有效，退出后自动恢复",
                    "This session only; resumes automatically on exit",
                )),
                bypass,
                true,
                true,
            ) && v != bypass
            {
                app.defer_control(|app, ctrl| {
                    app.toggle_protection_bypass(ctrl);
                });
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("记录保护判定", "Record protection log"),
                Some(i18n::t(
                    "写入数据目录 protection-log.csv，分享前请检查本地路径",
                    "Writes protection-log.csv in data folder; check paths before sharing",
                )),
                app.settings.protection_log,
                true,
                false,
            ) {
                let mut draft = app.settings.clone();
                draft.protection_log = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }
        },
    );

    // Card 2: Strict protected apps (up to 100 entries)
    let count_meta = format!(
        "{} / {}",
        app.settings.protected_apps.len(),
        logic::MAX_PROTECTED_APPS
    );
    settings_card(
        ui,
        palette,
        i18n::t("严格保护程序", "Strict Protected Apps"),
        Some(&count_meta),
        |ui| {
            let mut add_submitted = false;
            let mut browse_clicked = false;

            ui.column().w_fill().px(14).py(10).gap(8).children(|ui| {
                ui.text(i18n::t(
                    "前台命中任一路径即进入严格保护并卸载中键钩子（相对路径从数据目录解析）",
                    "Matching foreground apps enter strict DND and unhook middle-click (relative paths resolve from data folder)",
                ))
                .text_size(11.5)
                .text_color(palette.muted);

                ui.row().w_fill().h(28).gap(6).items_center().children(|ui| {
                    let input_resp = ui
                        .text_input(&mut app.settings_state.protected_input)
                        .placeholder(i18n::t(
                            "输入程序完整路径或相对路径",
                            "Enter full or relative executable path",
                        ))
                        .w_fill()
                        .response();
                    let field_ime = ui
                        .ime_on(&input_resp)
                        .is_some_and(|ime| !ime.preedit().is_empty());
                    ime_active |= field_ime;
                    if input_resp.submitted() && !composing_blocked && !field_ime {
                        add_submitted = true;
                    }
                    if ui
                        .button(i18n::t("添加", "Add"))
                        .outline()
                        .w(60)
                        .clicked()
                    {
                        add_submitted = true;
                    }
                    let browse_tip = i18n::t("浏览程序文件…", "Browse executable…");
                    if ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Folder,
                        browse_tip,
                        false,
                        false,
                        true,
                    )
                    .clicked()
                    {
                        browse_clicked = true;
                    }
                });

                if !app.settings_state.protected_error.is_empty() {
                    ui.text(&app.settings_state.protected_error)
                        .text_size(12)
                        .text_color(palette.danger);
                }
            });

            if add_submitted {
                let raw = app.settings_state.protected_input.clone();
                logic::add_protected_app(app, raw, true);
            }
            if browse_clicked {
                logic::open_protected_app_dialog(app);
            }

            card_divider(ui, palette);

            if app.settings.protected_apps.is_empty() {
                ui.row().w_fill().px(14).py(10).children(|ui| {
                    ui.text(i18n::t(
                        "尚未添加严格保护的程序",
                        "No strict protected apps added",
                    ))
                    .text_size(12)
                    .text_color(palette.muted);
                });
            } else {
                let mut remove_idx = None;
                ui.column()
                    .w_fill()
                    .pl(8)
                    .pr(14)
                    .py(6)
                    .gap(2)
                    .children(|ui| {
                        for (idx, path) in app.settings.protected_apps.iter().enumerate() {
                            ui.key(("protected_app", idx), |ui| {
                                ui.row()
                                    .w_fill()
                                    .h(28)
                                    .pl(6)
                                    .pr(0)
                                    .gap(6)
                                    .items_center()
                                    .rounded(palette.radius_sm)
                                    .bg(ui_helpers::transparent())
                                    .hover(|s| s.bg(palette.hover))
                                    .children(|ui| {
                                        let text_resp = ui
                                            .text(path)
                                            .text_size(12)
                                            .text_color(palette.foreground)
                                            .w_fill()
                                            .truncate()
                                            .response();
                                        ui.tooltip(&text_resp, path);

                                        let rm_tip =
                                            format!("{}{path}", i18n::t("移除 ", "Remove "));
                                        if ui_helpers::chrome_icon_button(
                                            ui,
                                            palette,
                                            IconName::Close,
                                            &rm_tip,
                                            false,
                                            false,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                    });
                            });
                        }
                    });
                if let Some(idx) = remove_idx {
                    logic::remove_protected_app(app, idx);
                }
            }
        },
    );
    ime_active
}

// =============================================================================
// Tab 3 — Data & About
// =============================================================================

#[inline(never)]
fn render_data_about_tab(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Card 1: Data & Backup
    settings_card(
        ui,
        palette,
        i18n::t("数据与备份", "Data & Backup"),
        None,
        |ui| {
            let data_path = paths::normal_path(&app.data_dir)
                .to_string_lossy()
                .into_owned();
            setting_row_210(
                ui,
                palette,
                i18n::t("数据目录", "Data folder"),
                None,
                true,
                |ui| {
                    let (_, pill_resp) = ui
                        .row()
                        .w(176)
                        .h(28)
                        .px(8)
                        .items_center()
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_sm)
                        .children_with_response(|ui| {
                            ui.text(&data_path)
                                .text_size(12)
                                .text_color(palette.muted)
                                .w_fill()
                                .truncate();
                        });
                    ui.tooltip(&pill_resp, &data_path);

                    let open_tip = i18n::t("打开数据目录", "Open data folder");
                    if ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Folder,
                        open_tip,
                        false,
                        false,
                        true,
                    )
                    .clicked()
                    {
                        app.events.send(AppEvent::UiCommand(UiCommand::OpenDataDir));
                    }
                },
            );

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "新增项目优先使用相对路径",
                    "Prefer relative paths for new items",
                ),
                None,
                app.settings.relative_paths,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.relative_paths = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            let mut start_backup = false;
            let mut start_restore = false;
            let mut start_import = false;
            let mut open_err_log = false;
            let has_error_log = app.settings_state.has_error_log;
            let dialog_busy = app.file_dialog_open() || app.is_data_import_busy();

            ui.row().w_fill().px(14).py(7).gap(8).children(|ui| {
                if ui
                    .button(i18n::t("备份数据库", "Backup database"))
                    .outline()
                    .w_fill()
                    .disabled(dialog_busy)
                    .clicked()
                {
                    start_backup = true;
                }
                if ui
                    .button(i18n::t("恢复备份", "Restore backup"))
                    .outline()
                    .w_fill()
                    .disabled(dialog_busy)
                    .clicked()
                {
                    start_restore = true;
                }
                if has_error_log
                    && ui
                        .button(i18n::t("查看错误日志", "View error log"))
                        .outline()
                        .w_fill()
                        .clicked()
                {
                    open_err_log = true;
                }
            });

            ui.row().w_fill().px(14).pb(7).gap(8).children(|ui| {
                if ui
                    .button(i18n::t("导入数据", "Import data"))
                    .outline()
                    .w_fill()
                    .disabled(dialog_busy)
                    .clicked()
                {
                    start_import = true;
                }
            });

            if start_backup {
                logic::open_backup_dialog(app);
            }
            if start_restore {
                logic::open_restore_dialog(app);
            }
            if start_import {
                app.events.send(AppEvent::UiCommand(UiCommand::OpenImport));
            }
            if open_err_log {
                if let Some(path) = diagnostics::error_log_path().filter(|p| p.exists()) {
                    let sink = app.events.clone();
                    std::thread::spawn(move || {
                        if let Err(err) = platform::reveal_file(&path) {
                            sink.send(AppEvent::Callback(Box::new(move |app| {
                                app.settings_state.status = err;
                            })));
                        }
                    });
                } else {
                    app.settings_state.has_error_log = false;
                }
            }
        },
    );

    // Card 2: About
    settings_card(ui, palette, i18n::t("关于", "About"), None, |ui| {
        let mut check_updates_clicked = false;
        let mut start_update_clicked = false;
        let mut cancel_update_clicked = false;
        let mut open_release_clicked = false;
        let mut dismiss_update_clicked = false;
        let mut open_url: Option<&'static str> = None;
        let mut copy_env_clicked = false;
        let mut open_legal_tab: Option<i32> = None;

        // App logo + title + version badge + Check updates button
        let logo = app_logo_bitmap();
        ui.column()
            .w_fill()
            .px(14)
            .pt(8)
            .pb(7)
            .gap(7)
            .children(|ui| {
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    if let Some(bmp) = &logo {
                        ui.image(bmp).size(32.0, 32.0);
                    } else {
                        ui.icon(IconName::Rocket)
                            .size(24)
                            .text_color(palette.accent);
                    }
                    ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                        ui.row().gap(6).items_center().children(|ui| {
                            ui.text("Raptim")
                                .text_size(15)
                                .font_semibold()
                                .text_color(palette.foreground);
                            ui.row()
                                .h(19)
                                .px(6)
                                .items_center()
                                .bg(palette.navigation)
                                .border(palette.hairline, palette.stroke)
                                .rounded(4)
                                .children(|ui| {
                                    ui.text(format!("v{}", env!("CARGO_PKG_VERSION")))
                                        .text_size(11)
                                        .text_color(palette.muted);
                                });
                        });
                        ui.text(i18n::t(
                            "面向 Windows 的轻量本地启动器",
                            "Lightweight local launcher for Windows",
                        ))
                        .text_size(11.5)
                        .text_color(palette.muted)
                        .truncate();
                    });

                    let is_updating = app.settings_state.is_updating();
                    let check_label = if app.settings_state.checking_update {
                        i18n::t("检查中…", "Checking…")
                    } else if is_updating {
                        i18n::t("更新中…", "Updating…")
                    } else {
                        i18n::t("检查更新", "Check for updates")
                    };
                    if ui
                        .button(check_label)
                        .outline()
                        .disabled(is_updating)
                        .loading(app.settings_state.checking_update)
                        .clicked()
                    {
                        check_updates_clicked = true;
                    }
                });

                // In-place update progress card or transient update notice banner
                if app.settings_state.is_updating() {
                    let phase = app.settings_state.update_install;
                    let phase_text = logic::format_update_phase(phase);
                    let ratio = phase.progress_ratio().clamp(0.0, 1.0);
                    let can_cancel = phase.can_cancel();
                    ui.column()
                        .w_fill()
                        .px(10)
                        .py(7)
                        .gap(6)
                        .bg(palette.selection)
                        .border(palette.hairline, palette.accent)
                        .rounded(palette.radius_md)
                        .children(|ui| {
                            ui.row().w_fill().gap(6).items_center().children(|ui| {
                                ui.text(&phase_text)
                                    .text_size(12)
                                    .font_semibold()
                                    .text_color(palette.foreground)
                                    .w_fill()
                                    .truncate();
                                if ui
                                    .button(i18n::t("取消", "Cancel"))
                                    .outline()
                                    .small()
                                    .disabled(!can_cancel)
                                    .clicked()
                                    && can_cancel
                                {
                                    cancel_update_clicked = true;
                                }
                            });
                            ui.row()
                                .w_fill()
                                .h(4)
                                .rounded(2)
                                .bg(palette.subtle_stroke)
                                .overflow_hidden()
                                .children(|ui| {
                                    if ratio > 0.0 {
                                        ui.row()
                                            .w(Sizing::Percent(ratio))
                                            .h(4)
                                            .rounded(2)
                                            .bg(palette.accent);
                                    }
                                });
                        });
                } else if !app.settings_state.update_version.is_empty() {
                    let can_in_place = app
                        .settings_state
                        .update_release
                        .as_ref()
                        .is_some_and(platform::ReleaseInfo::can_in_place_update);
                    let pkg_size = app
                        .settings_state
                        .update_release
                        .as_ref()
                        .map_or(0, |r| r.package_size);
                    ui.row()
                        .w_fill()
                        .pl(10)
                        .pr(4)
                        .py(4)
                        .gap(6)
                        .items_center()
                        .bg(palette.selection)
                        .border(palette.hairline, palette.accent)
                        .rounded(palette.radius_md)
                        .children(|ui| {
                            let msg = if pkg_size > 0 {
                                format!(
                                    "{}{} · {:.1} MiB",
                                    i18n::t("发现新版本：v", "New release: v"),
                                    app.settings_state.update_version,
                                    (pkg_size as f64) / (1024.0 * 1024.0)
                                )
                            } else {
                                format!(
                                    "{}{}",
                                    i18n::t("发现新版本：v", "New release: v"),
                                    app.settings_state.update_version
                                )
                            };
                            ui.text(&msg)
                                .text_size(12)
                                .font_semibold()
                                .text_color(palette.foreground)
                                .w_fill()
                                .truncate();
                            if can_in_place {
                                if ui
                                    .button(i18n::t("立即更新", "Update now"))
                                    .primary()
                                    .small()
                                    .clicked()
                                {
                                    start_update_clicked = true;
                                }
                                if ui
                                    .button(i18n::t("下载页", "Release"))
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    open_release_clicked = true;
                                }
                            } else if ui
                                .button(i18n::t("前往下载", "Download"))
                                .primary()
                                .small()
                                .clicked()
                            {
                                open_release_clicked = true;
                            }
                            let dismiss_tip = i18n::t("关闭提示", "Dismiss");
                            if ui_helpers::chrome_icon_button(
                                ui,
                                palette,
                                IconName::Close,
                                dismiss_tip,
                                false,
                                false,
                                true,
                            )
                            .clicked()
                            {
                                dismiss_update_clicked = true;
                            }
                        });
                }

                // External links + Copy env info
                ui.row().w_fill().gap(6).children(|ui| {
                    if ui.button("GitHub").outline().w_fill().clicked() {
                        open_url = Some(URL_REPO);
                    }
                    if ui
                        .button(i18n::t("反馈问题", "Issues"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        open_url = Some(URL_ISSUES);
                    }
                    if ui
                        .button(i18n::t("更新日志", "Changelog"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        open_url = Some(URL_CHANGELOG);
                    }
                    if ui
                        .button(i18n::t("复制环境", "Copy env"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        copy_env_clicked = true;
                    }
                });
            });

        card_divider(ui, palette);

        // License & Third-Party modals row (`210px` right group matching setting rows)
        ui.row()
            .w_fill()
            .px(14)
            .py(7)
            .gap(8)
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                    ui.text("Apache-2.0")
                        .text_size(12.5)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.text("Copyright (C) 2026 KHWLGH")
                        .text_size(11)
                        .text_color(palette.muted)
                        .truncate();
                });
                ui.row().w(210).gap(6).items_center().children(|ui| {
                    if ui
                        .button(i18n::t("许可证", "License"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        open_legal_tab = Some(0);
                    }
                    if ui
                        .button(i18n::t("第三方组件", "Third-party"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        open_legal_tab = Some(1);
                    }
                });
            });

        card_divider(ui, palette);

        // Clean flat 2-column Rust + CPUI (Apache-2.0) attribution footer (transparent at rest,
        // centered vertical hairline divider, hover -> `palette.hover`, NO nested bordered boxes).
        let brand_edge = (32.0 * ui.scale_factor().max(1.0))
            .round()
            .clamp(32.0, 128.0) as u32;
        let rust_logo = rust_logo_bitmap(color_to_rgb(palette.foreground), brand_edge);
        let cpui_logo = cpui_logo_bitmap(palette.dark, brand_edge);

        ui.row()
            .w_fill()
            .h(100)
            .px(6)
            .py(4)
            .gap(6)
            .items_center()
            .children(|ui| {
                let (_, rust_resp) = ui
                    .column()
                    .w(Sizing::FILL)
                    .h_fill()
                    .p(8)
                    .gap(4)
                    .center()
                    .rounded(palette.radius_md)
                    .bg(ui_helpers::transparent())
                    .hover(|s| s.bg(palette.hover))
                    .children_with_response(|ui| {
                        if let Some(bmp) = &rust_logo {
                            ui.image(bmp).size(32.0, 32.0);
                        } else {
                            ui.icon(IconName::Terminal)
                                .size(24)
                                .text_color(palette.foreground);
                        }
                        ui.text(format!("Rust {}", logic::rust_version()))
                            .text_size(12)
                            .font_semibold()
                            .text_color(palette.foreground);
                        ui.text("rust-lang.org")
                            .text_size(11)
                            .text_color(palette.muted)
                            .truncate();
                    });
                ui.tooltip(&rust_resp, URL_RUST);
                if rust_resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if rust_resp.clicked() {
                    open_url = Some(URL_RUST);
                }

                ui.column()
                    .w(palette.hairline)
                    .h(68)
                    .bg(palette.subtle_stroke);

                let (_, cpui_resp) = ui
                    .column()
                    .w(Sizing::FILL)
                    .h_fill()
                    .p(8)
                    .gap(4)
                    .center()
                    .rounded(palette.radius_md)
                    .bg(ui_helpers::transparent())
                    .hover(|s| s.bg(palette.hover))
                    .children_with_response(|ui| {
                        if let Some(bmp) = &cpui_logo {
                            ui.image(bmp).size(32.0, 32.0);
                        } else {
                            ui.icon(IconName::Sparkle)
                                .size(24)
                                .text_color(palette.accent);
                        }
                        ui.text("CPUI 0.4.0")
                            .text_size(12)
                            .font_semibold()
                            .text_color(palette.foreground);
                        ui.text("Apache-2.0 · CPU Renderer")
                            .text_size(11)
                            .text_color(palette.muted)
                            .truncate();
                    });
                ui.tooltip(&cpui_resp, URL_CPUI);
                if cpui_resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if cpui_resp.clicked() {
                    open_url = Some(URL_CPUI);
                }
            });

        if check_updates_clicked {
            logic::start_update_check(app);
        }
        if start_update_clicked {
            logic::start_in_place_update(app);
        }
        if cancel_update_clicked {
            logic::cancel_in_place_update(app);
        }
        if open_release_clicked && let Some(url) = app.settings_state.update_release_url.clone() {
            logic::dismiss_update_notice(app, false);
            logic::open_external_url(app, url);
        }
        if dismiss_update_clicked {
            logic::dismiss_update_notice(app, true);
        }
        if let Some(url) = open_url {
            logic::open_external_url(app, url.to_string());
        }
        if copy_env_clicked {
            match platform::set_clipboard_text(&logic::environment_summary()) {
                Ok(()) => {
                    app.settings_state.status =
                        i18n::t("已复制环境信息", "Environment info copied").into();
                }
                Err(err) => {
                    app.settings_state.status =
                        format!("{}: {err}", i18n::t("复制失败", "Copy failed"));
                }
            }
        }
        if let Some(tab) = open_legal_tab {
            app.settings_state.open_legal(tab);
        }
    });
}

// =============================================================================
// Modals & Status Bar
// =============================================================================

#[inline(never)]
fn render_restore_confirm_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let counts = app.pending_import.as_ref().map(|p| p.counts());
    let mut confirm = false;
    let mut cancel = false;

    ui_helpers::centered_modal_card_animated(ui, palette, 360.0, progress, &mut |ui| {
        ui_helpers::text_styled(
            ui,
            i18n::t("确认恢复备份？", "Restore backup?"),
            14.0,
            true,
            palette.foreground,
        );

        if let Some((collections, entries)) = counts {
            let summary = if i18n::is_en() {
                format!("Will restore {collections} group(s)/category(ies) and {entries} item(s).")
            } else {
                format!("将恢复 {collections} 个分组/分类、{entries} 个项目。")
            };
            ui_helpers::callout_box(ui, palette, &summary, 12.5, true, palette.foreground, false);
        }

        ui_helpers::text_styled(
            ui,
            i18n::t(
                "当前分组、项目、图标与设置将被替换，本机窗口位置、停靠与置顶状态保持不变。建议先备份当前数据。",
                "Current groups, items, icons, and settings will be replaced atomically while preserving local window position, docking, and always-on-top state.",
            ),
            12.0,
            false,
            palette.muted,
        );

        if !app.settings_state.status.is_empty() {
            ui_helpers::callout_box(
                ui,
                palette,
                &app.settings_state.status,
                12.0,
                false,
                palette.danger,
                true,
            );
        }

        let (c, ok) = ui_helpers::confirm_footer(
            ui,
            i18n::t("取消", "Cancel"),
            i18n::t("确认恢复", "Restore"),
            false,
            false,
            false,
        );
        cancel = c;
        confirm = ok;
    });

    if cancel {
        logic::cancel_restore(app);
    } else if confirm {
        app.defer_control(|app, ctrl| {
            if let Err(err) = logic::apply_restore(app, ctrl) {
                app.settings_state.status = err;
            }
        });
    }
}

#[inline(never)]
fn render_legal_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette, progress: f32) {
    let mut next_tab = app.settings_state.legal_tab.clamp(0, 1);
    let mut copy_license = false;
    let mut close_modal = false;

    // Ensure lazy cache is populated for active tab.
    if next_tab == 0 && app.settings_state.legal_license_lines.is_empty() {
        app.settings_state.legal_license_lines = logic::license_text().lines().collect();
    } else if next_tab == 1 && app.settings_state.legal_notices_lines.is_empty() {
        app.settings_state.legal_notices_lines =
            logic::third_party_notices_text().lines().collect();
    }

    let _ = ui_helpers::scrim_modal_animated(
        ui,
        palette,
        12.0,
        false,
        0.0,
        12.0,
        8.0,
        progress,
        &mut |ui| {
            // Header tabs + Copy + Close
            ui.row()
                .w_fill()
                .h(28)
                .gap(6)
                .items_center()
                .children(|ui| {
                    ui.segmented(&mut next_tab)
                        .aria_label(i18n::t("许可与声明", "License and notices"))
                        .children(|g| {
                            g.item(0, i18n::t("Apache-2.0 许可证", "Apache-2.0"));
                            g.item(1, i18n::t("第三方组件", "Third-party"));
                        });
                    ui.spacer();
                    if next_tab == 0 && ui.button(i18n::t("复制全文", "Copy")).outline().clicked()
                    {
                        copy_license = true;
                    } else if next_tab == 1 {
                        let toggle_label = if app.settings_state.legal_show_raw_notices {
                            i18n::t("组件清单", "Summary")
                        } else {
                            i18n::t("完整原文", "Full text")
                        };
                        if ui.button(toggle_label).outline().clicked() {
                            app.settings_state.legal_show_raw_notices =
                                !app.settings_state.legal_show_raw_notices;
                        }
                    }
                    let close = i18n::t("关闭", "Close");
                    if ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Close,
                        close,
                        false,
                        true,
                        true,
                    )
                    .clicked()
                    {
                        close_modal = true;
                    }
                });

            // Body
            if next_tab == 0 {
                let lines = &app.settings_state.legal_license_lines;
                ui.column()
                    .fill()
                    .p(6)
                    .bg(palette.canvas)
                    .border(palette.hairline, palette.subtle_stroke)
                    .rounded(palette.radius_md)
                    .children(|ui| {
                        ui.scroll()
                            .flex_row()
                            .fill()
                            .scrollbar(Scrollbar::Auto)
                            .children(|ui| {
                                ui.list(lines.len())
                                    .row_height(17)
                                    .w(580)
                                    .h_fill()
                                    .scrollbar(Scrollbar::Auto)
                                    .show(|ui, row| {
                                        ui.text(lines[row])
                                            .mono()
                                            .text_size(11)
                                            .text_color(palette.foreground);
                                    });
                            });
                    });
            } else if app.settings_state.legal_show_raw_notices {
                let lines = &app.settings_state.legal_notices_lines;
                ui.column()
                    .fill()
                    .p(6)
                    .bg(palette.canvas)
                    .border(palette.hairline, palette.subtle_stroke)
                    .rounded(palette.radius_md)
                    .children(|ui| {
                        ui.list(lines.len())
                            .estimated_row_height(18)
                            .fill()
                            .scrollbar(Scrollbar::Auto)
                            .show(|ui, row| {
                                ui.text(lines[row])
                                    .mono()
                                    .text_size(11)
                                    .text_color(palette.foreground);
                            });
                    });
            } else {
                let entries = logic::third_party_entries();
                ui.scroll()
                    .fill()
                    .p(6)
                    .gap(6)
                    .bg(palette.canvas)
                    .border(palette.hairline, palette.subtle_stroke)
                    .rounded(palette.radius_md)
                    .scrollbar(Scrollbar::Auto)
                    .children(|ui| {
                        for entry in entries {
                            ui.column()
                                .w_fill()
                                .px(10)
                                .py(7)
                                .gap(3)
                                .bg(palette.navigation)
                                .border(palette.hairline, palette.subtle_stroke)
                                .rounded(palette.radius_md)
                                .children(|ui| {
                                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                                        ui.text(entry.name)
                                            .text_size(12.5)
                                            .font_semibold()
                                            .text_color(palette.foreground);
                                        ui.text(entry.version)
                                            .text_size(11.5)
                                            .text_color(palette.muted);
                                        ui.spacer();
                                        ui.text(entry.license)
                                            .text_size(11)
                                            .text_color(palette.accent);
                                    });
                                    ui.text(i18n::t(entry.detail_zh, entry.detail_en))
                                        .text_size(11.5)
                                        .text_color(palette.muted);
                                });
                        }
                    });

                ui.text(i18n::t(
                            "其余传递依赖均采用与 Apache-2.0 兼容的宽松开源许可。Rust 标志采用 CC BY 4.0，CPUI 标志仅作「Built with CPUI」指称性归属（受上游 TRADEMARKS.md 保护）。运行期提取的本机与网页图标仅保存在本地数据库中，不随软件分发。",
                            "All other transitive dependencies use permissive licenses compatible with Apache-2.0. The Rust logo is CC BY 4.0 and the CPUI logo is shown for referential \"Built with CPUI\" attribution per upstream TRADEMARKS.md. Icons extracted at runtime stay in your local database and are not redistributed.",
                        ))
                        .text_size(11)
                        .text_color(palette.muted);
            }
        },
    );

    if close_modal {
        app.settings_state.close_legal();
    } else if next_tab != app.settings_state.legal_tab {
        app.settings_state.open_legal(next_tab);
    }
    if copy_license {
        match platform::set_clipboard_text(logic::license_text()) {
            Ok(()) => {
                app.settings_state.status =
                    i18n::t("已复制 Apache-2.0 许可证全文", "Apache-2.0 license copied").into();
            }
            Err(err) => {
                app.settings_state.status =
                    format!("{}: {err}", i18n::t("复制失败", "Copy failed"));
            }
        }
    }
}

#[inline(never)]
fn render_status_toast(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette, progress: f32) {
    let t = progress.clamp(0.0, 1.0);
    let mut dismiss = false;
    ui.row()
        .absolute()
        .left(14)
        .right(14)
        .bottom(10)
        .min_h(34)
        .pl(9)
        .pr(5)
        .py(6)
        .gap(6)
        .items_center()
        .bg(palette.elevated)
        .border(palette.hairline, palette.elevated_stroke)
        .rounded(palette.radius_lg)
        .shadow_md()
        .opacity(t)
        .offset(0.0, (1.0 - t) * 8.0)
        .children(|ui| {
            ui.row().w(3).h(14).rounded(1.5).bg(palette.accent);
            ui.text(&app.settings_state.status)
                .text_size(12)
                .text_color(palette.foreground)
                .w_fill()
                .line_clamp(2);
            let close = i18n::t("关闭提示", "Dismiss");
            if ui_helpers::chrome_icon_button(
                ui,
                palette,
                IconName::Close,
                close,
                false,
                false,
                true,
            )
            .clicked()
            {
                dismiss = true;
            }
        });
    if dismiss {
        app.settings_state.status.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct SettingsControlsHarness {
        step_enabled: bool,
        step_clicks: u32,
        applied_scale: u16,
        reset_clicks: u32,
        active_tab: i32,
        last_step: i32,
    }

    impl App for SettingsControlsHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = FluentPalette::for_mode(false, 1.0);
            ui.column().fill().gap(8).p(8).children(|ui| {
                ui.row().gap(2).children(|ui| {
                    let (act, step, _) =
                        header_tab_pill(ui, &palette, "常规", "常规", 52.0, self.active_tab == 0);
                    if act {
                        self.active_tab = 0;
                    }
                    if step != 0 {
                        self.last_step = step;
                    }
                });
                ui.row().gap(4).children(|ui| {
                    if stepper_button(ui, &palette, "+", "Increase", self.step_enabled) {
                        self.step_clicks += 1;
                    }
                    if scale_percent_box(ui, &palette, self.applied_scale, self.applied_scale) {
                        self.reset_clicks += 1;
                    }
                });
            });
        }
    }

    #[test]
    fn settings_app_logo_decodes_and_custom_controls_support_keyboard_activation() {
        let bmp = app_logo_bitmap().expect("embedded app_logo.png should decode");
        assert!(bmp.size().0 > 0 && bmp.size().1 > 0);

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(260.0, 120.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut app = SettingsControlsHarness {
            step_enabled: true,
            step_clicks: 0,
            applied_scale: 100,
            reset_clicks: 0,
            active_tab: 1,
            last_step: 0,
        };

        ctx.frame(&mut renderer, &mut app);

        // Tab 1: focuses header tab pill; Enter selects tab 0, Right steps +1.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.active_tab, 0);
        ctx.input.keys.push(Key::Right);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.last_step, 1);

        // Tab 2: focuses enabled stepper button; Enter & Space activate.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Space);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.step_clicks, 1);

        // At 100%, scale_percent_box is NOT focusable; Tab wraps back to header pill.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.reset_clicks, 0);

        // At 115%, scale_percent_box becomes focusable and Enter resets it.
        app.applied_scale = 115;
        app.step_enabled = false;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.reset_clicks, 1);
        assert_eq!(app.step_clicks, 1, "disabled stepper must not activate");
    }

    #[test]
    fn slider_focus_loss_clears_draft_and_modal_disables_background() {
        use cpui::{App, Context, Offscreen};

        struct SettingsHarness(CpuiApp);
        impl App for SettingsHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.settings_state.set_preview_locale(true);
        app.settings_state.open = true;
        app.settings_state.page = 0;
        // Simulate a stale drag draft left behind after focus loss (`cancel_pointer`)
        app.settings.hover_switch = true;
        app.settings_state.ui_scale_draft = Some(135);
        app.settings_state.hover_delay_draft = Some(750);
        app.settings_state.strip_width_draft = Some(9);
        app.settings_state.edge_reveal_delay_draft = Some(440);
        app.settings_state.edge_collapse_delay_draft = Some(850);

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(472.0, 492.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = SettingsHarness(app);

        // Page 0 renders UI Scale & Hover delay sliders while not pressed -> clears their drafts.
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(
            harness.0.settings_state.ui_scale_draft, None,
            "unpressed UI scale slider must clear stale drag draft"
        );
        assert_eq!(
            harness.0.settings_state.hover_delay_draft, None,
            "unpressed hover delay slider must clear stale drag draft"
        );

        // Page 1 renders Strip Width, Reveal delay, and Collapse delay sliders while not pressed -> clears drafts.
        harness.0.settings.edge_hide = true;
        harness.0.settings.edge_hover_reveal = true;
        harness.0.settings_state.page = 1;
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(
            harness.0.settings_state.strip_width_draft, None,
            "unpressed strip width slider must clear stale drag draft"
        );
        assert_eq!(
            harness.0.settings_state.edge_reveal_delay_draft, None,
            "unpressed edge reveal delay slider must clear stale drag draft"
        );
        assert_eq!(
            harness.0.settings_state.edge_collapse_delay_draft, None,
            "unpressed edge collapse delay slider must clear stale drag draft"
        );

        // With hover reveal disabled, stale reveal delay draft still clears.
        harness.0.settings.edge_hover_reveal = false;
        harness.0.settings_state.edge_reveal_delay_draft = Some(300);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(
            harness.0.settings_state.edge_reveal_delay_draft, None,
            "disabled edge reveal delay slider must clear stale drag draft"
        );

        // With legal modal open, pressing Escape closes the legal modal (not SettingsWindow).
        harness.0.settings_state.open_legal(0);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Escape);
        ctx.frame(&mut renderer, &mut harness);
        assert!(!harness.0.settings_state.legal_open);
        // Drain channel and verify CloseSettings was NOT emitted.
        while let Ok(ev) = harness.0.events_rx.try_recv() {
            assert!(
                !matches!(ev, AppEvent::UiCommand(UiCommand::CloseSettings)),
                "Escape while legal modal is open must not close SettingsWindow"
            );
        }
    }

    #[test]
    fn clicking_settings_tab_hides_focus_ring_while_tab_key_shows_it() {
        struct TabsFocusHarness {
            active: i32,
            tab0_rect: cpui::Rect,
            tab0_focused: bool,
            tab0_focus_visible: bool,
            tab1_focused: bool,
            tab1_focus_visible: bool,
        }

        impl App for TabsFocusHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let palette = FluentPalette::for_mode(false, 1.0);
                ui.row().p(8).gap(4).children(|ui| {
                    let (act0, _, r0) =
                        header_tab_pill(ui, &palette, "常规", "常规", 52.0, self.active == 0);
                    self.tab0_rect = r0.rect();
                    self.tab0_focused = r0.focused();
                    self.tab0_focus_visible = r0.focus_visible();
                    if act0 {
                        self.active = 0;
                    }

                    let (act1, _, r1) =
                        header_tab_pill(ui, &palette, "勿扰", "勿扰", 52.0, self.active == 1);
                    self.tab1_focused = r1.focused();
                    self.tab1_focus_visible = r1.focus_visible();
                    if act1 {
                        self.active = 1;
                    }
                });
            }
        }

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(200.0, 60.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut app = TabsFocusHarness {
            active: 1,
            tab0_rect: cpui::Rect::default(),
            tab0_focused: false,
            tab0_focus_visible: false,
            tab1_focused: false,
            tab1_focus_visible: false,
        };

        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);

        // Pointer click on Tab 0 activates it with ZERO visible focus ring.
        let cx = app.tab0_rect.x + app.tab0_rect.w * 0.5;
        let cy = app.tab0_rect.y + app.tab0_rect.h * 0.5;
        ctx.input.pointer = Some((cx, cy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.active, 0);
        assert!(app.tab0_focused);
        assert!(
            !app.tab0_focus_visible,
            "clicking a Settings tab with mouse must leave focus_visible() == false"
        );

        // Pressing Tab moves keyboard focus to Tab 1 and shows the focus ring.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        assert!(app.tab1_focused);
        assert!(
            app.tab1_focus_visible,
            "Tab-focusing a Settings tab must set focus_visible() == true"
        );
    }

    #[test]
    fn delay_ms_value_box_supports_keyboard_reset_only_when_enabled_and_non_default() {
        struct DelayBoxHarness {
            applied: u32,
            enabled: bool,
            resets: u32,
        }

        impl App for DelayBoxHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let palette = FluentPalette::for_mode(false, 1.0);
                ui.row().p(8).children(|ui| {
                    if delay_ms_value_box(
                        ui,
                        &palette,
                        self.applied,
                        self.applied,
                        0,
                        1000,
                        120,
                        self.enabled,
                    ) {
                        self.resets += 1;
                    }
                });
            }
        }

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(120.0, 60.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = DelayBoxHarness {
            applied: 120,
            enabled: true,
            resets: 0,
        };

        // At default (120 ms), box is not focusable and Enter must not reset.
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(harness.resets, 0);

        // When disabled even at non-default (240 ms), box is not focusable and Enter must not reset.
        harness.applied = 240;
        harness.enabled = false;
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(harness.resets, 0);

        // When enabled and non-default (240 ms), Tab + Enter triggers reset.
        harness.enabled = true;
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(harness.resets, 1);
    }

    #[test]
    fn unregistered_hotkey_warning_suppressed_while_recording_or_paused() {
        // Genuine failure while enabled, allowed, and not recording -> show warning.
        assert!(should_show_unregistered_hotkey_warning(
            true, true, false, true
        ));
        // Recording active -> never show warning even if a prior failure flag was set.
        assert!(!should_show_unregistered_hotkey_warning(
            true, true, true, true
        ));
        // Intentionally suspended (registration_failed == false) -> never show warning.
        assert!(!should_show_unregistered_hotkey_warning(
            true, true, false, false
        ));
        // Disabled or blocked by policy -> never show warning.
        assert!(!should_show_unregistered_hotkey_warning(
            false, true, false, true
        ));
        assert!(!should_show_unregistered_hotkey_warning(
            true, false, false, true
        ));
    }
}
