//! 切換專案或關閉視窗前確認未儲存的變更。
use crate::App;
use eframe::egui::{self, Context, Key, Modifiers, RichText, ViewportCommand};
use std::path::PathBuf;
use session::Command;
use ui_kit::{LIGHT_CAD, toolbar_button};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DocumentAction {
    New,
    Open,
    Close,
}

pub(crate) struct UnsavedPrompt {
    action: DocumentAction,
    focus_save: bool,
    error: Option<String>,
}

/// WASM 命名對話框（瀏覽器不支援 showSaveFilePicker 時）：先命名
/// 再下載。project=true 是存 .d123，message 是匯出完成訊息。
#[allow(dead_code)]
pub(crate) struct SaveNameDialog {
    pub(crate) name: String,
    pub(crate) ext: String,
    pub(crate) bytes: Vec<u8>,
    pub(crate) project: bool,
    pub(crate) message: Option<String>,
    pub(crate) focus: bool,
}

#[derive(Clone, Copy)]
enum UnsavedChoice {
    Save,
    SaveAs,
    Discard,
    Cancel,
}

impl App {
    pub(crate) fn request_document_action(&mut self, action: DocumentAction, ctx: &Context) {
        if self.unsaved_prompt.is_some() {
            return;
        }
        // 零件編輯中原文件收起來了，未儲存提示的存檔會存到編輯場景，
        // 先請使用者完成或取消編輯再切換文件／關閉
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        if self.session.dirty {
            self.unsaved_prompt = Some(UnsavedPrompt {
                action,
                focus_save: true,
                error: None,
            });
            ctx.request_repaint();
        } else {
            self.run_document_action(action, ctx);
        }
    }

