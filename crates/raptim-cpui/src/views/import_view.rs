//! Import data window: lists registered external launchers with their data file name and
//! storage location, and lets the user pick a file to import via the generic `data_import`
//! framework. The list is generated from `raptim_core::data_import::importers()`, so adding a
//! new importer automatically adds a row here.

pub(crate) mod logic;

use crate::shell;
use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use crate::ui_helpers;
use cpui::{IconName, Key, Scrollbar, Sizing, Ui};
use raptim_core::{
    data_import::{self, ImporterDescriptor},
    i18n,
};

/// Import child window state (owned by `views/import_view.rs`).
#[derive(Default)]
#[allow(dead_code)]
pub struct ImportState {
    pub open: bool,
    pub busy_source: Option<String>,
    pub(crate) detected_paths: Vec<(String, Option<std::path::PathBuf>)>,
    /// Decoded bundled launcher icons per importer id (decoded once from `ImporterDescriptor`).
    pub(crate) importer_icons: std::collections::HashMap<String, cpui::Bitmap>,

    // Internal session bookkeeping.
    pub(crate) generation: u64,
    pub(crate) active_hwnd: isize,
    pub(crate) last_locale_en: Option<bool>,
}

impl ImportState {
    pub fn is_busy(&self) -> bool {
        self.busy_source.is_some()
    }
}

#[inline(never)]
fn sync_window_session(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let hwnd = shell::hwnd_from_ui(ui);
    let en = i18n::is_en();
    if hwnd != 0 && hwnd != app.import_state.active_hwnd {
        app.import_state.active_hwnd = hwnd;
        ui.set_title(i18n::t("导入数据 · Raptim", "Import Data · Raptim"));
        app.import_state.last_locale_en = Some(en);
    } else if app.import_state.last_locale_en != Some(en) {
        app.import_state.last_locale_en = Some(en);
        ui.set_title(i18n::t("导入数据 · Raptim", "Import Data · Raptim"));
    }
}

fn request_close_import(app: &mut CpuiApp) {
    app.events.send(AppEvent::UiCommand(UiCommand::CloseImport));
}

#[inline(never)]
fn render_importer_card(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    importer: data_import::ImporterRef,
    detected: Option<&std::path::PathBuf>,
    icon: Option<&cpui::Bitmap>,
    dialog_busy: bool,
) {
    let desc: ImporterDescriptor = importer.descriptor();
    let busy = app
        .import_state
        .busy_source
        .as_deref()
        .is_some_and(|id| id == desc.id);
    let mut start_pick = false;

    ui.column()
        .w_fill()
        .gap(7)
        .p(12)
        .bg(palette.surface)
        .border(palette.hairline, palette.stroke)
        .rounded(palette.radius_lg)
        .children(|ui| {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                match icon {
                    Some(bitmap) => {
                        ui.image(bitmap).size(24.0, 24.0);
                    }
                    None => {
                        ui.icon(IconName::FolderOpen)
                            .size(15)
                            .text_color(palette.accent);
                    }
                }
                ui_helpers::text_truncate(ui, desc.name(), 13.5, true, palette.foreground);
            });

            let file_line = format!(
                "{}{}",
                i18n::t("数据文件：", "Data file: "),
                desc.data_file_name()
            );
            ui_helpers::text_styled(ui, &file_line, 12.0, false, palette.foreground);

            let location_line =
                format!("{}{}", i18n::t("存储位置：", "Location: "), desc.location());
            let location_resp = ui
                .text(&location_line)
                .text_size(12.0)
                .text_color(palette.muted)
                .w_fill()
                .response();
            ui.tooltip(&location_resp, &location_line);

            if let Some(path) = detected {
                let detected_text = path.to_string_lossy().into_owned();
                let detected_line = format!(
                    "{}{}",
                    i18n::t("已检测到：", "Detected at: "),
                    detected_text
                );
                let resp = ui
                    .text(&detected_line)
                    .text_size(11.5)
                    .text_color(palette.accent)
                    .w_fill()
                    .truncate()
                    .response();
                ui.tooltip(&resp, &detected_text);
            }

            let label = if busy {
                i18n::t("正在导入…", "Importing…")
            } else {
                i18n::t("选择文件并导入", "Choose file & import")
            };
            let disabled = dialog_busy || app.import_state.is_busy();
            if ui
                .button(label)
                .outline()
                .w_fill()
                .loading(busy)
                .disabled(disabled)
                .clicked()
            {
                start_pick = true;
            }
        });

    if start_pick {
        logic::begin_file_pick(app, desc.id);
    }
}

#[inline(never)]
pub fn render(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    sync_window_session(app, ui);
    let dark = ui.theme().is_dark();
    let palette = FluentPalette::for_mode(dark, ui.zoom());
    let dialog_busy = app.file_dialog_open() || app.import_state.is_busy();
    let mut do_close = false;

    if app.import_state.detected_paths.len() != data_import::importers().len() {
        app.import_state.detected_paths = data_import::importers()
            .iter()
            .map(|importer| {
                (
                    importer.descriptor().id.to_string(),
                    importer.detected_path(),
                )
            })
            .collect();
    }
    logic::ensure_importer_icons(app);

    ui.stack()
        .fill()
        .bg(palette.navigation)
        .border(palette.hairline, palette.stroke)
        .children(|ui| {
            ui.column().fill().children(|ui| {
                // Header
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
                        ui.icon(IconName::FolderOpen)
                            .size(17)
                            .text_color(palette.accent);
                        ui_helpers::text_truncate(
                            ui,
                            i18n::t("导入数据", "Import Data"),
                            15.0,
                            true,
                            palette.foreground,
                        );
                        ui.row()
                            .w(Sizing::FILL)
                            .h(30)
                            .drag_window()
                            .children(|_| {});
                        if ui_helpers::chrome_icon_button(
                            ui,
                            &palette,
                            IconName::Close,
                            i18n::t("关闭", "Close"),
                            false,
                            true,
                            true,
                        )
                        .clicked()
                        {
                            do_close = true;
                        }
                    });

                // Scrollable importer source list
                ui.scroll()
                    .fill()
                    .mr(5)
                    .pl(14)
                    .pr(14)
                    .pt(10)
                    .pb(14)
                    .gap(10)
                    .scrollbar(Scrollbar::Auto)
                    .scrollbar_gutter()
                    .children(|ui| {
                        ui.text(i18n::t(
                            "选择要导入数据的软件，然后选择它保存数据的文件。导入的项目会按软件原有分组整理到对应的 Raptim 分组中，重复项目会自动跳过。",
                            "Choose the software to import from, then select its data file. Each source group becomes its own Raptim group, and duplicates are skipped.",
                        ))
                        .text_size(12.0)
                        .text_color(palette.muted);

                        for importer in data_import::importers() {
                            let id = importer.descriptor().id;
                            let detected = app
                                .import_state
                                .detected_paths
                                .iter()
                                .find(|(source, _)| source == id)
                                .and_then(|(_, path)| path.clone());
                            let icon = app.import_state.importer_icons.get(id).cloned();
                            render_importer_card(
                                app,
                                ui,
                                &palette,
                                *importer,
                                detected.as_ref(),
                                icon.as_ref(),
                                dialog_busy,
                            );
                        }
                    });
            });
        });

    if do_close {
        request_close_import(app);
    }

    // Escape closes the window after any popup has had first chance to handle it.
    let composing_blocked = !ui.input().preedit.is_empty();
    if !composing_blocked && ui.key_pressed(Key::Escape) {
        let _ = ui.take_key(Key::Escape);
        request_close_import(app);
    }
}
