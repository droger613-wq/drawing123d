//! 匯出含物理的 HTML 或 Bevy 專案：先在背景備好碰撞形狀（凹的物件要拆解，可能要幾秒），好了再交給匯出工作。

use super::state::App;
use automation::physics::viewer::{attach_physics, attach_play};
use drawing123d_engine::direct::WorkerTask;
use geom::interact::PlayData;
use serde_json::Value;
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
}

impl App {
    pub(super) fn export_with_physics(&mut self, task: WorkerTask) {
        let WorkerTask::ExportAnim { html: Some(html), .. } = &task else { return };
        let Some(mut interact) = html.interact.clone() else { return };
        let play = html.bevy.as_ref().and_then(|b| b.play.clone());
        let doc = self.session.doc.clone();
        let (tx, done) = std::sync::mpsc::channel();
        let job = move || {
            let mut api = automation::Api::new(automation::Paths::unrestricted());
            let made = match play {
                Some(mut play) => attach_play(&doc, &mut api.kernel, &interact, &mut play).map(|()| Made::Bevy(play)),
                None => attach_physics(&doc, &mut api.kernel, &mut interact).map(|()| Made::Html(interact)),
            };
            let _ = tx.send(made.map_err(|e| e.message));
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
                    if let WorkerTask::ExportAnim { html: Some(html), .. } = &mut p.task {
                        match (made, &mut html.bevy) {
                            (Made::Html(interact), _) => html.interact = Some(interact),
                            (Made::Bevy(play), Some(bevy)) => bevy.play = Some(play),
                            (Made::Bevy(_), None) => {}
                        }
                    }
                    self.worker.submit(p.task);
                }
                Err(e) => self.set_err(self.tr_args("err.export.physics", &[("error", &e)])),
            }
        }
    }
}
