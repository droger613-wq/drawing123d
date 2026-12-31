//! 匯出對話框裡「放進哪些內容」與「哪些場景」的部分，以及全部場景一次匯出成 HTML 或 Bevy 專案。
//!
//! 同 anim_export_ui.rs，這裡只組匯出規劃與訊息；補物理資料、選存檔路徑與送背景工作在 adapter。

use crate::anim_ctrl::{AnimCtrlCtx, AnimCtrlExit};
use crate::anim_export_ui::{AnimExportDialog, ExportFocus, core_err};
use automation::export_scenes::unnamed_scene;
use doc::Doc;
use doc::anim_export::Interactive;
use doc::scenes_export::ScenesChoice;
use eframe::egui::{self, Ui};
use geom::anim::bake::BakeOpts;
use geom::interact::InteractNode;
use geom::viewer_html::{ViewerLang, ViewerStyle};
use i18n::I18n;

/// 全部場景時，段落清單只有一項，代表每個場景的全部段落。
const EVERY_CLIP: &str = "*";

impl AnimExportDialog {
    pub(crate) fn content(&self) -> Interactive {
        Interactive {
            nodes: self.interact == Some(true),
            logic: self.logic == Some(true),
            physics: self.physics == Some(true),
            camera: self.camera == Some(true),
            guide: self.guide == Some(true),
            motions: self.motions == Some(true),
        }
    }
}

impl AnimCtrlCtx<'_> {
    /// 依場景範圍列出可以放的內容；任何一個場景有就列出來。
    pub(crate) fn fill_export_contents(&self, d: &mut AnimExportDialog) {
        use ExportFocus::{All, Animation, Bevy, Camera, Guide, Interact, Logic, Physics};
        let every = d.scenes == Some(true);
        let docs: Vec<Doc> = if every { self.doc().scene_docs().collect() } else { Vec::new() };
        let list: Vec<&Doc> = if every { docs.iter().collect() } else { vec![self.doc()] };
        let any = |test: &dyn Fn(&Doc) -> bool| list.iter().any(|doc| test(doc));
        let (html, focus) = (d.html, d.focus);
        let clips_on = matches!(focus, All | Animation | Bevy);
        d.clips = if !every {
            self.doc().anim_clips.iter().map(|c| (c.id.clone(), c.name.clone(), clips_on)).collect()
        } else if any(&|doc| !doc.anim_clips.is_empty()) {
            vec![(EVERY_CLIP.into(), self.core.i18n.t("dialog.anim_export.every_clip").to_owned(), clips_on)]
        } else {
            Vec::new()
        };
        let moves = any(&Doc::physics_moves);
        d.physics_needed = any(&Doc::logic_uses_physics);
        d.interact = (html && any(&|doc| doc.interact.nodes.iter().any(InteractNode::movable)))
            .then_some(matches!(focus, All | Interact | Bevy));
        d.logic = (html && any(&Doc::has_logic)).then_some(matches!(focus, All | Logic | Bevy));
        d.physics = (html && (moves || d.physics_needed)).then_some(matches!(focus, All | Physics | Bevy) && moves);
        // 積木試玩會用到開場鏡頭，單獨匯出積木時也一起放
        d.camera = (html && any(&|doc| !doc.interact.camera.is_empty())).then_some(matches!(focus, All | Camera | Logic | Bevy));
        let told = |doc: &Doc| doc.guide.steps.iter().any(|s| s.scene == doc.scenes().active());
        d.guide = (html && any(&told)).then_some(matches!(focus, All | Guide | Bevy));
        d.motions = (d.bevy.is_some() && any(&Doc::has_motions)).then_some(true);
        // 剛加完節點時最後一個物件還選著，互動匯出預設不受選取影響
        let still = [d.interact, d.logic, d.physics, d.camera, d.guide].iter().all(|on| *on != Some(true));
        d.only_selected = (!every && !self.selection.is_empty()).then_some(d.bevy.is_none() && still);
    }

    /// 全部場景放進一份 HTML 或一個 Bevy 專案。
    pub(crate) fn run_scenes_export(&mut self, d: AnimExportDialog) {
        let i18n = self.core.i18n;
        let choice = ScenesChoice {
            clips: d.clips.iter().any(|c| c.2),
            sequence: d.sequence.then(|| i18n.t("dialog.frames.sequence")),
            content: d.content(),
            unnamed: unnamed_scene(d.lang),
        };
        let plan = match self.doc().scenes_export_plan(choice, &BakeOpts::default()) {
            Ok(plan) => plan,
            Err(e) => {
                self.set_err(core_err(i18n, &e));
                return;
            }
        };
        let running = if d.bevy.is_some() { "msg.export.bevy_running" } else { "msg.export.html_running" };
        let mut msg = i18n.t(running).to_owned();
        if !plan.empty.is_empty() {
            let names = plan.empty.join(i18n.t("msg.export.name_sep"));
            msg = format!("{msg} {}", i18n.t_args("msg.export.scene_empty", &[("names", &names)]));
        }
        self.exits.push(AnimCtrlExit::SubmitScenesExport { path: d.path, lang: d.lang, style: d.style, bevy: d.bevy, plan, msg });
    }
}

