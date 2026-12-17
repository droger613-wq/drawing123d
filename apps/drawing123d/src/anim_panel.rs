//! 動畫分頁的段落管理、時間軸、動作列表與編輯（0.32.0 M1b）。
//!
//! 所有修改都經 `automation::ops::anim` 規劃成一筆 `Command` 再走 `App::exec`，
//! 所以 CLI／MCP 與桌面、網頁版的行為與存檔一致，每次確認都是一個復原步驟。
//! 數值欄位先改編輯草稿，拖曳放開、按 Enter 或離開欄位才寫回文件。

use crate::App;
use automation::ApiError;
use automation::ops::anim as ops;
use eframe::egui::{self, Color32, RichText, Sense, Ui};
use geom::anim::eval::Evaluator;
use geom::anim::timing::{Span, clip_duration, schedule_list};
use geom::anim::{
    ActionKind, AnimAction, AnimClip, AnimScene, AnimTarget, DiagCode, Easing, RefFrame, StartRule,
};
use session::Command;
use ui_kit::LIGHT_CAD;

/// 動作列表的一列（合併動作的子動作縮排顯示）。
struct Row {
    id: String,
    depth: usize,
    kind: &'static str,
    name: String,
    targets: String,
    span: Option<Span>,
    disabled: bool,
    reversed: bool,
    is_group: bool,
}

fn rows(scene: &AnimScene, list: &[AnimAction], origin: f64, depth: usize, out: &mut Vec<Row>) {
    for (a, span) in list.iter().zip(schedule_list(list, origin)) {
        out.push(Row {
            id: a.id.clone(),
            depth,
            kind: crate::anim_ctrl::kind_key(&a.kind),
            name: a.name.clone(),
            targets: crate::anim_ctrl::target_names(scene, a),
            span,
            disabled: a.disabled,
            reversed: a.reversed,
            is_group: matches!(a.kind, ActionKind::Group { .. }),
        });
        if let ActionKind::Group { children } = &a.kind {
            rows(
                scene,
                children,
                span.map(|s| s.start).unwrap_or(origin),
                depth + 1,
                out,
            );
        }
    }
}

/// 拖曳放開、按 Enter 或離開欄位時才算確認（拖曳中只改草稿）。
fn confirmed(r: &egui::Response) -> bool {
    r.drag_stopped() || r.lost_focus() || (r.changed() && !r.dragged() && !r.has_focus())
}

/// 編輯草稿：`base` 是開始編輯時文件裡的版本，文件被復原等改掉時重來。
pub(crate) struct Draft {
    clip: String,
    base: AnimAction,
    edit: AnimAction,
}

const WARN: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);

impl App {
    pub(crate) fn anim_zh(&self) -> bool {
        self.i18n.current_lang() == "zh-TW"
    }

    /// 執行規劃好的動畫指令；規劃失敗時顯示原因。
    pub(crate) fn anim_run(&mut self, planned: Result<Command, ApiError>) {
        match planned {
            Ok(cmd) => self.exec(cmd),
            Err(e) => {
                let msg = if self.anim_zh() {
                    e.message
                } else {
                    self.tr("err.anim.edit_failed").to_owned()
                };
                self.set_err(msg);
            }
        }
    }

    fn anim_clip(&self) -> Option<AnimClip> {
        self.anim
            .clip
            .as_ref()
            .and_then(|id| self.session.doc.anim_clip(id))
            .cloned()
    }

    /// 目前選取的物件當動畫目標：樹狀選了組裝裡的零件時是那個零件。
    pub(crate) fn anim_selection_targets(&self) -> Vec<AnimTarget> {
        if let Some((aid, iid)) = &self.assembly.selected_instance
            && self.session.selection.len() == 1
            && self.session.selection[0] == *aid
        {
            return vec![AnimTarget::instance(aid, iid)];
        }
        self.session
            .selection
            .iter()
            .map(AnimTarget::node)
            .collect()
    }

    fn anim_target_specs(&self) -> Vec<ops::TargetSpec> {
        self.anim_selection_targets()
            .into_iter()
            .map(|t| match t {
                AnimTarget::Node { id } => ops::TargetSpec::Node { id },
                AnimTarget::Instance {
                    assembly_id,
                    instance_id,
                } => ops::TargetSpec::Instance {
                    assembly_id,
                    instance_id,
                },
            })
            .collect()
    }

    /// 選段落並回到起點。
    fn anim_pick_clip(&mut self, id: String) {
        self.anim.clip = Some(id);
        self.anim.t = 0.0;
        self.anim.sel.clear();
        self.anim.draft = None;
        self.anim.stop_preview_pub();
    }

