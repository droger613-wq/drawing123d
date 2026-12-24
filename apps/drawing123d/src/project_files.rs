//! 切換專案或關閉視窗前確認未儲存的變更。
use i18n::I18n;
use eframe::egui::{self, Context, Key, Modifiers, RichText, ViewportCommand};
use std::path::PathBuf;
use ui_kit::{LIGHT_CAD, toolbar_button};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DocumentAction {
    New,
    Open,
    Close,
}

pub(crate) struct UnsavedPrompt {
    pub(crate) action: DocumentAction,
    pub(crate) focus_save: bool,
    pub(crate) error: Option<String>,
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
pub(crate) enum UnsavedChoice {
    Save,
    SaveAs,
    Discard,
    Cancel,
}

/// 專案檔案的唯讀核心：語系、是否有未存變更、零件/共用孔編輯中
/// （編輯中原文件收起來了，存檔會存到編輯場景，必須先擋下）。
pub(crate) struct ProjectFilesCore<'a> {
    pub(crate) i18n: &'a I18n,
    pub(crate) dirty: bool,
    pub(crate) edit_busy: bool,
}

impl<'a> ProjectFilesCore<'a> {
    fn tr(&self, key: &'a str) -> &'a str {
        self.i18n.t(key)
    }

    #[cfg(target_arch = "wasm32")]
    fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.i18n.t_args(key, args)
    }
}

/// 出口：狀態訊息、文件動作與存檔回 adapter 依序執行；
/// SaveThen 的存檔結果決定提示還原或接續動作，邏輯在 adapter。
// 存檔結果決定未存提示還原或接續動作，且 WASM 存檔是非同步的
// （pending_after_save 接續），這段交易邏輯留在 adapter 同步執行。
pub(crate) enum ProjectFilesExit {
    #[cfg(target_arch = "wasm32")]
    SetOk(String),
    SetErr(String),
    #[cfg(target_arch = "wasm32")]
    SetDirty(bool),
    RunAction(DocumentAction),
    SaveThen { save_as: bool, action: DocumentAction, focus_save: bool },
}

/// 可寫 context：未存提示、命名對話框、存檔後待辦、目前檔案與
/// 關閉確認是本領域狀態，其餘走 core 與出口。
pub(crate) struct ProjectFilesCtx<'a> {
    pub(crate) prompt: &'a mut Option<UnsavedPrompt>,
    pub(crate) save_name_dialog: &'a mut Option<SaveNameDialog>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_after_save: &'a mut Option<DocumentAction>,
    pub(crate) current_file: &'a mut Option<PathBuf>,
    pub(crate) close_confirmed: &'a mut bool,
    pub(crate) core: ProjectFilesCore<'a>,
    pub(crate) exits: &'a mut Vec<ProjectFilesExit>,
}

