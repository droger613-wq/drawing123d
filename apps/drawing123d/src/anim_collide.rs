//! 動畫碰撞預覽（0.50.0 P1a）：在動畫分頁檢查選中段落播放時零件會不會撞到。
//!
//! 輸入由 `Doc::collide_plan` 產生（和播放、匯出同一份姿態計算），三角化與搜尋
//! 交給背景工作（`WorkerTask::Collide`），桌面版搜尋另開執行緒、可取消；網頁版
//! 只有單一執行緒，按下後畫面會停到算完。結果只讀不改模型，不進復原。

use crate::App;
use collide::{CollideOpts, CollideReport, Control, EventKind, LimitCode, ShapeMode, Verdict};
use drawing123d_engine::direct::WorkerTask;
use eframe::egui::{self, Color32, Context, Id, LayerId, Order, RichText, Stroke, Ui};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use ui_kit::LIGHT_CAD;

const BAD: Color32 = Color32::from_rgb(0xD9, 0x3A, 0x2B);
const GOOD: Color32 = Color32::from_rgb(0x15, 0x80, 0x3D);
const WARN: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);

struct Running {
    request_id: u64,
    ctl: Arc<Control>,
}

/// 一次檢查的結果，連同當時的段落與文件版本（之後改了模型就標示可能過時）。
pub(crate) struct Result_ {
    pub clip_id: String,
    pub doc_rev: u64,
    pub report: CollideReport,
}

pub(crate) struct CollideUi {
    pub tol: f64,
    pub shape: ShapeMode,
    /// 碰到就停：檢查只留最早的接觸；播放經過該時間點時停下。
    pub stop: bool,
    /// 只檢查目前選取的物件。
    pub only_selected: bool,
    /// 這次查詢忽略的配對（實體 id）；不存進文件。
    pub ignore: Vec<(String, String, String)>,
    running: Option<Running>,
    next_id: u64,
    pub result: Option<Result_>,
    /// 結果列表中點選的事件（畫面上標出接觸位置）。
    pub focus: Option<usize>,
}

impl Default for CollideUi {
    fn default() -> Self {
        Self {
            tol: 0.01,
            shape: ShapeMode::Mesh,
            stop: false,
            only_selected: false,
            ignore: Vec::new(),
            running: None,
            next_id: 0,
            result: None,
            focus: None,
        }
    }
}

impl CollideUi {
    /// 「碰到就停」時，播放要停下的時間：這一段、這一版模型的最早接觸。
    pub(crate) fn stop_time(&self, clip_id: &str, doc_rev: u64) -> Option<f64> {
        if !self.stop {
            return None;
        }
        let r = self.result.as_ref()?;
        if r.clip_id != clip_id || r.doc_rev != doc_rev {
            return None;
        }
        r.report
            .events
            .iter()
            .filter(|e| e.kind == EventKind::Contact)
            .map(|e| e.t)
            .min_by(f64::total_cmp)
    }

    pub(crate) fn is_running(&self) -> bool {
        self.running.is_some()
    }
}

fn kind_key(k: EventKind) -> &'static str {
    match k {
        EventKind::InitialOverlap => "panel.anim.collide_initial_overlap",
        EventKind::InitialTouch => "panel.anim.collide_initial_touch",
        EventKind::Contact => "panel.anim.collide_contact",
    }
}

fn limit_key(c: LimitCode) -> &'static str {
    match c {
        LimitCode::ScaleChange => "panel.anim.collide_lim_scale",
        LimitCode::NotRigid => "panel.anim.collide_lim_not_rigid",
        LimitCode::OpenMesh => "panel.anim.collide_lim_open_mesh",
        LimitCode::NoMesh => "panel.anim.collide_lim_no_mesh",
        LimitCode::Unsupported => "panel.anim.collide_lim_unsupported",
        LimitCode::Cancelled => "panel.anim.collide_lim_cancelled",
    }
}