    /// 碰撞檢查（0.33.0 P1）：動畫首次接觸預覽＋干涉複核，結果列在下方。
    /// 桌面在背景執行緒算（OCCT 布林不卡介面），WASM 同步算。
    fn anim_collision_ui(&mut self, ui: &mut Ui) {
        // 收背景結果。
        if let Some(rx) = &self.anim.collision_job {
            match rx.try_recv() {
                Ok(Ok(report)) => {
                    self.anim.collision_job = None;
                    self.anim.collision_ctl = None;
                    self.anim_collision_apply(report);
                }
                Ok(Err(e)) => {
                    self.anim.collision_job = None;
                    self.anim.collision_ctl = None;
                    self.set_err(e);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.anim.collision_job = None;
                    self.anim.collision_ctl = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        ui.separator();
        ui.label(RichText::new(self.tr("panel.anim.collision")).strong());
        ui.label(
            RichText::new(self.tr("panel.anim.collision_hint"))
                .size(11.5)
                .color(LIGHT_CAD.muted),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(self.tr("panel.anim.collision_tol"));
            ui.add(
                egui::DragValue::new(&mut self.anim.collision_tol)
                    .range(0.0..=100.0)
                    .speed(0.05)
                    .fixed_decimals(2)
                    .suffix(" mm"),
            );
            let collision_stop_label = self.tr("panel.anim.collision_stop").to_owned();
            if ui
                .checkbox(&mut self.anim.collision_stop, collision_stop_label)
                .changed()
                && !self.anim.collision_stop
            {
                // 取消「碰到就停」：清掉段落裡存的停點，播放／匯出回到全長。
                self.anim_set_clip_stop(None);
            }
        });
        ui.horizontal(|ui| {
            ui.label(self.tr("panel.anim.collision_ignore"));
            ui.add(
                egui::TextEdit::singleline(&mut self.anim.collision_ignore)
                    .desired_width(140.0)
                    .hint_text("idA:idB"),
            );
        });
        ui.horizontal(|ui| {
            ui.label(self.tr("panel.anim.collision_shape"));
            let mut shape = self.anim.collision_shape;
            let shape_label = self
                .tr(match shape {
                    automation::collision::ShapeMode::Mesh => "panel.anim.collision_shape_mesh",
                    automation::collision::ShapeMode::Hull => "panel.anim.collision_shape_hull",
                    automation::collision::ShapeMode::Convex => {
                        "panel.anim.collision_shape_convex"
                    }
                })
                .to_owned();
            egui::ComboBox::from_id_salt("anim_collision_shape")
                .selected_text(shape_label)
                .show_ui(ui, |ui| {
                    for (mode, key) in [
                        (
                            automation::collision::ShapeMode::Mesh,
                            "panel.anim.collision_shape_mesh",
                        ),
                        (
                            automation::collision::ShapeMode::Hull,
                            "panel.anim.collision_shape_hull",
                        ),
                        (
                            automation::collision::ShapeMode::Convex,
                            "panel.anim.collision_shape_convex",
                        ),
                    ] {
                        let label = self.tr(key).to_owned();
                        ui.selectable_value(&mut shape, mode, label);
                    }
                });
            self.anim.collision_shape = shape;
        });
        let running = self.anim.collision_job.is_some();
        if running {
            ui.horizontal(|ui| {
                if let Some(ctl) = &self.anim.collision_ctl {
                    let done = ctl.done.load(std::sync::atomic::Ordering::Relaxed);
                    let total = ctl.total.load(std::sync::atomic::Ordering::Relaxed);
                    let frac = if total > 0 {
                        done as f32 / total as f32
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(120.0)
                            .text(format!("{done}/{total}")),
                    );
                }
                let cancel_label = self.tr("panel.anim.collision_cancel").to_owned();
                if ui.button(cancel_label).clicked()
                    && let Some(ctl) = &self.anim.collision_ctl
                {
                    ctl.cancel
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            });
        }
        let label = if running {
            self.tr("panel.anim.collision_running")
        } else {
            self.tr("panel.anim.collision_run")
        };
        if ui.add_enabled(!running, egui::Button::new(label)).clicked() {
            let opts = automation::collision::CollisionOptions {
                clip: self.anim.clip.clone(),
                t: Some(self.anim.t),
                tolerance_mm: self.anim.collision_tol,
                ignore: self
                    .anim
                    .collision_ignore
                    .split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect(),
                stop_at_contact: self.anim.collision_stop,
                shape_mode: self.anim.collision_shape,
                control: Some(
                    self.anim
                        .collision_ctl
                        .insert(std::sync::Arc::new(
                            automation::collision::Control::default(),
                        ))
                        .clone(),
                ),
                ..Default::default()
            };
            let doc = self.session.doc.clone();
            #[cfg(not(target_arch = "wasm32"))]
            {
                let (tx, rx) = std::sync::mpsc::channel();
                self.anim.collision_job = Some(rx);
                std::thread::spawn(move || {
                    let mut api = automation::Api::new(automation::Paths::unrestricted());
                    let r = automation::collision::check_doc(&doc, &mut api.kernel, &opts)
                        .map_err(|e| e.message);
                    let _ = tx.send(r);
                });
            }
            #[cfg(target_arch = "wasm32")]
            {
                let mut api = automation::Api::new(automation::Paths::unrestricted());
                match automation::collision::check_doc(&doc, &mut api.kernel, &opts) {
                    Ok(report) => self.anim_collision_apply(report),
                    Err(e) => self.set_err(e.message),
                }
            }
        }
        if let Some(lines) = &self.anim.collision_lines {
            for line in lines {
                ui.label(RichText::new(line).size(11.5));
            }
        }
    }

    /// 把碰撞停點寫進目前段落（播放與匯出 HTML／GLB／PNG 都繼承，0.33.5）。
    fn anim_set_clip_stop(&mut self, stop_at: Option<f64>) {
        let Some(mut clip) = self.anim_clip() else {
            return;
        };
        if clip.play.stop_at == stop_at {
            return;
        }
        clip.play.stop_at = stop_at;
        self.exec(Command::UpsertAnimClip { clip });
    }

    fn anim_collision_apply(&mut self, report: automation::collision::CollisionReport) {
        let sec = self.tr("panel.anim.seconds").to_owned();
        let mut lines = Vec::new();
        if report.contacts.is_empty() && report.clip.is_some() {
            lines.push(self.tr("panel.anim.collision_none").to_owned());
        }
        if report.cancelled {
            lines.push(self.tr("panel.anim.collision_cancelled").to_owned());
        }
        for c in &report.contacts {
            if c.initial_touch {
                lines.push(self.tr_args(
                    "panel.anim.collision_initial_touch",
                    &[("a", &c.a_name), ("b", &c.b_name)],
                ));
                continue;
            }
            lines.push(self.tr_args(
                "panel.anim.collision_contact",
                &[
                    ("a", &c.a_name),
                    ("b", &c.b_name),
                    ("t", &format!("{:.2} {sec}", c.time)),
                    ("deg", &format!("{:.1}", c.angle_deg)),
                ],
            ));
        }
        for p in &report.pairs {
            match p.status.as_str() {
                "interference" => lines.push(self.tr_args(
                    "panel.anim.collision_interference",
                    &[
                        ("a", &p.a_name),
                        ("b", &p.b_name),
                        (
                            "vol",
                            &format!("{:.1}", p.overlap_volume_mm3.unwrap_or(0.0)),
                        ),
                    ],
                )),
                "touching" => lines.push(self.tr_args(
                    "panel.anim.collision_touching",
                    &[("a", &p.a_name), ("b", &p.b_name)],
                )),
                "undetermined" => lines.push(self.tr_args(
                    "panel.anim.collision_undetermined",
                    &[("a", &p.a_name), ("b", &p.b_name)],
                )),
                _ => {}
            }
        }
        if lines.is_empty() {
            lines.push(self.tr("panel.anim.collision_clear").to_owned());
        }
        self.anim.collision_first = report.first_contact.as_ref().map(|c| c.time);
        self.anim.collision_marker = report
            .first_contact
            .as_ref()
            .map(|c| (c.time, c.point, format!("{} \u{2194} {}", c.a_name, c.b_name)));
        self.anim.collision_lines = Some(lines);
        // 碰到就停：停點存進段落（播放／匯出繼承），並跳到首次接觸時間停住。
        // 勾了但沒接觸：清掉舊停點。
        if self.anim.collision_stop {
            let stop = self.anim.collision_first;
            self.anim_set_clip_stop(stop);
            if let Some(t) = stop {
                self.anim.t = t;
                self.anim.set_clock(t);
                self.anim.previewing = true;
                self.anim.playing = false;
            }
        }
    }

    /// 接觸點 overlay：在畫面上標出首次接觸位置與兩件名稱（時間軸停在該時刻附近時）。
    pub(crate) fn anim_collision_overlay_ui(&self, ctx: &egui::Context, stage: egui::Rect) {
        let Some((t, point, label)) = &self.anim.collision_marker else {
            return;
        };
        if !self.anim.previewing || (self.anim.t - t).abs() > 1e-3 {
            return;
        }
        let Some([x, y]) = self.camera.world_to_screen(
            glam::Vec3::new(point[0] as f32, point[1] as f32, point[2] as f32),
            stage.width(),
            stage.height(),
        ) else {
            return;
        };
        let at = stage.min + egui::vec2(x, y);
        let bad = Color32::from_rgb(0xD9, 0x3A, 0x2B);
        let painter = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("anim_collision_overlay"),
            ))
            .with_clip_rect(stage);
        painter.circle_stroke(at, 9.0, egui::Stroke::new(2.5, bad));
        painter.circle_filled(at, 3.0, bad);
        painter.text(
            at + egui::vec2(12.0, -12.0),
            egui::Align2::LEFT_BOTTOM,
            label,
            egui::FontId::proportional(12.0),
            bad,
        );
    }

    /// 段落列表：選取、改名、複製、反向、排序、刪除。
    pub(crate) fn anim_clip_list_ui(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(self.tr("panel.anim.clips")).strong());
        if self.session.doc.anim_clips.is_empty() {
            ui.label(
                RichText::new(self.tr("panel.anim.empty"))
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
            self.anim_collision_ui(ui);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button(self.tr("panel.anim.export_html"))
                .on_hover_text(self.tr("panel.anim.export_html_tip"))
                .clicked()
            {
                self.anim.stop_preview_pub();
                self.open_anim_export(true, None);
            }
            if ui
                .small_button(self.tr("panel.anim.export_glb"))
                .on_hover_text(self.tr("panel.anim.export_glb_tip"))
                .clicked()
            {
                self.anim.stop_preview_pub();
                self.open_anim_export(false, None);
            }
            if ui
                .add_enabled(
                    self.anim.rec.is_none() && self.frames_job.is_none(),
                    egui::Button::new(self.tr("panel.anim.export_frames")).small(),
                )
                .on_hover_text(self.tr("panel.anim.export_frames_tip"))
                .clicked()
            {
                self.open_frames_dialog();
            }
        });
        self.anim_collision_ui(ui);
        let rows: Vec<(String, String, f64)> = self
            .session
            .doc
            .anim_clips
            .iter()
            .map(|c| (c.id.clone(), c.name.clone(), clip_duration(c)))
            .collect();
        let count = rows.len();
        let sec = self.tr("panel.anim.seconds").to_owned();
        let mut pick = None;
        let mut commit_rename = None;
        let mut planned: Option<Result<Command, ApiError>> = None;
        let mut reverse = None;
        let mut start_rename = None;
        let mut deleting = false;
        for (i, (id, name, dur)) in rows.iter().enumerate() {
            let selected = self.anim.clip.as_deref() == Some(id.as_str());
            let renaming = matches!(&self.anim.rename, Some((rid, _)) if rid == id);
            ui.horizontal(|ui| {
                if renaming {
                    let Some((_, buf)) = self.anim.rename.as_mut() else {
                        return;
                    };
                    let resp = ui.add(egui::TextEdit::singleline(buf).desired_width(150.0));
                    if resp.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        commit_rename = Some((id.clone(), buf.trim().to_owned()));
                    } else {
                        resp.request_focus();
                    }
                } else if ui
                    .selectable_label(selected, format!("{name}　{dur:.2} {sec}"))
                    .clicked()
                {
                    pick = Some(id.clone());
                }
            });
            if selected && !renaming {
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button(self.tr("panel.anim.rename")).clicked() {
                        start_rename = Some((id.clone(), name.clone()));
                    }
                    if ui
                        .small_button(self.tr("panel.anim.copy_clip"))
                        .on_hover_text(self.tr("panel.anim.copy_clip_tip"))
                        .clicked()
                    {
                        let copy_name = self.tr_args("panel.anim.copy_name", &[("name", name)]);
                        planned = Some(ops::clip_copy(&self.session.doc, id, Some(&copy_name)));
                    }
                    if ui
                        .small_button(self.tr("panel.anim.reverse_clip"))
                        .on_hover_text(self.tr("panel.anim.reverse_clip_tip"))
                        .clicked()
                    {
                        reverse = Some((
                            id.clone(),
                            self.tr_args("panel.anim.reverse_name", &[("name", name)]),
                        ));
                    }
                    if ui
                        .add_enabled(i > 0, egui::Button::new("↑").small())
                        .clicked()
                    {
                        planned = Some(ops::clip_reorder(&self.session.doc, id, i - 1));
                    }
                    if ui
                        .add_enabled(i + 1 < count, egui::Button::new("↓").small())
                        .clicked()
                    {
                        planned = Some(ops::clip_reorder(&self.session.doc, id, i + 1));
                    }
                    if ui.small_button(self.tr("panel.anim.delete")).clicked() {
                        deleting = true;
                        planned = Some(ops::clip_delete(&self.session.doc, id));
                    }
                });
            }
        }
        if let Some(id) = pick {
            self.anim_pick_clip(id);
        }
        if start_rename.is_some() {
            self.anim.rename = start_rename;
        }
        if deleting {
            self.anim.stop_preview_pub();
        }
        if let Some((id, name)) = commit_rename {
            self.anim.rename = None;
            if !name.is_empty()
                && self
                    .session
                    .doc
                    .anim_clip(&id)
                    .is_some_and(|c| c.name != name)
            {
                planned = Some(ops::clip_rename(&self.session.doc, &id, &name));
            }
        }
        if let Some((id, name)) = reverse {
            match ops::clip_reverse(&self.session.doc, &id, Some(&name)) {
                Ok((cmd, notes)) => {
                    let new_id = match &cmd {
                        Command::UpsertAnimClip { clip } => Some(clip.id.clone()),
                        _ => None,
                    };
                    self.exec(cmd);
                    if let Some(new_id) = new_id.filter(|n| self.session.doc.anim_clip(n).is_some())
                    {
                        self.anim_pick_clip(new_id);
                    }
                    if !notes.is_empty() {
                        let n = notes.len().to_string();
                        self.set_ok(self.tr_args("msg.anim.reverse_approx", &[("count", &n)]));
                    }
                }
                Err(e) => self.anim_run(Err(e)),
            }
        }
        if let Some(p) = planned {
            let before: Vec<String> = self
                .session
                .doc
                .anim_clips
                .iter()
                .map(|c| c.id.clone())
                .collect();
            self.anim_run(p);
            // 新複製的段落直接選起來
            let added = self
                .session
                .doc
                .anim_clips
                .iter()
                .find(|c| !before.contains(&c.id))
                .map(|c| c.id.clone());
            if let Some(id) = added {
                self.anim_pick_clip(id);
            }
        }
    }

    /// 時間軸：每個動作一條，紅線是目前時間。點空白處跳到該時間，點動作條選取並跳到起點。
    pub(crate) fn anim_timeline_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self.anim_clip() else {
            return;
        };
        let scene = self.session.doc.anim_scene_nodes();
        let mut list = Vec::new();
        rows(&scene, &clip.actions, 0.0, 0, &mut list);
        let total = clip_duration(&clip).max(1e-6);
        let lane = 12.0;
        let height = (list.len() as f32 * lane + 18.0).clamp(30.0, 220.0);
        let width = ui.available_width().max(120.0);
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(width, height), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3.0, Color32::from_gray(0xF4));
        let x_of = |t: f64| rect.left() + 4.0 + (t / total) as f32 * (rect.width() - 8.0);
        let t_of = |x: f32| {
            (((x - rect.left() - 4.0) / (rect.width() - 8.0)) as f64 * total).clamp(0.0, total)
        };
        // 每秒刻度
        let step = if total > 20.0 { 5.0 } else { 1.0 };
        let mut s = 0.0;
        while s <= total + 1e-9 {
            let x = x_of(s);
            p.line_segment(
                [
                    egui::pos2(x, rect.bottom() - 12.0),
                    egui::pos2(x, rect.bottom()),
                ],
                egui::Stroke::new(1.0, Color32::from_gray(0xB0)),
            );
            p.text(
                egui::pos2(x + 2.0, rect.bottom() - 1.0),
                egui::Align2::LEFT_BOTTOM,
                format!("{s:.0}"),
                egui::FontId::proportional(9.0),
                LIGHT_CAD.muted,
            );
            s += step;
        }
        let mut hit = None;
        let pointer = resp.interact_pointer_pos();
        for (k, r) in list.iter().enumerate() {
            let Some(span) = r.span else { continue };
            let y = rect.top() + 3.0 + k as f32 * lane;
            let x0 = x_of(span.start);
            let x1 = x_of(span.end).max(x0 + 3.0);
            let bar = egui::Rect::from_min_max(egui::pos2(x0, y), egui::pos2(x1, y + lane - 3.0));
            let selected = self.anim.sel.contains(&r.id);
            let fill = if r.is_group {
                Color32::from_rgb(0xC7, 0xD2, 0xFE)
            } else if selected {
                Color32::from_rgb(0x25, 0x63, 0xEB)
            } else {
                Color32::from_rgb(0x93, 0xC5, 0xFD)
            };
            p.rect_filled(bar, 2.0, fill);
            if resp.clicked()
                && let Some(pt) = pointer
                && bar.contains(pt)
                && !r.is_group
            {
                hit = Some((r.id.clone(), span.start));
            }
        }
        let x = x_of(self.anim.t);
        p.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(1.5, Color32::from_rgb(0xD9, 0x3A, 0x2B)),
        );
        if let Some((id, t)) = hit {
            self.anim.sel = vec![id];
            self.anim_seek(t);
        } else if (resp.clicked() || resp.dragged())
            && let Some(pt) = pointer
        {
            self.anim_seek(t_of(pt.x));
        }
    }

    fn anim_seek(&mut self, t: f64) {
        self.anim.t = t;
        self.anim.set_clock(t);
        self.anim.playing = false;
        self.anim.previewing = true;
    }

    /// 動作列表與選取動作的工具列。
    pub(crate) fn anim_actions_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self.anim_clip() else {
            return;
        };
        ui.label(RichText::new(self.tr("panel.anim.actions")).strong());
        let scene = self.session.doc.anim_scene_nodes();
        let mut list = Vec::new();
        rows(&scene, &clip.actions, 0.0, 0, &mut list);
        self.anim.sel.retain(|id| clip.find_action(id).is_some());
        let sec = self.tr("panel.anim.seconds").to_owned();
        let mut clicked: Option<(String, bool, Option<f64>)> = None;
        let mut n = 0;
        for r in &list {
            if r.depth == 0 {
                n += 1;
            }
            let selected = self.anim.sel.contains(&r.id);
            let mut text = format!(
                "{}{} {}",
                "　".repeat(r.depth),
                if r.depth == 0 {
                    format!("{n}.")
                } else {
                    "·".to_owned()
                },
                self.tr(r.kind)
            );
            if !r.name.is_empty() {
                text.push_str(&format!("「{}」", r.name));
            }
            if r.reversed {
                text.push_str(" ↺");
            }
            let span = match r.span {
                Some(s) => format!("{:.2}–{:.2} {sec}", s.start, s.end),
                None => self.tr("panel.anim.paused").to_owned(),
            };
            let mut rich = RichText::new(text);
            if r.disabled {
                rich = rich.color(LIGHT_CAD.muted).strikethrough();
            }
            ui.horizontal(|ui| {
                let resp = ui.selectable_label(selected, rich);
                ui.label(
                    RichText::new(format!("{}　{span}", r.targets))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                if resp.clicked() {
                    let multi = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                    clicked = Some((r.id.clone(), multi, r.span.map(|s| s.start)));
                }
            });
        }
        if let Some((id, multi, start)) = clicked {
            if multi {
                if let Some(k) = self.anim.sel.iter().position(|s| *s == id) {
                    self.anim.sel.remove(k);
                } else {
                    self.anim.sel.push(id);
                }
            } else {
                self.anim.sel = vec![id];
                if let Some(t) = start {
                    self.anim_seek(t);
                }
            }
        }
        ui.label(
            RichText::new(self.tr("panel.anim.select_hint"))
                .size(10.5)
                .color(LIGHT_CAD.muted),
        );
        self.anim_action_toolbar_ui(ui, &clip);
        if self.anim.sel.len() == 1 {
            ui.separator();
            self.anim_action_editor_ui(ui, &clip, &scene);
        } else {
            self.anim.draft = None;
        }
    }

    fn anim_action_toolbar_ui(&mut self, ui: &mut Ui, clip: &AnimClip) {
        let sel = self.anim.sel.clone();
        if sel.is_empty() {
            return;
        }
        // 選取在列表中的順序（合併、反向需要同層連續）
        let mut ordered = sel.clone();
        ordered
            .sort_by_key(|id| geom::anim::edit::action_path(&clip.actions, id).unwrap_or_default());
        let single = (sel.len() == 1).then(|| sel[0].clone());
        let single_path = single
            .as_ref()
            .and_then(|id| geom::anim::edit::action_path(&clip.actions, id));
        let is_group = single
            .as_ref()
            .and_then(|id| clip.find_action(id))
            .is_some_and(|a| matches!(a.kind, ActionKind::Group { .. }));
        let any_enabled = sel
            .iter()
            .filter_map(|id| clip.find_action(id))
            .any(|a| !a.disabled);
        let has_targets = !self.anim_selection_targets().is_empty();
        let doc = &self.session.doc;
        let mut planned: Option<Result<Command, ApiError>> = None;
        ui.horizontal_wrapped(|ui| {
            if let (Some(id), Some(path)) = (&single, &single_path) {
                let idx = *path.last().unwrap_or(&0);
                if ui
                    .add_enabled(idx > 0, egui::Button::new("↑").small())
                    .clicked()
                {
                    planned = Some(ops::action_move(doc, &clip.id, id, idx - 1));
                }
                if ui.small_button("↓").clicked() {
                    planned = Some(ops::action_move(doc, &clip.id, id, idx + 1));
                }
            }
            if ui
                .small_button(self.tr("panel.anim.reverse"))
                .on_hover_text(self.tr("panel.anim.reverse_tip"))
                .clicked()
            {
                planned = Some(ops::action_reverse(doc, &clip.id, &ordered));
            }
            if ui
                .small_button(self.tr("panel.anim.copy"))
                .on_hover_text(self.tr("panel.anim.copy_tip"))
                .clicked()
            {
                planned = Some(ops::action_copy(doc, &clip.id, &ordered, None, None));
            }
            if ui
                .add_enabled(
                    has_targets,
                    egui::Button::new(self.tr("panel.anim.paste_to_sel")).small(),
                )
                .on_hover_text(self.tr("panel.anim.paste_to_sel_tip"))
                .clicked()
            {
                let specs = self.anim_target_specs();
                planned = Some(ops::action_copy(
                    doc,
                    &clip.id,
                    &ordered,
                    None,
                    Some(&specs),
                ));
            }
            if sel.len() > 1
                && ui
                    .small_button(self.tr("panel.anim.group"))
                    .on_hover_text(self.tr("panel.anim.group_tip"))
                    .clicked()
            {
                planned = Some(ops::group(doc, &clip.id, &ordered, None));
            }
            if is_group
                && let Some(id) = &single
                && ui.small_button(self.tr("panel.anim.ungroup")).clicked()
            {
                planned = Some(ops::ungroup(doc, &clip.id, id));
            }
            let pause_key = if any_enabled {
                "panel.anim.pause_action"
            } else {
                "panel.anim.resume_action"
            };
            if ui.small_button(self.tr(pause_key)).clicked() {
                let mut c = clip.clone();
                for id in &sel {
                    if let Some(p) = geom::anim::edit::action_path(&c.actions, id)
                        && let Some(a) = geom::anim::edit::action_at_mut(&mut c.actions, &p)
                    {
                        a.disabled = any_enabled;
                    }
                }
                planned = Some(Ok(Command::UpsertAnimClip { clip: c }));
            }
            if ui.small_button(self.tr("panel.anim.delete")).clicked() {
                planned = Some(ops::action_delete(doc, &clip.id, &ordered));
            }
        });
        if let Some(p) = planned {
            self.anim.draft = None;
            let ids_before: Vec<String> = self
                .anim_clip()
                .map(|c| all_ids(&c.actions))
                .unwrap_or_default();
            self.anim_run(p);
            // 合併或複製後選新的動作
            if let Some(c) = self.anim_clip() {
                let added: Vec<String> = all_ids(&c.actions)
                    .into_iter()
                    .filter(|id| !ids_before.contains(id))
                    .collect();
                if !added.is_empty() {
                    self.anim.sel = added.into_iter().take(1).collect();
                }
            }
        }
    }

    /// 單一動作的編輯欄位。
    fn anim_action_editor_ui(&mut self, ui: &mut Ui, clip: &AnimClip, scene: &AnimScene) {
        let id = self.anim.sel[0].clone();
        let Some(cur) = clip.find_action(&id).cloned() else {
            return;
        };
        let stale = self
            .anim
            .draft
            .as_ref()
            .is_none_or(|d| d.clip != clip.id || d.base != cur);
        if stale {
            self.anim.draft = Some(Draft {
                clip: clip.id.clone(),
                base: cur.clone(),
                edit: cur.clone(),
            });
        }
        let Some(draft) = self.anim.draft.as_mut() else {
            return;
        };
        let tr = |k: &str| self.i18n.t(k).to_owned();
        let sec = tr("panel.anim.seconds");
        let mut commit = false;
        let mut retarget = false;
        let a = &mut draft.edit;
        let is_group = matches!(a.kind, ActionKind::Group { .. });
        egui::Grid::new("anim_action_editor")
            .num_columns(2)
            .spacing([6.0, 4.0])
            .show(ui, |ui| {
                ui.label(tr("panel.anim.f_name"));
                commit |= confirmed(
                    &ui.add(egui::TextEdit::singleline(&mut a.name).desired_width(140.0)),
                );
                ui.end_row();

                ui.label(tr("panel.anim.f_start"));
                let starts = [
                    (StartRule::AfterPrevious, "panel.anim.start_after"),
                    (StartRule::WithPrevious, "panel.anim.start_with"),
                ];
                let before = a.start;
                egui::ComboBox::from_id_salt("anim_f_start")
                    .selected_text(tr(starts
                        .iter()
                        .find(|s| s.0 == a.start)
                        .map(|s| s.1)
                        .unwrap_or("")))
                    .show_ui(ui, |ui| {
                        for (v, k) in starts {
                            ui.selectable_value(&mut a.start, v, tr(k));
                        }
                    });
                commit |= before != a.start;
                ui.end_row();

                ui.label(tr("panel.anim.f_delay"));
                commit |= confirmed(
                    &ui.add(
                        egui::DragValue::new(&mut a.delay)
                            .range(0.0..=600.0)
                            .speed(0.05)
                            .fixed_decimals(2)
                            .suffix(format!(" {sec}")),
                    ),
                );
                ui.end_row();

                if !is_group {
                    ui.label(tr("panel.anim.f_duration"));
                    commit |= confirmed(
                        &ui.add(
                            egui::DragValue::new(&mut a.duration)
                                .range(0.05..=600.0)
                                .speed(0.05)
                                .fixed_decimals(2)
                                .suffix(format!(" {sec}")),
                        ),
                    );
                    ui.end_row();
                }

                ui.label(tr("panel.anim.f_easing"));
                let eases = [
                    (Easing::Linear, "panel.anim.ease_linear"),
                    (Easing::EaseInOut, "panel.anim.ease_in_out"),
                ];
                let before = a.easing;
                egui::ComboBox::from_id_salt("anim_f_easing")
                    .selected_text(tr(eases
                        .iter()
                        .find(|s| s.0 == a.easing)
                        .map(|s| s.1)
                        .unwrap_or("")))
                    .show_ui(ui, |ui| {
                        for (v, k) in eases {
                            ui.selectable_value(&mut a.easing, v, tr(k));
                        }
                    });
                commit |= before != a.easing;
                ui.end_row();

                let has_vectors = matches!(
                    a.kind,
                    ActionKind::Move { .. } | ActionKind::Rotate { .. } | ActionKind::Scale { .. }
                );
                if has_vectors {
                    ui.label(tr("panel.anim.f_frame"));
                    let frames = [
                        (RefFrame::Parent, "panel.anim.frame_parent"),
                        (RefFrame::Local, "panel.anim.frame_local"),
                        (RefFrame::World, "panel.anim.frame_world"),
                    ];
                    let before = a.frame;
                    egui::ComboBox::from_id_salt("anim_f_frame")
                        .selected_text(tr(frames
                            .iter()
                            .find(|s| s.0 == a.frame)
                            .map(|s| s.1)
                            .unwrap_or("")))
                        .show_ui(ui, |ui| {
                            for (v, k) in frames {
                                ui.selectable_value(&mut a.frame, v, tr(k));
                            }
                        })
                        .response
                        .on_hover_text(tr("panel.anim.frame_tip"));
                    commit |= before != a.frame;
                    ui.end_row();
                }

                match &mut a.kind {
                    ActionKind::Move { delta } => {
                        ui.label(tr("panel.anim.f_delta"));
                        commit |= vec3_ui(ui, delta, 1.0, " mm");
                        ui.end_row();
                    }
                    ActionKind::Rotate {
                        axis,
                        angle_deg,
                        pivot,
                    } => {
                        ui.label(tr("panel.anim.f_angle"));
                        commit |= confirmed(
                            &ui.add(
                                egui::DragValue::new(angle_deg)
                                    .speed(1.0)
                                    .fixed_decimals(1)
                                    .suffix("°"),
                            ),
                        );
                        ui.end_row();
                        ui.label(tr("panel.anim.f_axis"));
                        ui.horizontal(|ui| {
                            for (label, v) in [
                                ("X", [1.0, 0.0, 0.0]),
                                ("Y", [0.0, 1.0, 0.0]),
                                ("Z", [0.0, 0.0, 1.0]),
                            ] {
                                if ui.selectable_label(*axis == v, label).clicked() && *axis != v {
                                    *axis = v;
                                    commit = true;
                                }
                            }
                        });
                        ui.end_row();
                        ui.label(tr("panel.anim.f_pivot"));
                        commit |= vec3_ui(ui, pivot, 1.0, " mm");
                        ui.end_row();
                    }
                    ActionKind::Scale { factor, .. } => {
                        ui.label(tr("panel.anim.f_factor"));
                        let before = *factor;
                        let c = vec3_ui(ui, factor, 0.01, "");
                        for f in factor.iter_mut() {
                            if *f <= 1e-6 {
                                *f = 1e-3;
                            }
                        }
                        commit |= c && *factor != before;
                        ui.end_row();
                    }
                    _ => {}
                }

                ui.label(tr("panel.anim.f_flags"));
                ui.horizontal(|ui| {
                    commit |= ui
                        .checkbox(&mut a.reversed, tr("panel.anim.f_reversed"))
                        .changed();
                    commit |= ui
                        .checkbox(&mut a.disabled, tr("panel.anim.f_disabled"))
                        .changed();
                });
                ui.end_row();
            });
        let needs_targets = !matches!(
            a.kind,
            ActionKind::Group { .. } | ActionKind::Pose { .. } | ActionKind::Dwell
        );
        let explode_info = match &a.kind {
            ActionKind::Pose {
                explode_percent: Some(p),
                items,
            } => Some((*p, items.len())),
            _ => None,
        };
        if let Some((p, n_items)) = explode_info {
            ui.label(
                RichText::new(self.tr_args(
                    "panel.anim.explode_action",
                    &[
                        ("percent", &format!("{p}")),
                        ("count", &n_items.to_string()),
                    ],
                ))
                .size(11.0)
                .color(LIGHT_CAD.muted),
            );
        }
        let mut edit_path = false;
        if let ActionKind::Path(pm) = &cur.kind {
            let full = self.session.doc.anim_scene();
            let (path, diags) = geom::anim::path::resolve_path(pm, &full, &cur.id);
            let (text, color) = match path {
                Some(p) => (
                    self.tr_args(
                        "panel.anim.path_ok",
                        &[
                            ("length", &format!("{:.1}", p.length)),
                            ("count", &pm.segments.len().to_string()),
                        ],
                    ),
                    LIGHT_CAD.muted,
                ),
                None if diags.iter().any(|d| d.code == DiagCode::MissingPathEntity) => {
                    (self.tr("panel.anim.path_missing").to_owned(), WARN)
                }
                None => (self.tr("panel.anim.path_invalid").to_owned(), WARN),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(text).size(11.0).color(color));
                edit_path = ui.small_button(self.tr("panel.anim.path_edit")).clicked();
            });
        }
        if edit_path {
            let cid = clip.id.clone();
            self.anim_path_edit_existing(&cid, &id);
        }
        if needs_targets {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(crate::anim_ctrl::target_names(scene, &cur))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                if ui
                    .small_button(self.tr("panel.anim.retarget"))
                    .on_hover_text(self.tr("panel.anim.retarget_tip"))
                    .clicked()
                {
                    retarget = true;
                }
            });
        }
        if retarget {
            let ts = self.anim_selection_targets();
            if ts.is_empty() {
                let msg = self.tr("err.anim.no_selection").to_owned();
                self.set_err(msg);
                return;
            }
            if let Some(d) = self.anim.draft.as_mut() {
                d.edit.targets = ts;
            }
            commit = true;
        }
        let Some(draft) = self.anim.draft.as_mut() else {
            return;
        };
        if commit && draft.edit != draft.base {
            let edited = draft.edit.clone();
            let clip_id = draft.clip.clone();
            let planned = ops::replace_action(&self.session.doc, &clip_id, edited);
            self.anim_run(planned);
            // 失敗或成功都以文件版本重來
            self.anim.draft = None;
        }
    }

    /// 參照失效：列出找不到物件的動作，可改成目前選取、暫停或刪除。
    pub(crate) fn anim_refs_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self.anim_clip() else {
            return;
        };
        let scene = self.session.doc.anim_scene_nodes();
        let diags = Evaluator::new(&scene, &clip).diags;
        let mut broken: Vec<(String, String)> = Vec::new();
        for d in diags.iter().filter(|d| d.code == DiagCode::MissingTarget) {
            let Some(aid) = d.action_id.clone() else {
                continue;
            };
            if broken.iter().any(|(a, _)| *a == aid) {
                continue;
            }
            let what = d
                .target
                .as_ref()
                .map(|t| t.leaf_id().to_owned())
                .unwrap_or_default();
            broken.push((aid, what));
        }
        if broken.is_empty() {
            return;
        }
        ui.label(
            RichText::new(
                self.tr_args("panel.anim.broken", &[("count", &broken.len().to_string())]),
            )
            .strong()
            .color(WARN),
        );
        let has_targets = !self.anim_selection_targets().is_empty();
        let mut planned = None;
        for (aid, what) in &broken {
            let label = clip
                .find_action(aid)
                .map(|a| {
                    let k = self.tr(crate::anim_ctrl::kind_key(&a.kind)).to_owned();
                    if a.name.is_empty() {
                        k
                    } else {
                        format!("{k}「{}」", a.name)
                    }
                })
                .unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(self.tr_args(
                        "panel.anim.broken_row",
                        &[("action", &label), ("target", what)],
                    ))
                    .size(11.0),
                );
                if ui
                    .add_enabled(
                        has_targets,
                        egui::Button::new(self.tr("panel.anim.retarget")).small(),
                    )
                    .clicked()
                {
                    let specs = self.anim_target_specs();
                    planned = Some(self.anim_retarget_missing(&clip, aid, &specs));
                }
                if ui
                    .small_button(self.tr("panel.anim.pause_action"))
                    .clicked()
                {
                    planned = Some(ops::action_edit(
                        &self.session.doc,
                        edit_only(&clip.id, aid, |e| e.disabled = Some(true)),
                    ));
                }
                if ui.small_button(self.tr("panel.anim.delete")).clicked() {
                    planned = Some(ops::action_delete(
                        &self.session.doc,
                        &clip.id,
                        std::slice::from_ref(aid),
                    ));
                }
            });
        }
        if let Some(p) = planned {
            self.anim_run(p);
        }
    }

    /// 把失效的目標換成目前選取（其餘仍存在的目標保留）。
    fn anim_retarget_missing(
        &self,
        clip: &AnimClip,
        aid: &str,
        specs: &[ops::TargetSpec],
    ) -> Result<Command, ApiError> {
        let scene = self.session.doc.anim_scene_nodes();
        let Some(mut a) = clip.find_action(aid).cloned() else {
            return ops::action_delete(&self.session.doc, &clip.id, &[aid.to_owned()]);
        };
        a.targets.retain(|t| scene.nodes.contains_key(t));
        for s in specs {
            let t = s.target();
            if !a.targets.contains(&t) {
                a.targets.push(t);
            }
        }
        ops::replace_action(&self.session.doc, &clip.id, a)
    }

    /// 爆炸方向箭頭開關與清單（0.33.5）：顯示每件的移動方向，點選後可在
    /// 畫面上點原點用三軸環改方向，或在這裡用 XYZ 欄位改。
    fn explode_arrows_ui(&mut self, ui: &mut Ui) {
        let label = self.tr("panel.anim.explode_arrows").to_owned();
        ui.checkbox(&mut self.anim.explode_arrows, label);
        if !self.anim.explode_arrows {
            return;
        }
        ui.label(
            RichText::new(self.tr("panel.anim.explode_arrows_hint"))
                .size(11.0)
                .color(LIGHT_CAD.muted),
        );
        let arrows = self.session.doc.explode_arrows();
        if arrows.is_empty() {
            ui.label(
                RichText::new(self.tr("panel.anim.explode_none"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
            return;
        }
        for (aid, id, name, _pos, dir, _dist, is_override) in &arrows {
            let selected = self.anim.explode_arrow_sel.as_ref()
                == Some(&(aid.clone(), id.clone()));
            let text = format!(
                "{}  ({:.2}, {:.2}, {:.2}){}",
                name,
                dir[0],
                dir[1],
                dir[2],
                if *is_override { " *" } else { "" }
            );
            if ui.selectable_label(selected, text).clicked() {
                self.anim.explode_arrow_sel = Some((aid.clone(), id.clone()));
            }
        }
        // 選取箭頭的 XYZ 方向欄位（套用才寫入，恢復預設清除覆寫）。
        let Some((aid, id)) = self.anim.explode_arrow_sel.clone() else {
            return;
        };
        let Some((_, _, _, _, dir, dist, _)) = arrows
            .iter()
            .find(|(a, i, ..)| *a == aid && *i == id)
            .cloned()
        else {
            return;
        };
        let mut edit = dir;
        ui.horizontal(|ui| {
            ui.label(self.tr("panel.assembly.explode_dir"));
            for v in &mut edit {
                ui.add(egui::DragValue::new(v).speed(0.01).range(-1.0..=1.0));
            }
        });
        ui.horizontal(|ui| {
            let apply = self.tr("panel.assembly.explode_apply").to_owned();
            if ui.small_button(apply).clicked() {
                self.exec(Command::SetExplodeOverride {
                    assembly_id: aid.clone(),
                    instance_id: id.clone(),
                    dir: Some(edit),
                    dist: Some(dist),
                });
            }
            let restore = self.tr("panel.assembly.explode_default").to_owned();
            if ui.small_button(restore).clicked() {
                self.exec(Command::SetExplodeOverride {
                    assembly_id: aid.clone(),
                    instance_id: id.clone(),
                    dir: None,
                    dist: None,
                });
            }
        });
    }

    /// 爆炸方向箭頭 overlay（0.33.5）：每件畫移動方向箭頭，箭頭底部原點
    /// 可點選；選取後原點出現三軸旋轉環（紅 X／綠 Y／藍 Z），拖環繞該軸
    /// 旋轉方向，放開寫入。點箭頭本身也選取該件。
    pub(crate) fn explode_arrows_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if !self.anim.explode_arrows {
            return;
        }
        let percent = self.explode_percent();
        let arrows = self.session.doc.explode_arrows();
        if arrows.is_empty() {
            return;
        }
        let painter = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("explode_arrows_overlay"),
            ))
            .with_clip_rect(stage);
        let to_screen = |app: &Self, p: [f64; 3]| -> Option<egui::Pos2> {
            app.camera
                .world_to_screen(
                    glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32),
                    stage.width(),
                    stage.height(),
                )
                .map(|[x, y]| stage.min + egui::vec2(x, y))
        };
        let pointer = ctx.input(|i| i.pointer.clone());
        let mut clicked_sel: Option<(Option<String>, String)> = None;
        let mut ring_center: Option<egui::Pos2> = None;
        let mut ring_dir: Option<([f64; 3], f64, Option<String>, String)> = None;
        for (aid, id, name, pos, dir, dist, _) in &arrows {
            let off = [
                pos[0] + dir[0] * dist * percent / 100.0,
                pos[1] + dir[1] * dist * percent / 100.0,
                pos[2] + dir[2] * dist * percent / 100.0,
            ];
            let len = (dist * 0.6).clamp(15.0, 120.0);
            let tip = [
                off[0] + dir[0] * len,
                off[1] + dir[1] * len,
                off[2] + dir[2] * len,
            ];
            let (Some(a), Some(b)) = (to_screen(self, off), to_screen(self, tip)) else {
                continue;
            };
            let selected = self.anim.explode_arrow_sel.as_ref()
                == Some(&(aid.clone(), id.clone()));
            let color = if selected {
                Color32::from_rgb(0xD9, 0x3A, 0x2B)
            } else {
                Color32::from_rgb(0xE8, 0x8B, 0x0C)
            };
            painter.arrow(a, b - a, egui::Stroke::new(2.5, color));
            // 底部原點
            painter.circle_filled(a, 5.0, color);
            painter.circle_stroke(a, 5.0, egui::Stroke::new(1.5, Color32::WHITE));
            painter.text(
                b + egui::vec2(6.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                name,
                egui::FontId::proportional(11.5),
                color,
            );
            if selected {
                ring_center = Some(a);
                ring_dir = Some((*dir, *dist, aid.clone(), id.clone()));
            }
            if pointer.primary_clicked()
                && let Some(p) = pointer.interact_pos()
                && (p.distance(a) <= 10.0 || seg_dist(p, a, b) <= 6.0)
            {
                clicked_sel = Some((aid.clone(), id.clone()));
            }
        }
        if let Some(sel) = clicked_sel {
            self.anim.explode_arrow_sel = Some(sel);
            ctx.request_repaint();
            return;
        }
        // 三軸旋轉環：選取箭頭的原點周圍三個圓環，拖曳繞軸旋轉方向。
        let (Some(center), Some((dir, dist, aid, id))) = (ring_center, ring_dir) else {
            return;
        };
        let axes = [
            (0usize, Color32::from_rgb(0xD9, 0x3A, 0x2B), "X"),
            (1usize, Color32::from_rgb(0x1E, 0x9E, 0x4A), "Y"),
            (2usize, Color32::from_rgb(0x2B, 0x6C, 0xD9), "Z"),
        ];
        for (axis, color, label) in axes {
            let radius = 34.0f32 + axis as f32 * 12.0;
            // 三個同心環由內而外 X／Y／Z，拖曳角度換算繞該軸的旋轉。
            painter.circle_stroke(center, radius, egui::Stroke::new(2.0, color));
            let at = center + egui::vec2(radius * (axis as f32 * 0.7).cos(), -radius * (axis as f32 * 0.7).sin());
            painter.text(at, egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(12.0), color);
        }
        // 拖曳判定：按下位置最接近哪個環就繞哪個軸，角度差換算旋轉。
        if pointer.primary_pressed()
            && let Some(p) = pointer.interact_pos()
        {
            let d = p.distance(center);
            let axis = (0..3).min_by_key(|a| ((d - (34.0 + *a as f32 * 12.0)).abs() * 100.0) as i32);
            if let Some(axis) = axis
                && (d - (34.0 + axis as f32 * 12.0)).abs() <= 8.0
            {
                let ang = (p.y - center.y).atan2(p.x - center.x);
                self.anim.explode_ring_drag = Some((axis, ang, dir));
            }
        }
        if let Some((axis, last_ang, draft)) = self.anim.explode_ring_drag {
            if pointer.primary_down()
                && let Some(p) = pointer.interact_pos()
            {
                let ang = (p.y - center.y).atan2(p.x - center.x);
                let mut delta = (ang - last_ang) as f64;
                while delta > std::f64::consts::PI {
                    delta -= std::f64::consts::TAU;
                }
                while delta < -std::f64::consts::PI {
                    delta += std::f64::consts::TAU;
                }
                let rotated = rotate_around_axis(draft, axis, delta);
                self.anim.explode_ring_drag = Some((axis, ang, rotated));
                ctx.request_repaint();
            } else {
                // 放開：寫入新方向（單筆 Undo）。
                self.anim.explode_ring_drag = None;
                if draft != dir {
                    self.exec(Command::SetExplodeOverride {
                        assembly_id: aid,
                        instance_id: id,
                        dir: Some(draft),
                        dist: Some(dist),
                    });
                }
            }
        }
    }

    /// 爆炸圖轉動畫、更新動畫起始姿態。
    pub(crate) fn anim_tools_ui(&mut self, ui: &mut Ui) {
        let (mut pct, mut dur) = self.anim.explode.unwrap_or((100.0, 1.0));
        let clip = self.anim_clip();
        // 選到的是爆炸產生的動作：可依新設定重新產生，先顯示會變的件數
        let regen = clip.as_ref().and_then(|c| {
            let id = self.anim.sel.first()?;
            let a = c.find_action(id)?;
            match &a.kind {
                ActionKind::Pose {
                    explode_percent: Some(_),
                    items,
                } => Some((c.id.clone(), a.id.clone(), items.clone())),
                _ => None,
            }
        });
        let sec = self.tr("panel.anim.seconds").to_owned();
        let title = self.tr("panel.anim.explode_title").to_owned();
        #[derive(PartialEq)]
        enum Act {
            New,
            Append,
            Regen,
        }
        let mut act = None;
        egui::CollapsingHeader::new(title)
            .id_salt("anim_explode_tools")
            .show(ui, |ui| {
                // 爆炸圖面板（0.33.5 起移到這裡，原在物件樹頂部）。
                self.explode_controls_ui(ui);
                ui.separator();
                self.explode_arrows_ui(ui);
                ui.separator();
                ui.label(
                    RichText::new(self.tr("panel.anim.explode_tip"))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut pct)
                            .range(1.0..=300.0)
                            .speed(1.0)
                            .suffix(" %"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut dur)
                            .range(0.05..=600.0)
                            .speed(0.05)
                            .fixed_decimals(2)
                            .suffix(format!(" {sec}")),
                    );
                });
                let now = self.session.doc.explode_anim_offsets(pct);
                let movers = now
                    .iter()
                    .filter(|(_, v)| v.iter().any(|c| c.abs() > 1e-9))
                    .count();
                if movers == 0 {
                    ui.label(
                        RichText::new(self.tr("panel.anim.explode_none"))
                            .size(11.0)
                            .color(LIGHT_CAD.muted),
                    );
                    return;
                }
                ui.label(
                    RichText::new(self.tr_args(
                        "panel.anim.explode_count",
                        &[("count", &movers.to_string())],
                    ))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button(self.tr("panel.anim.explode_new")).clicked() {
                        act = Some(Act::New);
                    }
                    if clip.is_some() && ui.button(self.tr("panel.anim.explode_append")).clicked() {
                        act = Some(Act::Append);
                    }
                });
                if let Some((_, _, items)) = &regen {
                    let changed = now
                        .iter()
                        .filter(|(t, v)| {
                            let old = items
                                .iter()
                                .find(|i| &i.target == t)
                                .map(|i| i.motion.translate)
                                .unwrap_or([0.0; 3]);
                            (0..3).any(|k| (old[k] - v[k]).abs() > 1e-6)
                        })
                        .count()
                        + items
                            .iter()
                            .filter(|i| !now.iter().any(|(t, _)| *t == i.target))
                            .count();
                    ui.label(
                        RichText::new(self.tr_args(
                            "panel.anim.explode_regen_preview",
                            &[("count", &changed.to_string())],
                        ))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                    );
                    if ui
                        .add_enabled(
                            changed > 0,
                            egui::Button::new(self.tr("panel.anim.explode_regen")),
                        )
                        .clicked()
                    {
                        act = Some(Act::Regen);
                    }
                }
            });
        self.anim.explode = Some((pct, dur));
        if let Some(act) = act {
            let doc = &self.session.doc;
            let name = self.tr("panel.anim.explode_name").to_owned();
            let planned = match act {
                Act::New => ops::from_explode(
                    doc,
                    ops::FromExplode {
                        percent: Some(pct),
                        duration: Some(dur),
                        clip_id: None,
                        name: Some(&name),
                        action_id: None,
                    },
                ),
                Act::Append => ops::from_explode(
                    doc,
                    ops::FromExplode {
                        percent: Some(pct),
                        duration: Some(dur),
                        clip_id: clip.as_ref().map(|c| c.id.as_str()),
                        name: None,
                        action_id: None,
                    },
                ),
                Act::Regen => {
                    let (cid, aid, _) = regen.as_ref().expect("regen shown");
                    ops::from_explode(
                        doc,
                        ops::FromExplode {
                            percent: Some(pct),
                            duration: None,
                            clip_id: Some(cid),
                            name: None,
                            action_id: Some(aid),
                        },
                    )
                }
            };
            let before: Vec<String> = doc.anim_clips.iter().map(|c| c.id.clone()).collect();
            let is_new = act == Act::New;
            self.anim_run(planned);
            if is_new
                && let Some(id) = self
                    .session
                    .doc
                    .anim_clips
                    .iter()
                    .find(|c| !before.contains(&c.id))
                    .map(|c| c.id.clone())
            {
                self.anim_pick_clip(id);
            }
        }
        let Some(clip) = self.anim_clip() else {
            return;
        };
        // 起始姿態和目前模型位置不同的物件（整櫃移位、改擺放後）
        let scene = self.session.doc.anim_scene_nodes();
        let differ: Vec<String> =
            clip.start_poses
                .iter()
                .filter(|p| {
                    scene.nodes.get(&p.target).is_some_and(|n| {
                        (0..16).any(|k| (n.rest_local[k] - p.local[k]).abs() > 1e-9)
                    })
                })
                .map(|p| {
                    scene
                        .nodes
                        .get(&p.target)
                        .map(|n| n.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| p.target.leaf_id().to_owned())
                })
                .collect();
        if differ.is_empty() {
            return;
        }
        let mut names = differ
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("、");
        if differ.len() > 3 {
            names.push_str(&format!(" +{}", differ.len() - 3));
        }
        ui.label(
            RichText::new(self.tr_args(
                "panel.anim.start_differs",
                &[("count", &differ.len().to_string()), ("names", &names)],
            ))
            .size(11.0)
            .color(WARN),
        );
        if ui
            .button(self.tr("panel.anim.update_start"))
            .on_hover_text(self.tr("panel.anim.update_start_tip"))
            .clicked()
        {
            let planned = ops::clip_update_start(&self.session.doc, &clip.id);
            self.anim_run(planned);
        }
    }
}

