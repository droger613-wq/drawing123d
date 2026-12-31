//! 動畫 GLB／離線 HTML 匯出對話框（0.32.0，規劃 6.1）：選要放進檔案的
//! 段落（單段或多段），HTML 另選播放器語言。節點階層與關鍵影格由
//! `Doc::scene_export_plan` 算好，三角化與寫檔交給背景工作，桌面與網頁共用。
//!
//! 解耦邊界：本檔是 AnimCtrlCtx 的 impl，只組匯出規劃與訊息；
//! 選存檔路徑、送 worker 與靜態 GLB 分流是 files 領域的事，
//! 走出口回 adapter，路徑取消時不送出也不顯示訊息。

use crate::anim_ctrl::{AnimCtrlCtx, AnimCtrlExit};
use eframe::egui;
use geom::anim::DiagCode;
use geom::anim::bake::BakeOpts;
use geom::bevy_project::BevyPart;
use geom::viewer_html::{ViewerLang, ViewerStyle};
use viewport::DisplayMode;
use std::path::PathBuf;
use ui_kit::LIGHT_CAD;

/// 從哪裡開啟匯出，決定預設放進檔案的內容；對話框裡都能再改。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExportFocus {
    /// 「匯出…」：動畫、互動節點、積木與物理都放。
    All,
    /// 鏡頭面板：只放開場鏡頭與操作限制。
    Camera,
    /// 動畫分頁：只放動畫。
    Animation,
    /// 互動面板：只放互動節點。
    Interact,
    /// 積木編輯器：只放積木，以及它用到的節點與動畫。
    Logic,
    /// 動畫分頁的物理模擬：只放即時物理。
    Physics,
    /// 「匯出…」選 Bevy：放目前做得到的動畫與鏡頭。
    Bevy,
    /// 解說面板：只放解說步驟，以及它用到的場景與動畫。
    Guide,
}

/// 匯出對話框狀態。
pub(crate) struct AnimExportDialog {
    pub html: bool,
    /// 統一匯出已選好的路徑；`None` 時確定後再開存檔對話框。
    pub path: Option<PathBuf>,
    /// 段落 id、名稱、是否放進檔案。
    pub clips: Vec<(String, String, bool)>,
    pub lang: ViewerLang,
    /// HTML 匯出樣式：一般模式／渲染樣式（0.33.5），預設跟隨目前顯示模式。
    pub style: ViewerStyle,
    /// 全部段落接續匯出（0.38.1）：勾選段落依清單順序合併成一段。
    pub sequence: bool,
    /// 是否放進互動節點；沒有能動的節點或匯出 GLB 時為 `None`。
    pub interact: Option<bool>,
    /// 是否放進互動積木；沒有可執行的積木或匯出 GLB 時為 `None`。
    pub logic: Option<bool>,
    /// 是否放進即時物理；沒有會動的物件也沒有物理積木，或匯出 GLB 時為 `None`。
    pub physics: Option<bool>,
    /// 是否放進開場鏡頭與操作限制；沒有設定或匯出 GLB 時為 `None`。
    pub camera: Option<bool>,
    /// 是否放進解說步驟；沒有步驟或不是匯出 HTML 時為 `None`。
    pub guide: Option<bool>,
    /// 人物的骨架與動作，Bevy 專案才有。
    pub motions: Option<bool>,
    /// 用到物理的積木要帶著物理。
    pub physics_needed: bool,
    /// 是否放進全部場景；只有一個場景，或匯出 GLB 時為 `None`。
    pub scenes: Option<bool>,
    /// 從哪裡打開的；換場景範圍時重新決定預設內容。
    pub focus: ExportFocus,
    /// 是否只匯出選取的物件；沒有選取時為 `None`。
    pub only_selected: Option<bool>,
    /// 匯出成 Bevy 專案時要哪些部分；HTML 與 GLB 是 `None`。
    pub bevy: Option<BevyPart>,
}