fn shape_key(s: ShapeMode) -> &'static str {
    match s {
        ShapeMode::Mesh => "panel.anim.collide_shape_mesh",
        ShapeMode::Hull => "panel.anim.collide_shape_hull",
        ShapeMode::Convex => "panel.anim.collide_shape_convex",
    }
}

fn num(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    };
    if s == "-0" { "0".into() } else { s }
}

impl App {
    fn anim_collide_start(&mut self, clip_id: &str) {
        let sel: Vec<String> = self.session.selection.clone();
        let only = self.anim.collide.only_selected && !sel.is_empty();
        let picked = |top: &str, id: &str| !only || sel.iter().any(|s| s == top || s == id);
        let plan = match self.session.doc.collide_plan(Some(clip_id), &picked) {
            Ok(p) => p,
            Err(e) => {
                let msg = if e.contains("沒有可以檢查") {
                    self.tr("err.anim.collide_empty").to_owned()
                } else {
                    e
                };
                self.set_err(msg);
                return;
            }
        };
        let c = &mut self.anim.collide;
        let opts = CollideOpts {
            contact_tol: c.tol,
            shape: c.shape,
            ignore: c.ignore.iter().map(|(a, b, _)| (a.clone(), b.clone())).collect(),
            stop_at_first: c.stop,
            ..CollideOpts::default()
        };
        c.next_id += 1;
        let ctl = Arc::new(Control::default());
        c.running = Some(Running {
            request_id: c.next_id,
            ctl: ctl.clone(),
        });
        c.focus = None;
        let request_id = c.next_id;
        self.worker.submit(WorkerTask::Collide {
            request_id,
            plan: Arc::new(plan),
            opts,
            ctl,
        });
    }

    /// 背景工作回報結果。
    pub(crate) fn anim_collide_done(
        &mut self,
        request_id: u64,
        result: Result<CollideReport, String>,
    ) {
        let c = &mut self.anim.collide;
        if c.running.as_ref().map(|r| r.request_id) != Some(request_id) {
            return;
        }
        c.running = None;
        match result {
            Ok(report) => {
                let clip_id = report.clip_id.clone().unwrap_or_default();
                c.focus = report.events.iter().position(|e| e.kind == EventKind::Contact);
                let jump = c.focus.map(|k| report.events[k].t);
                let msg = match report.verdict {
                    Verdict::Contact => self.tr_args(
                        "msg.anim.collide_contact",
                        &[("count", &report.events.len().to_string())],
                    ),
                    Verdict::NoContact => self.tr("msg.anim.collide_none").to_owned(),
                    Verdict::Unverified => self.tr("msg.anim.collide_unverified").to_owned(),
                };
                self.anim.collide.result = Some(Result_ {
                    clip_id,
                    doc_rev: self.doc_rev,
                    report,
                });
                if let Some(t) = jump {
                    self.anim_collide_seek(t);
                }
                self.set_ok(msg);
            }
            Err(e) => self.set_err(e),
        }
    }

    fn anim_collide_seek(&mut self, t: f64) {
        self.anim.t = t;
        self.anim.set_clock(t);
        self.anim.playing = false;
        self.anim.previewing = true;
    }

