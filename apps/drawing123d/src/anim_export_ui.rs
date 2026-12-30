//! 動畫 GLB／離線 HTML 匯出對話框（0.32.0，規劃 6.1）：選要放進檔案的
//! 段落（單段或多段），HTML 另選播放器語言。節點階層與關鍵影格由
//! `Doc::scene_export_plan` 算好，三角化與寫檔交給背景工作，桌面與網頁共用。
//!
//! 解耦邊界：本檔是 AnimCtrlCtx 的 impl，只組匯出規劃與訊息；
//! 選存檔路徑、送 worker 與靜態 GLB 分流是 files 領域的事，
//! 走出口回 adapter，路徑取消時不送出也不顯示訊息。

use crate::anim_ctrl::{AnimCtrlCtx, AnimCtrlExit};
use doc::anim_export::Interactive;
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
    /// 是否只匯出選取的物件；沒有選取時為 `None`。
    pub only_selected: Option<bool>,
    /// 匯出成 Bevy 專案時要哪些部分；HTML 與 GLB 是 `None`。
    pub bevy: Option<BevyPart>,
}

impl<'a> AnimCtrlCtx<'a> {
    /// 開啟動畫匯出對話框。HTML 預設全部段落；GLB 也預設全部，
    /// 全部取消就是靜態 GLB。
    pub(crate) fn open_anim_export(&mut self, html: bool, path: Option<PathBuf>, focus: ExportFocus) {
        let clips = self.doc()
            .anim_clips
            .iter()
            .map(|c| (c.id.clone(), c.name.clone(), matches!(focus, ExportFocus::All | ExportFocus::Animation | ExportFocus::Bevy)))
            .collect();
        let lang = ViewerLang::from_code(self.lang());
        let style = if self.core.view.display_mode == DisplayMode::RenderPreview {
            ViewerStyle::Render
        } else {
            ViewerStyle::Normal
        };
        let bevy = (focus == ExportFocus::Bevy).then_some(BevyPart::Project);
        let interact = (html && self.doc().interact.nodes.iter().any(geom::interact::InteractNode::movable))
            .then_some(matches!(focus, ExportFocus::All | ExportFocus::Interact | ExportFocus::Bevy));
        let logic = (html && self.doc().has_logic())
            .then_some(matches!(focus, ExportFocus::All | ExportFocus::Logic | ExportFocus::Bevy));
        let physics = (html && (self.doc().physics_moves() || self.doc().logic_uses_physics()))
            .then_some(matches!(focus, ExportFocus::All | ExportFocus::Physics | ExportFocus::Bevy) && self.doc().physics_moves());
        // 積木試玩會用到開場鏡頭，單獨匯出積木時也一起放
        let camera = (html && !self.doc().interact.camera.is_empty())
            .then_some(matches!(focus, ExportFocus::All | ExportFocus::Camera | ExportFocus::Logic | ExportFocus::Bevy));
        // 剛加完節點時最後一個物件還選著，互動匯出預設不受選取影響
        let only_selected = (!self.selection.is_empty()).then_some(bevy.is_none() && [interact, logic, physics, camera].iter().all(|on| *on != Some(true)));
        *self.anim_export_dialog = Some(AnimExportDialog {
            html,
            path,
            clips,
            lang,
            style,
            // 遊戲裡要能分開播
            sequence: !self.state.play_next_off && bevy.is_none(),
            interact,
            logic,
            physics,
            camera,
            only_selected,
            bevy,
        });
    }

    pub(crate) fn anim_export_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.anim_export_dialog.take() else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = self.i18n();
        let physics_blocks = self.doc().logic_uses_physics();
        let scene_note = crate::app::export_scene_note(i18n, self.doc());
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
                let needed = d.logic == Some(true) && physics_blocks;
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
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.button(i18n.t("dialog.confirm.ok")).clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if cancel {
            // 對話框已 take 出來，丟棄即關閉
        } else if confirm {
            self.run_anim_export(d);
        } else {
            *self.anim_export_dialog = Some(d);
        }
    }

    pub(crate) fn run_anim_export(&mut self, d: AnimExportDialog) {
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
        let content = Interactive {
            nodes: d.interact == Some(true),
            logic: d.logic == Some(true),
            physics: d.physics == Some(true),
            camera: d.camera == Some(true),
        };
        let plan = match doc.scene_export_plan(&ids, &picked, &BakeOpts::default(), content) {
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
        // 選存檔路徑與送 worker 是 files 領域的事，排出口給 adapter；
        // 路徑取消時不送出、不顯示訊息，與解耦前相同。
        self.exits.push(AnimCtrlExit::SubmitAnimExport {
            path: d.path,
            html: d.html,
            lang: d.lang,
            style: d.style,
            bevy: d.bevy.map(|part| (part, self.doc().play_data(content))),
            plan,
            msg,
        });
    }
}