/// 要放全部場景還是只放目前的；只有一個場景時不顯示。
pub(crate) fn scenes_choice_ui(ui: &mut Ui, i18n: &I18n, doc: &Doc, scenes: &mut Option<bool>) {
    let Some(all) = scenes else { return };
    ui.add_space(4.0);
    ui.label(egui::RichText::new(i18n.t("dialog.anim_export.scenes")).strong());
    let count = doc.scenes().list().len().to_string();
    ui.radio_value(all, true, i18n.t_args("dialog.anim_export.scenes_all", &[("count", &count)]))
        .on_hover_text(i18n.t("dialog.anim_export.scenes_all_tip"));
    let name = crate::app::active_scene_name(i18n, doc);
    ui.radio_value(all, false, i18n.t_args("dialog.anim_export.scenes_one", &[("name", name)]));
}

/// 互動內容、樣式與語言；HTML 與 Bevy 專案才有。
pub(crate) fn html_options_ui(ui: &mut Ui, i18n: &I18n, d: &mut AnimExportDialog) {
    ui.add_space(4.0);
    let with_logic = d.logic == Some(true);
    if let Some(on) = &mut d.interact {
        // 積木要移動節點，放了積木就一定有節點
        let mut shown = *on || with_logic;
        let label = i18n.t("dialog.anim_export.interact");
        let r = ui
            .add_enabled(!with_logic, egui::Checkbox::new(&mut shown, label))
            .on_hover_text(i18n.t("dialog.anim_export.interact_tip"))
            .on_disabled_hover_text(i18n.t("dialog.anim_export.interact_needed"));
        if r.changed() {
            *on = shown;
        }
    }
    if let Some(on) = &mut d.logic {
        ui.checkbox(on, i18n.t("dialog.anim_export.logic"))
            .on_hover_text(i18n.t("dialog.anim_export.logic_tip"));
    }
    let needed = d.logic == Some(true) && d.physics_needed;
    if let Some(on) = &mut d.physics {
        let mut shown = *on || needed;
        let r = ui
            .add_enabled(!needed, egui::Checkbox::new(&mut shown, i18n.t("dialog.anim_export.physics")))
            .on_hover_text(i18n.t("dialog.anim_export.physics_tip"))
            .on_disabled_hover_text(i18n.t("dialog.anim_export.physics_needed"));
        if r.changed() {
            *on = shown;
        }
    }
    if let Some(on) = &mut d.camera {
        ui.checkbox(on, i18n.t("dialog.anim_export.camera"))
            .on_hover_text(i18n.t("dialog.anim_export.camera_tip"));
    }
    if let Some(on) = &mut d.guide {
        ui.checkbox(on, i18n.t("dialog.anim_export.guide"))
            .on_hover_text(i18n.t("dialog.anim_export.guide_tip"));
    }
    if let Some(on) = &mut d.motions {
        ui.checkbox(on, i18n.t("dialog.anim_export.motions"))
            .on_hover_text(i18n.t("dialog.anim_export.motions_tip"));
    }
    if let Some(on) = &mut d.only_selected {
        ui.checkbox(on, i18n.t("dialog.anim_export.only_selected"));
    }
    if d.bevy.is_none() {
        ui.horizontal(|ui| {
            ui.label(i18n.t("dialog.anim_export.style"));
            ui.radio_value(&mut d.style, ViewerStyle::Normal, i18n.t("dialog.anim_export.style_normal"));
            ui.radio_value(&mut d.style, ViewerStyle::Render, i18n.t("dialog.anim_export.style_render"));
        });
    }
    ui.horizontal(|ui| {
        let label = if d.bevy.is_some() { "dialog.anim_export.lang_bevy" } else { "dialog.anim_export.lang" };
        ui.label(i18n.t(label));
        ui.radio_value(&mut d.lang, ViewerLang::ZhTw, "繁體中文");
        ui.radio_value(&mut d.lang, ViewerLang::En, "English");
    });
}

#[cfg(test)]
#[path = "scenes_export_ui_tests.rs"]
mod tests;