fn all_ids(list: &[AnimAction]) -> Vec<String> {
    let mut out = Vec::new();
    for a in list {
        out.push(a.id.clone());
        if let ActionKind::Group { children } = &a.kind {
            out.extend(all_ids(children));
        }
    }
    out
}

/// 只改一兩個欄位的 `ActionEdit`。
fn edit_only<'a>(
    clip_id: &'a str,
    action_id: &'a str,
    f: impl FnOnce(&mut ops::ActionEdit<'a>),
) -> ops::ActionEdit<'a> {
    let mut e = ops::ActionEdit {
        clip_id,
        action_id,
        name: None,
        targets: None,
        motion: None,
        frame: None,
        duration: None,
        start: None,
        delay: None,
        easing: None,
        reversed: None,
        disabled: None,
    };
    f(&mut e);
    e
}

/// 三個數值欄位；任一個確認就回傳 true。
fn vec3_ui(ui: &mut Ui, v: &mut [f64; 3], speed: f64, suffix: &str) -> bool {
    let mut commit = false;
    ui.horizontal(|ui| {
        for c in v.iter_mut() {
            commit |= confirmed(
                &ui.add(
                    egui::DragValue::new(c)
                        .speed(speed)
                        .max_decimals(3)
                        .suffix(suffix.to_owned()),
                ),
            );
        }
    });
    commit
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::{PrimKind, Transform};

    fn recorded(app: &mut App) -> (String, AnimClip) {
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
            ids: vec![id.clone()],
            delta: [0.0, 50.0, 0.0],
        });
        app.anim_stop_recording();
        let clip = app.session.doc.anim_clips[0].clone();
        app.anim.clip = Some(clip.id.clone());
        (id, clip)
    }

    fn frame(app: &mut App) {
        let ctx = egui::Context::default();
        app.anim_tick(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.anim_panel_ui(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn panel_draws_with_selection_editor_and_tools() {
        let mut app = App::new();
        let (_, clip) = recorded(&mut app);
        app.anim.sel = vec![clip.actions[0].id.clone()];
        frame(&mut app);
        assert!(app.anim.draft.is_some(), "選一筆動作時建立編輯草稿");
        app.anim.sel = clip.actions.iter().map(|a| a.id.clone()).collect();
        frame(&mut app);
        assert!(app.anim.draft.is_none());
    }

    #[test]
    fn edits_from_the_panel_are_single_undo_steps() {
        let mut app = App::new();
        let (_, clip) = recorded(&mut app);
        let mut a = clip.actions[0].clone();
        a.duration = 3.0;
        a.start = StartRule::WithPrevious;
        let planned = ops::replace_action(&app.session.doc, &clip.id, a);
        app.anim_run(planned);
        let now = app.session.doc.anim_clip(&clip.id).unwrap().clone();
        assert_eq!(now.actions[0].duration, 3.0);
        app.exec(Command::Undo);
        assert_eq!(app.session.doc.anim_clip(&clip.id).unwrap(), &clip);

        let ids: Vec<String> = clip.actions.iter().map(|a| a.id.clone()).collect();
        let planned = ops::group(&app.session.doc, &clip.id, &ids, None);
        app.anim_run(planned);
        assert_eq!(
            app.session.doc.anim_clip(&clip.id).unwrap().actions.len(),
            1
        );
        assert_eq!(
            clip_duration(app.session.doc.anim_clip(&clip.id).unwrap()),
            clip_duration(&clip)
        );
        app.exec(Command::Undo);
        assert_eq!(app.session.doc.anim_clip(&clip.id).unwrap(), &clip);

        // 數值不正確時不改文件
        let mut bad = clip.actions[0].clone();
        bad.duration = 0.0;
        let planned = ops::replace_action(&app.session.doc, &clip.id, bad);
        app.anim_run(planned);
        assert_eq!(app.session.doc.anim_clip(&clip.id).unwrap(), &clip);
    }

    #[test]
    fn reverse_clip_from_the_panel_selects_the_new_clip() {
        let mut app = App::new();
        let (id, clip) = recorded(&mut app);
        let (cmd, _) = ops::clip_reverse(&app.session.doc, &clip.id, Some("關")).unwrap();
        app.exec(cmd);
        let rev = app.session.doc.anim_clips[1].clone();
        let total = clip_duration(&clip);
        let target = AnimTarget::node(&id);
        for t in [0.0, 0.4, 1.0, 1.7, total] {
            let (_, a, _) = app.session.doc.anim_pose(&rev.id, t).unwrap();
            let (_, b, _) = app.session.doc.anim_pose(&clip.id, total - t).unwrap();
            for k in 0..16 {
                assert!((a.local[&target][k] - b.local[&target][k]).abs() < 1e-9);
            }
        }
    }
}

/// 點到線段的距離（箭頭點選判定）。
fn seg_dist(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() <= 0.0 {
        0.0
    } else {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    };
    p.distance(a + ab * t)
}

/// 向量繞座標軸（0=X、1=Y、2=Z）旋轉 `angle` 弧度，回傳單位向量。
fn rotate_around_axis(v: [f64; 3], axis: usize, angle: f64) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    let out = match axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c],
        1 => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c],
        _ => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]],
    };
    let len = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt();
    if len > 1e-12 {
        [out[0] / len, out[1] / len, out[2] / len]
    } else {
        v
    }
}