/// 文件層錯誤訊息（中文）轉成目前語言。
fn core_err(i18n: &i18n::I18n, e: &str) -> String {
    if e.starts_with("沒有可以輸出的實體") {
        i18n.t("err.export.no_solid").to_owned()
    } else if let Some(id) = e.strip_prefix("找不到動畫段落：") {
        i18n.t_args("err.export.clip_missing", &[("id", id)])
    } else {
        e.to_owned()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::App;
    use geom::{PrimKind, Transform};
    use session::Command;

    pub(crate) fn recorded(app: &mut App) {
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        let id = app.selection()[0].clone();
        app.anim_start_recording(false);
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [80.0, 0.0, 0.0],
        });
        app.exec(Command::Translate {
            ids: vec![id],
            delta: [0.0, 50.0, 0.0],
        });
        app.anim_stop_recording();
    }

    fn wait_export(app: &mut App) {
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !app.status().contains("已匯出") {
            assert!(!app.status_is_err(), "{}", app.status());
            assert!(
                std::time::Instant::now() < deadline,
                "等待匯出逾時：{}",
                app.status()
            );
            app.poll_worker(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    }

    #[test]
    fn 錄製後匯出_html_與動畫_glb_取消全部段落就是靜態() {
        let dir = std::env::temp_dir().join(format!("d123-anim-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new();
        recorded(&mut app);

        app.open_anim_export(true, Some(dir.join("a.html")));
        let d = app.anim_output.anim_export_dialog.take().unwrap();
        assert_eq!(d.clips.len(), 1);
        assert!(d.clips[0].2, "預設勾選全部段落");
        app.run_anim_export(AnimExportDialog {
            lang: ViewerLang::En,
            ..d
        });
        wait_export(&mut app);
        let html = std::fs::read_to_string(dir.join("a.html")).unwrap();
        assert!(html.contains("<html lang=\"en\""), "播放器語言跟對話框選擇");
        assert!(html.contains("d123-glb"));
        // 預設一般模式（顯示模式非渲染預覽）→ style normal 寫進設定
        assert!(html.contains("\"style\":\"normal\""), "匯出樣式跟對話框選擇");

        app.clear_status();
        app.open_anim_export(false, Some(dir.join("a.glb")));
        let d = app.anim_output.anim_export_dialog.take().unwrap();
        app.run_anim_export(d);
        wait_export(&mut app);
        let glb = std::fs::read(dir.join("a.glb")).unwrap();
        assert!(String::from_utf8_lossy(&glb).contains("\"animations\""));

        app.clear_status();
        app.open_anim_export(false, Some(dir.join("s.glb")));
        let mut d = app.anim_output.anim_export_dialog.take().unwrap();
        d.clips.iter_mut().for_each(|c| c.2 = false);
        app.run_anim_export(d);
        wait_export(&mut app);
        let glb = std::fs::read(dir.join("s.glb")).unwrap();
        assert!(
            !String::from_utf8_lossy(&glb).contains("\"animations\""),
            "沒勾段落是靜態 GLB"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 互動節點可單獨匯出也可和動畫一起匯出() {
        let dir = std::env::temp_dir().join(format!("d123-interact-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new();
        recorded(&mut app);
        let id = app.doc().nodes[0].id().to_owned();
        let mut node = geom::interact::InteractNode::new("n", geom::anim::AnimTarget::node(id));
        node.dofs = geom::interact::Preset::Hinge.dofs();
        app.exec(Command::UpsertInteractNode { node });
        app.exec(Command::AddPrim { kind: PrimKind::Sphere, params: Default::default(), t: Transform::default() });
        let mut export = |name: &str, focus: ExportFocus| {
            app.clear_status();
            app.open_anim_export_for(true, Some(dir.join(name)), focus);
            let d = app.anim_output.anim_export_dialog.take().unwrap();
            app.run_anim_export(d);
            wait_export(&mut app);
            let html = std::fs::read_to_string(dir.join(name)).unwrap();
            (html.contains("d123_loop_mode\":"), html.contains("\"interact\":{"))
        };
        assert_eq!(export("a.html", ExportFocus::Animation), (true, false));
        assert_eq!(export("i.html", ExportFocus::Interact), (false, true));
        assert_eq!(export("all.html", ExportFocus::All), (true, true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_physics_exports_alone_or_with_animation() {
        let dir = std::env::temp_dir().join(format!("d123-physics-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new();
        recorded(&mut app);
        app.open_anim_export(true, None);
        assert_eq!(app.anim_output.anim_export_dialog.take().unwrap().physics, None, "沒有會動的物件就不列");
        let mut setup = app.doc().physics.clone();
        let target = geom::anim::AnimTarget::node(app.doc().nodes[0].id());
        setup.bodies.push(geom::physics::BodySetup::new(target, geom::physics::BodyKind::Dynamic));
        app.exec(Command::SetPhysics { setup });
        let mut export = |name: &str, focus: ExportFocus| {
            app.clear_status();
            app.open_anim_export_for(true, Some(dir.join(name)), focus);
            let d = app.anim_output.anim_export_dialog.take().unwrap();
            app.run_anim_export(d);
            wait_export(&mut app);
            let html = std::fs::read_to_string(dir.join(name)).unwrap();
            (html.contains("d123_loop_mode\":"), html.contains("id=\"d123-physics\""), html.contains("\"auto\":true"))
        };
        assert_eq!(export("p.html", ExportFocus::Physics), (false, true, true));
        assert_eq!(export("a.html", ExportFocus::Animation), (true, false, false));
        assert_eq!(export("all.html", ExportFocus::All), (true, true, true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_camera_exports_alone_or_with_animation() {
        let dir = std::env::temp_dir().join(format!("d123-camera-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new();
        recorded(&mut app);
        app.open_anim_export(true, None);
        assert_eq!(app.anim_output.anim_export_dialog.take().unwrap().camera, None, "沒有設定就不列");
        let setup = geom::interact::CameraSetup { lock_turn: true, ..Default::default() };
        app.exec(Command::SetInteractCamera { setup });
        let mut export = |name: &str, focus: ExportFocus| {
            app.clear_status();
            app.open_anim_export_for(true, Some(dir.join(name)), focus);
            let d = app.anim_output.anim_export_dialog.take().unwrap();
            app.run_anim_export(d);
            wait_export(&mut app);
            let html = std::fs::read_to_string(dir.join(name)).unwrap();
            (html.contains("d123_loop_mode\":"), html.contains("\"lockTurn\":true"))
        };
        assert_eq!(export("c.html", ExportFocus::Camera), (false, true));
        assert_eq!(export("a.html", ExportFocus::Animation), (true, false));
        assert_eq!(export("all.html", ExportFocus::All), (true, true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bevy_project_carries_the_model_and_the_original_file() {
        let dir = std::env::temp_dir().join(format!("d123-bevy-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new();
        recorded(&mut app);
        let id = app.doc().nodes[0].id().to_owned();
        app.open_anim_export_for(true, Some(dir.join("door.zip")), ExportFocus::Bevy);
        let d = app.anim_output.anim_export_dialog.take().unwrap();
        assert_eq!((d.bevy, d.sequence, d.clips.len()), (Some(BevyPart::Project), false, 1));
        app.run_anim_export(d);
        wait_export(&mut app);
        let zip = std::fs::read(dir.join("door.zip")).unwrap();
        let files = geom::dx123::read_zip(&zip).unwrap();
        let text = |name: &str| String::from_utf8_lossy(&files.iter().find(|f| f.name == name).unwrap().data).into_owned();
        assert!(text("src/main.rs").contains("door"));
        assert!(text("drawing123d/src/scene.glb").contains(&format!("\"d123\":{{\"id\":\"{id}\"")));
        assert_eq!(text("drawing123d/source.d123"), app.doc().to_project_json().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 對話框畫得出來() {
        let mut app = App::new();
        recorded(&mut app);
        app.open_anim_export(true, None);
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.anim_export_dialog_ui(ui.ctx())
        });
        out.textures_delta.clear();
        assert!(app.anim_output.anim_export_dialog.is_some());
    }
}