impl<'a> AnimCtrlCtx<'a> {
    /// 開啟動畫匯出對話框。HTML 預設全部段落；GLB 也預設全部，
    /// 全部取消就是靜態 GLB。
    pub(crate) fn open_anim_export(&mut self, html: bool, path: Option<PathBuf>, focus: ExportFocus) {
        let lang = ViewerLang::from_code(self.lang());
        let style = if self.core.view.display_mode == DisplayMode::RenderPreview {
            ViewerStyle::Render
        } else {
            ViewerStyle::Normal
        };
        let bevy = (focus == ExportFocus::Bevy).then_some(BevyPart::Project);
        let several = html && self.doc().scenes().list().len() > 1;
        let mut dialog = AnimExportDialog {
            html,
            path,
            clips: Vec::new(),
            lang,
            style,
            // 遊戲裡要能分開播
            sequence: !self.state.play_next_off && bevy.is_none(),
            interact: None,
            logic: None,
            physics: None,
            camera: None,
            guide: None,
            motions: None,
            physics_needed: false,
            // 從動畫、鏡頭等面板匯出的是眼前這個場景的東西
            scenes: several.then_some(matches!(focus, ExportFocus::All | ExportFocus::Logic | ExportFocus::Guide | ExportFocus::Bevy)),
            focus,
            only_selected: None,
            bevy,
        };
        self.fill_export_contents(&mut dialog);
        *self.anim_export_dialog = Some(dialog);
    }

