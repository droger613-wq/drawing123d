//! 匯出含物理的 HTML 或 Bevy 專案，以及全部場景的 HTML：先在背景備好碰撞形狀
//! （凹的物件要拆解，可能要幾秒），好了再交給匯出工作。

use super::state::App;
use automation::ApiError;
use automation::export_scenes::{html_scenes, scenes_opts};
use automation::physics::viewer::{attach_physics, attach_play};
use doc::scenes_export::ScenesPlan;
use drawing123d_engine::anim_export::HtmlOpts;
use drawing123d_engine::direct::WorkerTask;
use geom::interact::PlayData;
use geom::viewer_html::{ViewerLang, ViewerStyle};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

/// 等物理資料的匯出。
pub(crate) struct PendingExport {
    task: WorkerTask,
    done: Receiver<Result<Made, String>>,
}

/// 補上物理的資料。
enum Made {
    Html(Value),
    Bevy(PlayData),
    Scenes(Box<HtmlOpts>),
}

impl Made {
    fn put(self, html: &mut Option<HtmlOpts>) {
        match (self, html) {
            (Made::Scenes(made), html) => *html = Some(*made),
            (Made::Html(interact), Some(html)) => html.interact = Some(interact),
            (Made::Bevy(play), Some(html)) => {
                if let Some(bevy) = &mut html.bevy {
                    bevy.play = Some(play);
                }
            }
            (_, None) => {}
        }
    }
}

impl App {
    pub(super) fn export_with_physics(&mut self, task: WorkerTask) {
        let WorkerTask::ExportAnim { html: Some(html), .. } = &task else { return };
        let Some(mut interact) = html.interact.clone() else { return };
        let play = html.bevy.as_ref().and_then(|b| b.play.clone());
        let doc = self.session.doc.clone();
        self.export_after(task, move |api| match play {
            Some(mut play) => attach_play(&doc, &mut api.kernel, &interact, &mut play).map(|()| Made::Bevy(play)),
            None => attach_physics(&doc, &mut api.kernel, &mut interact).map(|()| Made::Html(interact)),
        });
    }

    /// 全部場景放進一份 HTML。
    pub(super) fn export_all_scenes(&mut self, path: PathBuf, lang: ViewerLang, style: ViewerStyle, plan: ScenesPlan) {
        let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Drawing123D").to_owned();
        let task = WorkerTask::ExportAnim {
            path,
            meshes: Vec::new(),
            nodes: Vec::new(),
            animations: Vec::new(),
            linear: 0.1,
            html: None,
        };
        self.export_after(task, move |api| {
            let scenes = html_scenes(&mut api.kernel, plan)?;
            Ok(Made::Scenes(Box::new(scenes_opts(title, lang, style, scenes))))
        });
    }

    /// 在背景做完 `make` 再送出匯出工作。
    fn export_after(&mut self, task: WorkerTask, make: impl FnOnce(&mut automation::Api) -> Result<Made, ApiError> + Send + 'static) {
        let (tx, done) = std::sync::mpsc::channel();
        let job = move || {
            let mut api = automation::Api::new(automation::Paths::unrestricted());
            let _ = tx.send(make(&mut api).map_err(|e| e.message));
        };
        self.anim_output.pending_exports.push(PendingExport { task, done });
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(job);
        #[cfg(target_arch = "wasm32")]
        job();
    }

    pub(super) fn poll_physics_exports(&mut self, ctx: &eframe::egui::Context) {
        for mut p in std::mem::take(&mut self.anim_output.pending_exports) {
            let made = match p.done.try_recv() {
                Ok(made) => made,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(50));
                    self.anim_output.pending_exports.push(p);
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err("stopped".into()),
            };
            match made {
                Ok(made) => {
                    if let WorkerTask::ExportAnim { html, .. } = &mut p.task {
                        made.put(html);
                    }
                    self.worker.submit(p.task);
                }
                Err(e) => self.set_err(self.tr_args("err.export.physics", &[("error", &e)])),
            }
        }
    }
}