    /// 動畫分頁的「碰撞檢查」區塊。
    pub(crate) fn anim_collide_ui(&mut self, ui: &mut Ui) {
        let Some(clip_id) = self.anim.clip.clone() else {
            return;
        };
        let title = self.tr("panel.anim.collide_title").to_owned();
        let mut start = false;
        let mut cancel = false;
        let mut seek = None;
        let mut ignore_add: Option<(String, String, String)> = None;
        let mut ignore_remove = None;
        egui::CollapsingHeader::new(title)
            .id_salt("anim_collide")
            .show(ui, |ui| {
                ui.label(
                    RichText::new(self.tr("panel.anim.collide_tip"))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                if cfg!(target_arch = "wasm32") {
                    ui.label(
                        RichText::new(self.tr("panel.anim.collide_web_note"))
                            .size(11.0)
                            .color(WARN),
                    );
                }
                let mut c_tol = self.anim.collide.tol;
                let mut c_shape = self.anim.collide.shape;
                let mut c_stop = self.anim.collide.stop;
                let mut c_only = self.anim.collide.only_selected;
                ui.horizontal(|ui| {
                    ui.label(self.tr("panel.anim.collide_tol"));
                    ui.add(
                        egui::DragValue::new(&mut c_tol)
                            .range(0.0001..=100.0)
                            .speed(0.01)
                            .max_decimals(4)
                            .suffix(" mm"),
                    )
                    .on_hover_text(self.tr("panel.anim.collide_tol_tip"));
                });
                ui.horizontal(|ui| {
                    ui.label(self.tr("panel.anim.collide_shape"));
                    egui::ComboBox::from_id_salt("anim_collide_shape")
                        .selected_text(self.tr(shape_key(c_shape)))
                        .show_ui(ui, |ui| {
                            for s in [ShapeMode::Mesh, ShapeMode::Hull, ShapeMode::Convex] {
                                ui.selectable_value(&mut c_shape, s, self.tr(shape_key(s)));
                            }
                        });
                })
                .response
                .on_hover_text(self.tr("panel.anim.collide_shape_tip"));
                ui.checkbox(&mut c_stop, self.tr("panel.anim.collide_stop"))
                    .on_hover_text(self.tr("panel.anim.collide_stop_tip"));
                ui.add_enabled(
                    !self.session.selection.is_empty(),
                    egui::Checkbox::new(&mut c_only, self.tr("panel.anim.collide_only_selected")),
                );
                {
                    let c = &mut self.anim.collide;
                    c.tol = c_tol;
                    c.shape = c_shape;
                    c.stop = c_stop;
                    c.only_selected = c_only;
                }
                if !self.anim.collide.ignore.is_empty() {
                    ui.label(RichText::new(self.tr("panel.anim.collide_ignored")).strong());
                    for (k, (_, _, label)) in self.anim.collide.ignore.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(label).size(11.5));
                            if ui
                                .small_button("✕")
                                .on_hover_text(self.tr("panel.anim.collide_unignore"))
                                .clicked()
                            {
                                ignore_remove = Some(k);
                            }
                        });
                    }
                }
                ui.horizontal(|ui| {
                    if let Some(run) = &self.anim.collide.running {
                        let done = run.ctl.done.load(Ordering::Relaxed);
                        let total = run.ctl.total.load(Ordering::Relaxed);
                        let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_width(120.0)
                                .text(self.tr("panel.anim.collide_running")),
                        );
                        if ui.button(self.tr("panel.anim.collide_cancel")).clicked() {
                            cancel = true;
                        }
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    } else if ui
                        .button(RichText::new(self.tr("panel.anim.collide_run")).strong())
                        .on_hover_text(self.tr("panel.anim.collide_run_tip"))
                        .clicked()
                    {
                        start = true;
                    }
                });
                let Some(res) = &self.anim.collide.result else {
                    return;
                };
                if res.clip_id != clip_id {
                    return;
                }
                let rep = &res.report;
                if res.doc_rev != self.doc_rev {
                    ui.label(
                        RichText::new(self.tr("panel.anim.collide_stale"))
                            .size(11.0)
                            .color(WARN),
                    );
                }
                let (vkey, color) = match rep.verdict {
                    Verdict::Contact => ("panel.anim.collide_verdict_contact", BAD),
                    Verdict::NoContact => ("panel.anim.collide_verdict_none", GOOD),
                    Verdict::Unverified => ("panel.anim.collide_verdict_unverified", WARN),
                };
                ui.label(RichText::new(self.tr(vkey)).strong().color(color));
                for (k, e) in rep.events.iter().enumerate() {
                    let mut line = format!(
                        "{} s  {}  {} ↔ {}",
                        num(e.t, 3),
                        self.tr(kind_key(e.kind)),
                        e.a.name,
                        e.b.name
                    );
                    for m in [&e.a_motion, &e.b_motion] {
                        if m.angle_deg.abs() > 1e-6 {
                            line.push_str(&format!("  {}°", num(m.angle_deg, 2)));
                            break;
                        }
                    }
                    if let Some(d) = e.depth {
                        line.push_str(&format!(
                            "  {}",
                            self.tr_args("panel.anim.collide_depth", &[("mm", &num(d, 3))])
                        ));
                    }
                    ui.horizontal(|ui| {
                        let focused = self.anim.collide.focus == Some(k);
                        if ui
                            .selectable_label(focused, RichText::new(line).size(11.5))
                            .on_hover_text(self.tr("panel.anim.collide_jump_tip"))
                            .clicked()
                        {
                            seek = Some((k, e.t));
                        }
                        if ui
                            .small_button(self.tr("panel.anim.collide_ignore"))
                            .on_hover_text(self.tr("panel.anim.collide_ignore_tip"))
                            .clicked()
                        {
                            ignore_add = Some((
                                e.a.id.clone(),
                                e.b.id.clone(),
                                format!("{} ↔ {}", e.a.name, e.b.name),
                            ));
                        }
                    });
                }
                for l in &rep.limitations {
                    let who = l.body.as_ref().map(|b| b.name.as_str()).unwrap_or("");
                    let text = self.tr_args(
                        limit_key(l.code),
                        &[("name", who), ("t0", &num(l.t0, 3)), ("t1", &num(l.t1, 3))],
                    );
                    ui.label(RichText::new(text).size(11.0).color(WARN));
                }
                ui.label(
                    RichText::new(self.tr_args(
                        "panel.anim.collide_method",
                        &[
                            ("shape", self.tr(shape_key(rep.method.shape))),
                            ("tol", &num(rep.method.contact_tol, 4)),
                            ("pairs", &rep.stats.pairs.to_string()),
                            ("ms", &num(rep.stats.elapsed_ms, 0)),
                        ],
                    ))
                    .size(10.5)
                    .color(LIGHT_CAD.muted),
                );
            });
        if let Some(k) = ignore_remove {
            self.anim.collide.ignore.remove(k);
        }
        if let Some(p) = ignore_add
            && !self.anim.collide.ignore.iter().any(|q| {
                (q.0 == p.0 && q.1 == p.1) || (q.0 == p.1 && q.1 == p.0)
            })
        {
            self.anim.collide.ignore.push(p);
        }
        if let Some((k, t)) = seek {
            self.anim.collide.focus = Some(k);
            self.anim_collide_seek(t);
        }
        if cancel && let Some(run) = &self.anim.collide.running {
            run.ctl.cancel.store(true, Ordering::Relaxed);
        }
        if start {
            self.anim_collide_start(&clip_id);
        }
    }

    /// 在畫面上標出目前點選的接觸位置與兩件的名稱。
    pub(crate) fn anim_collide_overlay_ui(&self, ctx: &Context, stage: egui::Rect) {
        let c = &self.anim.collide;
        let (Some(res), Some(k)) = (&c.result, c.focus) else {
            return;
        };
        if Some(&res.clip_id) != self.anim.clip.as_ref() || !self.anim.previewing {
            return;
        }
        let Some(e) = res.report.events.get(k) else {
            return;
        };
        // 只在時間軸停在該事件附近時標示，播放走遠就不畫
        if (self.anim.t - e.t).abs() > 1e-3 {
            return;
        }
        let Some(p) = e.point else {
            return;
        };
        let Some([x, y]) = self.camera.world_to_screen(
            glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32),
            stage.width(),
            stage.height(),
        ) else {
            return;
        };
        let at = stage.min + egui::vec2(x, y);
        let painter = ctx
            .layer_painter(LayerId::new(Order::Foreground, Id::new("anim_collide_overlay")))
            .with_clip_rect(stage);
        painter.circle_stroke(at, 9.0, Stroke::new(2.5, BAD));
        painter.circle_filled(at, 3.0, BAD);
        painter.text(
            at + egui::vec2(12.0, -12.0),
            egui::Align2::LEFT_BOTTOM,
            format!("{} ↔ {}", e.a.name, e.b.name),
            egui::FontId::proportional(12.0),
            BAD,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::{PrimKind, Transform};
    use session::Command;

    /// 兩個 20 mm 方塊相距 60 mm，錄一段 A 往 B 移動 80 mm：中途會碰到。
    fn scene(app: &mut App) -> String {
        app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
        let b = app.session.selection[0].clone();
        app.exec(Command::Translate { ids: vec![b], delta: [60.0, 0.0, 0.0] });
        app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
        let a = app.session.selection[0].clone();
        app.anim_start_recording(false);
        app.exec(Command::Translate { ids: vec![a], delta: [80.0, 0.0, 0.0] });
        app.anim_stop_recording();
        let clip = app.session.doc.anim_clips[0].id.clone();
        app.anim.clip = Some(clip.clone());
        clip
    }

    fn wait(app: &mut App) {
        let ctx = egui::Context::default();
        for _ in 0..600 {
            app.poll_worker(&ctx);
            if !app.anim.collide.is_running() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("碰撞檢查沒有在時限內完成");
    }

    #[test]
    fn 面板檢查找到接觸並跳到那一刻_碰到就停會停下播放() {
        let mut app = App::new();
        let clip = scene(&mut app);
        app.anim.collide.stop = true;
        app.anim_collide_start(&clip);
        assert!(app.anim.collide.is_running());
        wait(&mut app);
        let res = app.anim.collide.result.as_ref().expect("有結果");
        assert_eq!(res.report.verdict, Verdict::Contact);
        let first = res.report.events.iter().find(|e| e.kind == EventKind::Contact).expect("有接觸");
        let tc = first.t;
        assert!(tc > 0.0 && tc < 1.0, "接觸時間 {tc}");
        assert!((app.anim.t - tc).abs() < 1e-12, "跳到接觸時間");
        assert_eq!(app.anim.collide.stop_time(&clip, app.doc_rev), Some(tc));

        // 從頭播放，經過接觸時間時停下
        app.anim.t = 0.0;
        app.anim.set_clock(0.0);
        app.anim.playing = true;
        app.anim.previewing = true;
        let ctx = egui::Context::default();
        for k in 0..100 {
            let raw = egui::RawInput { time: Some(k as f64 * 0.05), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| app.anim_tick(ui.ctx()));
            out.textures_delta.clear();
            if !app.anim.playing {
                break;
            }
        }
        assert!(!app.anim.playing);
        assert!((app.anim.t - tc).abs() < 1e-9, "停在 {} 而不是 {tc}", app.anim.t);

        // 改模型後結果標示過時，不再拿來停播放
        app.exec(Command::Translate { ids: vec![app.session.doc.nodes[0].id().to_owned()], delta: [0.0, 0.0, 1.0] });
        assert_eq!(app.anim.collide.stop_time(&clip, app.doc_rev), None);
    }

    #[test]
    fn 忽略配對與取消() {
        let mut app = App::new();
        let clip = scene(&mut app);
        let ids: Vec<String> = app.session.doc.nodes.iter().map(|n| n.id().to_owned()).collect();
        app.anim.collide.ignore.push((ids[0].clone(), ids[1].clone(), String::new()));
        app.anim_collide_start(&clip);
        wait(&mut app);
        let res = app.anim.collide.result.as_ref().unwrap();
        assert_eq!(res.report.verdict, Verdict::NoContact);
        assert_eq!(res.report.stats.pairs_ignored, 1);

        // 先取消再送出：背景工作看到取消旗標，結果不算安全通過
        app.anim.collide.ignore.clear();
        app.anim_collide_start(&clip);
        if let Some(run) = &app.anim.collide.running {
            run.ctl.cancel.store(true, Ordering::Relaxed);
        }
        wait(&mut app);
        let res = app.anim.collide.result.as_ref().unwrap();
        assert_ne!(res.report.verdict, Verdict::NoContact);
    }

    #[test]
    fn 面板畫得出來() {
        let mut app = App::new();
        let clip = scene(&mut app);
        app.anim_collide_start(&clip);
        wait(&mut app);
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.anim_panel_ui(ui));
        out.textures_delta.clear();
    }
}
