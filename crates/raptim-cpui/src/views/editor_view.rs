//! Modular EditorWindow view (M2 functional shell; ready for Wave 3 full editor expansion).

use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use cpui::{Bitmap, IconName, Key, Sizing, Ui};
use raptim_core::i18n;

/// Editor child window state (owned by `views/editor_view.rs` for Wave 3 expansion).
#[derive(Default)]
#[allow(dead_code)]
pub struct EditorState {
    pub open: bool,
    pub editing_id: i64,
    pub generation: u64,
    pub dirty: bool,
    pub name: String,
    pub target: String,
    pub aliases: String,
    pub notes: String,
    pub kind: i32,
    pub collection_id: i64,
    pub error: String,
    pub discard_confirm: bool,
    pub icon_bytes: Vec<u8>,
    pub icon_bitmap: Option<Bitmap>,
}

pub fn render(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let dark = ui.theme().is_dark();
    let palette = FluentPalette::for_mode(dark, ui.zoom());

    if ui.key_pressed(Key::Escape) && ui.input().preedit.is_empty() {
        app.events.send(AppEvent::UiCommand(UiCommand::CloseEditor));
        return;
    }

    let title = if app.editor_state.editing_id == 0 {
        i18n::t("添加项目", "Add Item")
    } else {
        i18n::t("编辑项目", "Edit Item")
    };

    ui.column()
        .fill()
        .bg(palette.canvas)
        .border(palette.hairline, palette.stroke)
        .children(|ui| {
            // Draggable child window titlebar
            ui.row()
                .w_fill()
                .h(36)
                .pl(12)
                .pr(6)
                .gap(4)
                .items_center()
                .drag_window()
                .children(|ui| {
                    ui.text(title)
                        .font_semibold()
                        .text_size(13)
                        .text_color(palette.foreground)
                        .w_fill()
                        .truncate();
                    let close = i18n::t("关闭", "Close");
                    if ui
                        .button(close)
                        .icon(IconName::Close)
                        .icon_only()
                        .ghost()
                        .small()
                        .tab_stop(false)
                        .tooltip(close)
                        .clicked()
                    {
                        app.events.send(AppEvent::UiCommand(UiCommand::CloseEditor));
                    }
                });
            ui.row().w_fill().h(palette.hairline).bg(palette.stroke);

            ui.scroll().fill().p(16).gap(12).children(|ui| {
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(i18n::t("名称", "Name"))
                        .text_size(12)
                        .text_color(palette.muted);
                    if ui
                        .text_input(&mut app.editor_state.name)
                        .placeholder(i18n::t("显示名称", "Display name"))
                        .w_fill()
                        .changed()
                    {
                        app.editor_state.dirty = true;
                    }
                });

                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(i18n::t("目标路径或网址", "Target Path or URL"))
                        .text_size(12)
                        .text_color(palette.muted);
                    if ui
                        .text_input(&mut app.editor_state.target)
                        .placeholder(i18n::t(
                            "文件路径、目录或 https://…",
                            "File path, folder or https://…",
                        ))
                        .w_fill()
                        .changed()
                    {
                        app.editor_state.dirty = true;
                    }
                });

                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(i18n::t("别名", "Aliases"))
                        .text_size(12)
                        .text_color(palette.muted);
                    if ui
                        .text_input(&mut app.editor_state.aliases)
                        .placeholder(i18n::t("空格或逗号分隔", "Space or comma separated"))
                        .w_fill()
                        .changed()
                    {
                        app.editor_state.dirty = true;
                    }
                });

                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(i18n::t("备注", "Notes"))
                        .text_size(12)
                        .text_color(palette.muted);
                    if ui.textarea(&mut app.editor_state.notes).w_fill().changed() {
                        app.editor_state.dirty = true;
                    }
                });

                if !app.editor_state.error.is_empty() {
                    ui.text(&app.editor_state.error)
                        .text_size(12)
                        .text_color(palette.danger);
                }
            });

            ui.row()
                .w_fill()
                .h(palette.hairline)
                .bg(palette.subtle_stroke);
            ui.row()
                .w_fill()
                .px(16)
                .py(10)
                .gap(8)
                .justify_end()
                .bg(palette.navigation)
                .children(|ui| {
                    ui.row().w(Sizing::FILL);
                    if ui.button(i18n::t("取消", "Cancel")).outline().clicked() {
                        app.events.send(AppEvent::UiCommand(UiCommand::CloseEditor));
                    }
                    if ui.button(i18n::t("保存", "Save")).primary().clicked() {
                        app.events.send(AppEvent::UiCommand(UiCommand::SaveEditor));
                    }
                });
        });
}