impl ProjectFilesCtx<'_> {
    pub(crate) fn request_document_action(&mut self, action: DocumentAction, ctx: &Context) {
        if self.prompt.is_some() {
            return;
        }
        // 零件編輯中原文件收起來了，未儲存提示的存檔會存到編輯場景，
        // 先請使用者完成或取消編輯再切換文件／關閉
        if self.core.edit_busy {
            self.exits.push(ProjectFilesExit::SetErr(self.core.tr("err.parts.edit_busy").to_owned()));
            return;
        }
        if self.core.dirty {
            *self.prompt = Some(UnsavedPrompt {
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
        if *self.close_confirmed || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.core.edit_busy {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.exits.push(ProjectFilesExit::SetErr(self.core.tr("err.parts.edit_busy").to_owned()));
            return;
        }
        if self.core.dirty || self.prompt.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.request_document_action(DocumentAction::Close, ctx);
        }
    }

    fn run_document_action(&mut self, action: DocumentAction, _ctx: &Context) {
        self.exits.push(ProjectFilesExit::RunAction(action));
    }

    pub(crate) fn answer_unsaved_prompt(&mut self, choice: UnsavedChoice, ctx: &Context) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        match choice {
            UnsavedChoice::Cancel => return,
            UnsavedChoice::Discard => {}
            UnsavedChoice::Save | UnsavedChoice::SaveAs => {
                // 存檔結果要同步決定提示去留，交 adapter 執行並接續
                // （WASM 非同步存檔的 pending 接續也在 adapter）。
                self.exits.push(ProjectFilesExit::SaveThen {
                    save_as: matches!(choice, UnsavedChoice::SaveAs),
                    action: prompt.action,
                    focus_save: prompt.focus_save,
                });
                return;
            }
        }
        self.run_document_action(prompt.action, ctx);
    }

    pub(crate) fn unsaved_prompt_ui(&mut self, ctx: &Context) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        let i18n = self.core.i18n;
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
        *self.prompt = Some(prompt);
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            choice = Some(UnsavedChoice::Cancel);
        }
        if let Some(choice) = choice {
            self.answer_unsaved_prompt(choice, ctx);
        }
    }
    /// WASM 存檔／匯出完成（picker 寫入或命名對話框下載）。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn web_save_finished(
        &mut self,
        name: String,
        project: bool,
        message: Option<String>,
        ctx: &Context,
    ) {
        if project {
            self.exits.push(ProjectFilesExit::SetDirty(false));
            *self.current_file = Some(PathBuf::from(&name));
            self.exits.push(ProjectFilesExit::SetOk(self.core.tr_args("msg.file.saved", &[("path", &name)])));
            if let Some(action) = self.pending_after_save.take() {
                self.run_document_action(action, ctx);
            }
        } else if let Some(message) = message {
            self.exits.push(ProjectFilesExit::SetOk(message));
        }
    }

    /// WASM 儲存視窗／命名對話框取消：未存提示的待辦動作還原成提示。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn web_save_cancelled(&mut self, project: bool) {
        self.exits.push(ProjectFilesExit::SetOk(self.core.tr("msg.file.save_cancelled").to_owned()));
        if project && let Some(action) = self.pending_after_save.take() {
            *self.prompt = Some(UnsavedPrompt { action, focus_save: true, error: None });
        }
    }

    /// WASM 命名對話框：不支援 showSaveFilePicker 的瀏覽器先命名再下載。
    pub(crate) fn save_name_dialog_ui(&mut self, ctx: &Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            let _ = &*self.save_name_dialog;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let Some(mut dialog) = self.save_name_dialog.take() else {
                return;
            };
            let i18n = self.core.i18n;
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
                *self.save_name_dialog = Some(dialog);
                return;
            };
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
    use crate::App;
    use session::Command;
    use geom::{PrimKind, Transform};

    fn edited_project() -> App {
        let mut app = App::new();
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        assert!(app.dirty());
        app
    }

    #[test]
    fn cancel_retains_edited_project_and_discard_allows_new_project() {
        let mut app = edited_project();
        let ctx = Context::default();
        for action in [DocumentAction::Open, DocumentAction::New] {
            app.request_document_action(action, &ctx);
            assert_eq!(app.unsaved_prompt_for_tests().unwrap().action, action);
            app.answer_unsaved_prompt(UnsavedChoice::Cancel, &ctx);
            assert!(app.unsaved_prompt_for_tests().is_none());
            assert!(app.dirty());
            assert_eq!(app.doc().nodes.len(), 1);
        }
        // 建築尺度模型留下的遠距離視角，開新檔後要回到預設
        app.camera.pos = app.camera.target + glam::Vec3::splat(200_000.0);
        app.pending_fit = true;
        app.request_document_action(DocumentAction::New, &ctx);
        app.answer_unsaved_prompt(UnsavedChoice::Discard, &ctx);
        assert!(app.doc().nodes.is_empty());
        assert!(!app.dirty());
        assert_eq!(app.camera.pos, viewport::Camera::default().pos);
        assert!(!app.pending_fit);
    }

    #[test]
    fn failed_save_keeps_prompt_and_successful_save_precedes_new_project() {
        let mut app = edited_project();
        let ctx = Context::default();
        let temp = std::env::temp_dir();
        app.file.current_file = Some(temp.clone());
        app.request_document_action(DocumentAction::New, &ctx);
        app.answer_unsaved_prompt(UnsavedChoice::Save, &ctx);
        assert!(app.unsaved_prompt_for_tests().unwrap().error.is_some());
        assert!(app.dirty());
        assert_eq!(app.doc().nodes.len(), 1);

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
        app.file.current_file = Some(path.clone());
        let expected = app.doc().to_project_json().unwrap();
        app.answer_unsaved_prompt(UnsavedChoice::Save, &ctx);
        let saved = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(saved, expected);
        assert!(app.doc().nodes.is_empty());
        assert!(!app.dirty());
        assert!(app.file.current_file.is_none());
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
            app.unsaved_prompt_for_tests().unwrap().action,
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
        assert!(clean.unsaved_prompt_for_tests().is_none());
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
