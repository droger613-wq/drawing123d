//! 動畫 GLB／離線 HTML 匯出對話框（0.32.0，規劃 6.1）：選要放進檔案的
//! 段落（單段或多段），HTML 另選播放器語言。節點階層與關鍵影格由
//! `Doc::anim_export_plan` 算好，三角化與寫檔交給背景工作，桌面與網頁共用。

use crate::{App, ExportKind};
use drawing123d_engine::anim_export::HtmlOpts;
use drawing123d_engine::direct::WorkerTask;
use eframe::egui;
use geom::anim::DiagCode;
use geom::anim::bake::BakeOpts;
use geom::viewer_html::{ViewerLang, ViewerStyle};
use viewport::DisplayMode;
use std::path::PathBuf;
use ui_kit::LIGHT_CAD;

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
}

impl App {
    /// 開啟動畫匯出對話框。HTML 預設全部段落；GLB 也預設全部，
    /// 全部取消就是靜態 GLB。
    pub(crate) fn open_anim_export(&mut self, html: bool, path: Option<PathBuf>) {
        let clips = self
            .session
            .doc
            .anim_clips
            .iter()
            .map(|c| (c.id.clone(), c.name.clone(), true))
            .collect();
        let lang = ViewerLang::from_code(self.i18n.current_lang());
        let style = if self.display_mode == DisplayMode::RenderPreview {
            ViewerStyle::Render
        } else {
            ViewerStyle::Normal
        };
        self.anim_export_dialog = Some(AnimExportDialog {
            html,
            path,
            clips,
            lang,
            style,
            sequence: !self.anim.play_next_off,
        });
    }

    pub(crate) fn anim_export_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.anim_export_dialog else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = &self.i18n;
        egui::Modal::new(egui::Id::unique("anim_export_dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            let (title, note) = if d.html {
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
            ui.checkbox(&mut d.sequence, i18n.t("dialog.frames.sequence"))
                .on_hover_text(i18n.t("dialog.frames.sequence_tip"));
            if d.html {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(i18n.t("dialog.anim_export.style"));
                    ui.radio_value(
                        &mut d.style,
                        ViewerStyle::Normal,
                        i18n.t("dialog.anim_export.style_normal"),
                    );
                    ui.radio_value(
                        &mut d.style,
                        ViewerStyle::Render,
                        i18n.t("dialog.anim_export.style_render"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label(i18n.t("dialog.anim_export.lang"));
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
            self.anim_export_dialog = None;
        } else if confirm && let Some(d) = self.anim_export_dialog.take() {
            self.run_anim_export(d);
        }
    }

    fn run_anim_export(&mut self, d: AnimExportDialog) {
        let ids: Vec<String> = d
            .clips
            .iter()
            .filter(|c| c.2)
            .map(|c| c.0.clone())
            .collect();
        // GLB 沒勾段落 = 原本的靜態 GLB
        if !d.html && ids.is_empty() {
            self.export_glb_static(d.path);
            return;
        }
        let sel = self.session.selection.clone();
        let picked =
            |top: &str, id: &str| sel.is_empty() || sel.iter().any(|s| s == top || s == id);
        // 全部段落接續匯出（0.38.1）：勾選段落依清單順序合併成一段
        // （跳過 0 秒空段落），只匯出一條接續動畫。
        let merged_doc;
        let (doc, ids) = if d.sequence {
            let selected: Vec<geom::anim::AnimClip> = self
                .session
                .doc
                .anim_clips
                .iter()
                .filter(|c| ids.contains(&c.id))
                .cloned()
                .collect();
            let seq_name = self.tr("dialog.frames.sequence").to_owned();
            match geom::anim::timing::merge_clips_sequential(&selected, "sequence", &seq_name) {
                Some(merged) => {
                    let mut doc = self.session.doc.clone();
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
            (&self.session.doc, ids)
        };
        let plan = match doc.anim_export_plan(&ids, &picked, &BakeOpts::default()) {
            Ok(p) => p,
            Err(e) => {
                self.set_err(core_err(self, &e));
                return;
            }
        };
        let kind = if d.html {
            ExportKind::Html
        } else {
            ExportKind::Glb
        };
        let Some(path) = self.export_path(d.path, kind) else {
            return;
        };
        let html = d.html.then(|| HtmlOpts {
            title: path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Drawing123D")
                .to_owned(),
            lang: d.lang,
            style: d.style,
            clips: plan.animations.iter().map(|a| a.extras.clone()).collect(),
        });
        let sheared = plan
            .diags
            .iter()
            .filter(|g| g.code == DiagCode::ShearNotRepresentable)
            .filter_map(|g| g.target.clone())
            .collect::<std::collections::HashSet<_>>()
            .len();
        self.worker.submit(WorkerTask::ExportAnim {
            path,
            meshes: plan.meshes,
            nodes: plan.nodes,
            animations: plan.animations,
            linear: 0.1,
            html,
        });
        let mut msg = self
            .tr(if d.html {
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
        self.set_ok(msg);
    }
}

/// 文件層錯誤訊息（中文）轉成目前語言。
fn core_err(app: &App, e: &str) -> String {
    if e.starts_with("沒有可以輸出的實體") {
        app.tr("err.export.no_solid").to_owned()
    } else if let Some(id) = e.strip_prefix("找不到動畫段落：") {
        app.tr_args("err.export.clip_missing", &[("id", id)])
    } else {
        e.to_owned()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use geom::{PrimKind, Transform};
    use session::Command;

    pub(crate) fn recorded(app: &mut App) {
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        let id = app.session.selection[0].clone();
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
        while !app.status.contains("已匯出") {
            assert!(!app.status_err, "{}", app.status);
            assert!(
                std::time::Instant::now() < deadline,
                "等待匯出逾時：{}",
                app.status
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
        let d = app.anim_export_dialog.take().unwrap();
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

        app.status.clear();
        app.open_anim_export(false, Some(dir.join("a.glb")));
        let d = app.anim_export_dialog.take().unwrap();
        app.run_anim_export(d);
        wait_export(&mut app);
        let glb = std::fs::read(dir.join("a.glb")).unwrap();
        assert!(String::from_utf8_lossy(&glb).contains("\"animations\""));

        app.status.clear();
        app.open_anim_export(false, Some(dir.join("s.glb")));
        let mut d = app.anim_export_dialog.take().unwrap();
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
    fn 對話框畫得出來() {
        let mut app = App::new();
        recorded(&mut app);
        app.open_anim_export(true, None);
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.anim_export_dialog_ui(ui.ctx())
        });
        out.textures_delta.clear();
        assert!(app.anim_export_dialog.is_some());
    }
}