    pub(crate) fn guard_window_close(&mut self, ctx: &Context) {
        if self.close_confirmed || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        if self.session.dirty || self.unsaved_prompt.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.request_document_action(DocumentAction::Close, ctx);
        }
    }

    fn run_document_action(&mut self, action: DocumentAction, ctx: &Context) {
        match action {
            DocumentAction::New => {
                self.exec(Command::NewDoc);
                // 新文件套用 App 預設顯示單位（0.26.0）
                self.apply_default_unit();
                self.current_file = None;
            }
            DocumentAction::Open => self.open_d123(),
            DocumentAction::Close => {
                self.close_confirmed = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn answer_unsaved_prompt(&mut self, choice: UnsavedChoice, ctx: &Context) {
        let Some(mut prompt) = self.unsaved_prompt.take() else {
            return;
        };
        match choice {
            UnsavedChoice::Cancel => return,
            UnsavedChoice::Discard => {}
            UnsavedChoice::Save | UnsavedChoice::SaveAs => {
                match self.save_d123(matches!(choice, UnsavedChoice::SaveAs)) {
                    Ok(true) => {}
                    Ok(false) => {
                        // WASM：儲存視窗／命名對話框是非同步的，記下
                        // 待辦動作，存檔完成後再執行（取消則還原提示）；
                        // 桌面版 Ok(false) 是使用者取消原生對話框。
                        #[cfg(target_arch = "wasm32")]
                        {
                            self.pending_after_save = Some(prompt.action);
                            return;
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            prompt.error = None;
                            self.unsaved_prompt = Some(prompt);
                            return;
                        }
                    }
                    Err(error) => {
                        prompt.error = Some(error);
                        self.unsaved_prompt = Some(prompt);
                        return;
                    }
                }
            }
        }
        self.run_document_action(prompt.action, ctx);
    }

    pub(crate) fn unsaved_prompt_ui(&mut self, ctx: &Context) {
        let Some(prompt) = &mut self.unsaved_prompt else {
            return;
        };
        let i18n = &self.i18n;
        let file = self
            .current_file
            .as_deref()
            .and_then(|p| p.file_name())
            .map(|name| name.to_string_lossy())
            .unwrap_or_else(|| i18n.t("dialog.unsaved.untitled").into());
        let action = i18n.t(match prompt.action {
            DocumentAction::New => "dialog.unsaved.action_new",
            DocumentAction::Open => "dialog.unsaved.action_open",
            DocumentAction::Close => "dialog.unsaved.action_close",
        });
        let mut choice = None;
        egui::Modal::new(egui::Id::unique("unsaved_project")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(i18n.t_args("dialog.unsaved.title", &[("file", &file)]));
            ui.label(i18n.t_args("dialog.unsaved.body", &[("action", action)]));
            if let Some(error) = &prompt.error {
                let error = crate::core_msg::localize_all(i18n, error);
                ui.label(RichText::new(error).color(LIGHT_CAD.err_red));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let save = toolbar_button(ui, i18n.t("dialog.unsaved.save"), true);
                if std::mem::take(&mut prompt.focus_save) {
                    save.request_focus();
                }
                if save.clicked() {
                    choice = Some(UnsavedChoice::Save);
                }
                if ui.button(i18n.t("menu.file.save_as")).clicked() {
                    choice = Some(UnsavedChoice::SaveAs);
                }
                if ui
                    .button(RichText::new(i18n.t("dialog.unsaved.discard")).color(LIGHT_CAD.err_red))
                    .clicked()
                {
                    choice = Some(UnsavedChoice::Discard);
                }
                if ui.button(i18n.t("dialog.confirm.cancel")).clicked() {
                    choice = Some(UnsavedChoice::Cancel);
                }
            });
        });
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            choice = Some(UnsavedChoice::Cancel);
        }
        if let Some(choice) = choice {
            self.answer_unsaved_prompt(choice, ctx);
        }
    }
    /// WASM 存檔／匯出完成（picker 寫入或命名對話框下載）。
    pub(crate) fn web_save_finished(
        &mut self,
        name: String,
        project: bool,
        message: Option<String>,
        ctx: &Context,
    ) {
        if project {
            self.session.dirty = false;
            self.current_file = Some(PathBuf::from(&name));
            self.set_ok(self.tr_args("msg.file.saved", &[("path", &name)]));
            if let Some(action) = self.pending_after_save.take() {
                self.run_document_action(action, ctx);
            }
        } else if let Some(message) = message {
            self.set_ok(message);
        }
    }

    /// WASM 儲存視窗／命名對話框取消：未存提示的待辦動作還原成提示。
    pub(crate) fn web_save_cancelled(&mut self, project: bool) {
        self.set_ok(self.tr("msg.file.save_cancelled").to_owned());
        if project && let Some(action) = self.pending_after_save.take() {
            self.unsaved_prompt = Some(UnsavedPrompt { action, focus_save: true, error: None });
        }
    }

    /// WASM 命名對話框：不支援 showSaveFilePicker 的瀏覽器先命名再下載。
    pub(crate) fn save_name_dialog_ui(&mut self, ctx: &Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            let _ = &self.save_name_dialog;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let Some(dialog) = &mut self.save_name_dialog else {
                return;
            };
            let i18n = &self.i18n;
            let mut choice: Option<bool> = None;
            egui::Modal::new(egui::Id::unique("save_name")).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.heading(i18n.t("dialog.save_name.title"));
                ui.label(i18n.t("dialog.save_name.body"));
                ui.add_space(8.0);
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut dialog.name).desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut dialog.focus) {
                    edit.request_focus();
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let valid = !dialog.name.trim().is_empty();
                    if ui
                        .add_enabled(valid, egui::Button::new(i18n.t("dialog.unsaved.save")))
                        .clicked()
                    {
                        choice = Some(true);
                    }
                    if ui.button(i18n.t("dialog.confirm.cancel")).clicked() {
                        choice = Some(false);
                    }
                });
            });
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
                && !dialog.name.trim().is_empty()
            {
                choice = Some(true);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                choice = Some(false);
            }
            let Some(confirmed) = choice else {
                return;
            };
            let dialog = self.save_name_dialog.take().unwrap();
            if !confirmed {
                self.web_save_cancelled(dialog.project);
                return;
            }
            let mut name = dialog.name.trim().replace(['/', '\\'], "_");
            if !dialog.ext.is_empty()
                && !name.to_ascii_lowercase().ends_with(&format!(".{}", dialog.ext))
            {
                name = format!("{name}.{}", dialog.ext);
            }
            crate::web::download_bytes(&name, &dialog.bytes);
            self.web_save_finished(name, dialog.project, dialog.message, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::{PrimKind, Transform};

    fn edited_project() -> App {
        let mut app = App::new();
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        assert!(app.session.dirty);
        app
    }

    #[test]
    fn cancel_retains_edited_project_and_discard_allows_new_project() {
        let mut app = edited_project();
        let ctx = Context::default();
        for action in [DocumentAction::Open, DocumentAction::New] {
            app.request_document_action(action, &ctx);
            assert_eq!(app.unsaved_prompt.as_ref().unwrap().action, action);
            app.answer_unsaved_prompt(UnsavedChoice::Cancel, &ctx);
            assert!(app.unsaved_prompt.is_none());
            assert!(app.session.dirty);
            assert_eq!(app.session.doc.nodes.len(), 1);
        }
        app.request_document_action(DocumentAction::New, &ctx);
        app.answer_unsaved_prompt(UnsavedChoice::Discard, &ctx);
        assert!(app.session.doc.nodes.is_empty());
        assert!(!app.session.dirty);
    }

    #[test]
    fn failed_save_keeps_prompt_and_successful_save_precedes_new_project() {
        let mut app = edited_project();
        let ctx = Context::default();
        let temp = std::env::temp_dir();
        app.current_file = Some(temp.clone());
        app.request_document_action(DocumentAction::New, &ctx);
        app.answer_unsaved_prompt(UnsavedChoice::Save, &ctx);
        assert!(app.unsaved_prompt.as_ref().unwrap().error.is_some());
        assert!(app.session.dirty);
        assert_eq!(app.session.doc.nodes.len(), 1);

        let path = temp.join(format!(
            "drawing123d-unsaved-test-{}.d123",
            std::process::id()
        ));
        let scratch_file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        drop(scratch_file);
        app.current_file = Some(path.clone());
        let expected = app.session.doc.to_project_json().unwrap();
        app.answer_unsaved_prompt(UnsavedChoice::Save, &ctx);
        let saved = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(saved, expected);
        assert!(app.session.doc.nodes.is_empty());
        assert!(!app.session.dirty);
        assert!(app.current_file.is_none());
    }

    #[test]
    fn viewport_close_is_canceled_until_explicitly_approved() {
        let mut app = edited_project();
        let ctx = Context::default();
        let close_event = || {
            let mut input = egui::RawInput::default();
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close);
            input
        };
        let close =
            |app: &mut App| run_frame(&ctx, close_event(), |ctx| app.guard_window_close(ctx));
        assert!(close(&mut app).contains(&ViewportCommand::CancelClose));
        assert_eq!(
            app.unsaved_prompt.as_ref().unwrap().action,
            DocumentAction::Close
        );
        app.answer_unsaved_prompt(UnsavedChoice::Cancel, &ctx);

        assert!(close(&mut app).contains(&ViewportCommand::CancelClose));
        let commands = run_frame(&ctx, egui::RawInput::default(), |ctx| {
            app.answer_unsaved_prompt(UnsavedChoice::Discard, ctx);
        });
        assert!(commands.contains(&ViewportCommand::Close));
        assert!(!close(&mut app).contains(&ViewportCommand::CancelClose));

        let mut clean = App::new();
        assert!(!close(&mut clean).contains(&ViewportCommand::CancelClose));
        assert!(clean.unsaved_prompt.is_none());
    }

    fn run_frame(
        ctx: &Context,
        input: egui::RawInput,
        mut action: impl FnMut(&Context),
    ) -> Vec<ViewportCommand> {
        let mut output = ctx.run_ui(input, |ui| action(ui.ctx()));
        output.textures_delta.clear();
        output
            .viewport_output
            .remove(&egui::ViewportId::ROOT)
            .unwrap()
            .commands
    }
}