    pub(crate) fn anim_export_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.anim_export_dialog.take() else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = self.i18n();
        let scene_note = crate::app::export_scene_note(i18n, self.doc()).filter(|_| d.scenes.is_none());
        let before = d.scenes;
        egui::Modal::new(egui::Id::unique("anim_export_dialog")).show(ctx, |ui| {
            // 手機螢幕比 400 窄，留出邊界才不會切掉文字
            ui.set_width(400.0_f32.min(ctx.content_rect().width() - 32.0));
            let (title, note) = if d.bevy.is_some() {
                ("dialog.anim_export.title_bevy", "dialog.anim_export.note_bevy")
            } else if d.html {
                (
                    "dialog.anim_export.title_html",
                    "dialog.anim_export.note_html",
                )
            } else {
                (
                    "dialog.anim_export.title_glb",
                    "dialog.anim_export.note_glb",
                )
            };
            ui.label(egui::RichText::new(i18n.t(title)).strong().size(15.0));
            ui.label(
                egui::RichText::new(i18n.t(note))
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
            if let Some(note) = &scene_note {
                ui.label(note);
            }
            crate::scenes_export_ui::scenes_choice_ui(ui, i18n, self.doc(), &mut d.scenes);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n.t("dialog.anim_export.clips")).strong());
                if ui.small_button(i18n.t("dialog.anim_export.all")).clicked() {
                    d.clips.iter_mut().for_each(|c| c.2 = true);
                }
                if ui.small_button(i18n.t("dialog.anim_export.none")).clicked() {
                    d.clips.iter_mut().for_each(|c| c.2 = false);
                }
            });
            if d.clips.is_empty() {
                ui.label(
                    egui::RichText::new(i18n.t("dialog.anim_export.no_clips"))
                        .size(11.5)
                        .color(LIGHT_CAD.muted),
                );
            }
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    for (_, name, on) in &mut d.clips {
                        ui.checkbox(on, name.as_str());
                    }
                });
            // 沒有段落時接續匯出沒有意義
            if !d.clips.is_empty() {
                ui.checkbox(&mut d.sequence, i18n.t("dialog.frames.sequence"))
                    .on_hover_text(i18n.t("dialog.frames.sequence_tip"));
            }
            if let Some(part) = &mut d.bevy {
                ui.add_space(4.0);
                for (value, key) in [(BevyPart::Project, "bevy_project"), (BevyPart::Model, "bevy_model")] {
                    ui.radio_value(part, value, i18n.t(&format!("dialog.anim_export.{key}")))
                        .on_hover_text(i18n.t(&format!("dialog.anim_export.{key}_tip")));
                }
            }
            if d.html {
                crate::scenes_export_ui::html_options_ui(ui, i18n, &mut d);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.button(i18n.t("dialog.confirm.ok")).clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if d.scenes != before {
            self.fill_export_contents(&mut d);
        }
        if cancel {
            // 對話框已 take 出來，丟棄即關閉
        } else if confirm {
            self.run_anim_export(d);
        } else {
            *self.anim_export_dialog = Some(d);
        }
    }

    pub(crate) fn run_anim_export(&mut self, d: AnimExportDialog) {
        if d.scenes == Some(true) {
            self.run_scenes_export(d);
            return;
        }
        let ids: Vec<String> = d
            .clips
            .iter()
            .filter(|c| c.2)
            .map(|c| c.0.clone())
            .collect();
        // GLB 沒勾段落 = 原本的靜態 GLB
        if !d.html && ids.is_empty() {
            self.exits.push(AnimCtrlExit::ExportGlbStatic(d.path));
            return;
        }
        let sel = if d.only_selected == Some(false) { Vec::new() } else { self.selection.clone() };
        let picked =
            |top: &str, id: &str| sel.is_empty() || sel.iter().any(|s| s == top || s == id);
        // 全部段落接續匯出（0.38.1）：勾選段落依清單順序合併成一段
        // （跳過 0 秒空段落），只匯出一條接續動畫。
        let merged_doc;
        // 沒勾段落（只有互動節點或靜態模型）時沒有東西可接續
        let (doc, ids) = if d.sequence && !ids.is_empty() {
            let selected: Vec<geom::anim::AnimClip> = self.doc()
                .anim_clips
                .iter()
                .filter(|c| ids.contains(&c.id))
                .cloned()
                .collect();
            let seq_name = self.tr("dialog.frames.sequence").to_owned();
            match geom::anim::timing::merge_clips_sequential(&selected, "sequence", &seq_name) {
                Some(merged) => {
                    let mut doc = self.doc().clone();
                    doc.anim_clips.push(merged);
                    merged_doc = doc;
                    (&merged_doc, vec!["sequence".to_owned()])
                }
                None => {
                    let m = self.tr("err.frames.no_clip").to_owned();
                    self.set_err(m);
                    return;
                }
            }
        } else {
            (self.doc(), ids)
        };
        let content = d.content();
        let mut plan = match doc.scene_export_plan(&ids, &picked, &BakeOpts::default(), content) {
            Ok(p) => p,
            Err(e) => {
                self.set_err(core_err(self.core.i18n, &e));
                return;
            }
        };
        let sheared = plan
            .diags
            .iter()
            .filter(|g| g.code == DiagCode::ShearNotRepresentable)
            .filter_map(|g| g.target.clone())
            .collect::<std::collections::HashSet<_>>()
            .len();
        let mut msg = self
            .tr(if d.bevy.is_some() {
                "msg.export.bevy_running"
            } else if d.html {
                "msg.export.html_running"
            } else {
                "msg.export.anim_glb_running"
            })
            .to_owned();
        if sheared > 0 {
            msg.push(' ');
            msg.push_str(
                &self.tr_args("msg.export.anim_shear", &[("count", &sheared.to_string())]),
            );
        }
        let guide = if content.guide { doc.guide_viewer(&mut [(doc.scenes().active(), &mut plan)]) } else { None };
        if let Some(part) = d.bevy {
            let plan = doc.one_scene_plan(plan, content, guide, automation::export_scenes::unnamed_scene(d.lang));
            self.exits.push(AnimCtrlExit::SubmitScenesExport { path: d.path, lang: d.lang, style: d.style, bevy: Some(part), plan, msg });
            return;
        }
        // 選存檔路徑與送 worker 是 files 領域的事，排出口給 adapter；
        // 路徑取消時不送出、不顯示訊息，與解耦前相同。
        self.exits.push(AnimCtrlExit::SubmitAnimExport {
            path: d.path,
            html: d.html,
            lang: d.lang,
            style: d.style,
            guide,
            plan,
            msg,
        });
    }
}

/// 文件層錯誤訊息（中文）轉成目前語言。
pub(crate) fn core_err(i18n: &i18n::I18n, e: &str) -> String {
    if e.starts_with("沒有可以輸出的實體") {
        i18n.t("err.export.no_solid").to_owned()
    } else if let Some(id) = e.strip_prefix("找不到動畫段落：") {
        i18n.t_args("err.export.clip_missing", &[("id", id)])
    } else {
        e.to_owned()
    }
}

#[cfg(test)]
#[path = "anim_export_ui_tests.rs"]
pub(crate) mod tests;
