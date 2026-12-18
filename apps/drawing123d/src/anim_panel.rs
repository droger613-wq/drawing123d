//! 動畫分頁的段落管理、時間軸與工具（0.33.6 起無動作編輯面板）。
//!
//! 所有修改都經 `automation::ops::anim` 規劃成一筆 `Command` 再走 `App::exec`，
//! 所以 CLI／MCP 與桌面、網頁版的行為與存檔一致，每次確認都是一個復原步驟。
//! 數值欄位先改編輯草稿，拖曳放開、按 Enter 或離開欄位才寫回文件。

use crate::App;
use automation::ApiError;
use automation::ops::anim as ops;
use eframe::egui::{self, Color32, RichText, Sense, Ui};
use geom::anim::eval::Evaluator;
use geom::anim::timing::{Span, clip_duration, scale_clip_to_duration, schedule_list};
use geom::anim::{
    ActionKind, AnimAction, AnimClip, AnimScene, AnimTarget, DiagCode,
};
use geom::physics::{BodyKind, BodySetup};
use session::Command;
use ui_kit::LIGHT_CAD;

/// 時間軸的一列（合併動作的子動作縮排顯示）。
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

/// 動作在同層清單的位置與同層總數（時間軸片段前移／後移用，0.33.9）。
fn sibling_pos(list: &[AnimAction], id: &str) -> Option<(usize, usize)> {
    for (i, a) in list.iter().enumerate() {
        if a.id == id {
            return Some((i, list.len()));
        }
        if let ActionKind::Group { children } = &a.kind
            && let Some(p) = sibling_pos(children, id)
        {
            return Some(p);
        }
    }
    None
}

/// 拖曳放開、按 Enter 或離開欄位時才算確認（拖曳中只改草稿）。
fn confirmed(r: &egui::Response) -> bool {
    r.drag_stopped() || r.lost_focus() || (r.changed() && !r.dragged() && !r.has_focus())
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
        self.anim.physics_preview = None;
        self.anim.clip = Some(id);
        self.anim.t = 0.0;
        self.anim.sel.clear();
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
        // 面板精簡（0.34.0）：只留「碰到就停」＋「開始碰撞檢查」；
        // 接觸容差／忽略配對／碰撞形狀欄位隱藏，維持既有預設值。
        let mut stop_toggled: Option<bool> = None;
        let collision_stop_label = self.tr("panel.anim.collision_stop").to_owned();
        if ui
            .checkbox(&mut self.anim.collision_stop, collision_stop_label)
            .changed()
        {
            stop_toggled = Some(self.anim.collision_stop);
        }
        match stop_toggled {
            // 勾起「碰到就停」立刻跑檢查算停點：以前只勾選不按「開始碰撞
            // 檢查」的話段落裡沒有停點，播放照樣穿過去（0.33.9 修）。
            Some(true) if self.anim.clip.is_some() => self.anim_collision_run(),
            Some(false) => {
                // 取消「碰到就停」：清掉段落裡存的停點，播放／匯出回到全長。
                self.anim_set_clip_stop(None);
            }
            _ => {}
        }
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
                    ctl.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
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
            self.anim_collision_run();
        }
        if let Some(lines) = &self.anim.collision_lines {
            for line in lines {
                ui.label(RichText::new(line).size(11.5));
            }
        }
    }

    /// 目前段落＋檢查參數的簽名：段落內容或參數改了，舊檢查結果就不算數。
    fn anim_collision_signature(&self) -> Option<u64> {
        let clip = self.anim_clip()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        use std::hash::{Hash, Hasher};
        clip.id.hash(&mut h);
        format!("{:?}", clip.actions).hash(&mut h);
        format!("{:?}", clip.start_poses).hash(&mut h);
        self.anim.collision_tol.to_bits().hash(&mut h);
        self.anim.collision_ignore.hash(&mut h);
        (self.anim.collision_shape as u8).hash(&mut h);
        Some(h.finish())
    }

    /// 「碰到就停」勾著、段落卻還沒有停點、且目前內容還沒檢查過時，
    /// 播放前先跑檢查（0.33.9）：回傳 true 表示已啟動檢查、這次先不播。
    pub(crate) fn anim_collision_gate_play(&mut self) -> bool {
        if !self.anim.collision_stop {
            return false;
        }
        let Some(clip) = self.anim_clip() else {
            return false;
        };
        if clip.play.stop_at.is_some() {
            return false;
        }
        if self.anim.collision_job.is_some() {
            // 檢查還在跑（桌面背景）：等結果出來再播，不然會先穿過去。
            return true;
        }
        if self.anim_collision_signature() == self.anim.collision_checked {
            // 已檢查過且沒有接觸，照常播完全長。
            return false;
        }
        self.anim_collision_run();
        true
    }

    /// 跑一次碰撞檢查：桌面背景執行緒、WASM 同步。結果走 anim_collision_apply。
    fn anim_collision_run(&mut self) {
        if self.anim.collision_job.is_some() {
            return;
        }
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
        // 記下這次檢查對應的段落內容：播放前用它判斷要不要重查（0.33.9）。
        if report.clip.is_some() && !report.cancelled {
            self.anim.collision_checked = self.anim_collision_signature();
        }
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
        self.anim.collision_marker = report.first_contact.as_ref().map(|c| {
            (
                c.time,
                c.point,
                format!("{} \u{2194} {}", c.a_name, c.b_name),
            )
        });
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

    /// 物理模擬（0.38.0 簡化）：只做重力掉落與碰撞反彈。面板參數僅
    /// 模擬時間（秒）、重力百分比（100%＝地球重力 9810 mm/s²，可超過
    /// 100、範圍 0..=500）、反彈係數（0..=1）；摩擦固定 0.5、密度固定
    /// 1000 kg/m³，都不顯示。物件只分固定／動態，同一物件同時吃重力
    /// 與反彈；動態物件可另設反彈方向（箭頭＋三軸環，見
    /// `physics_bounce_overlay_ui`）。關節／運動學底層保留給舊檔與
    /// CLI／MCP，GUI 不提供（鉸鏈滑軌用移動旋轉錄製即可）。
    /// 設定寫入文件（單筆 Undo）；預覽段落只在記憶體，烘焙才存成段落。
    fn anim_physics_ui(&mut self, ui: &mut Ui) {
        if let Some(rx) = &self.anim.physics_job {
            match rx.try_recv() {
                Ok(Ok(outcome)) => {
                    self.anim.physics_job = None;
                    self.anim.physics_ctl = None;
                    self.anim_physics_apply(outcome);
                }
                Ok(Err(e)) => {
                    self.anim.physics_job = None;
                    self.anim.physics_ctl = None;
                    self.set_err(e);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.anim.physics_job = None;
                    self.anim.physics_ctl = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        ui.separator();
        ui.label(RichText::new(self.tr("panel.anim.physics")).strong());
        ui.label(
            RichText::new(self.tr("panel.anim.physics_hint"))
                .size(11.5)
                .color(LIGHT_CAD.muted),
        );
        let setup = self.session.doc.physics.clone();
        let mut new_setup: Option<geom::physics::PhysicsSetup> = None;
        // 面板顯示的反彈係數（文件設定優先，否則面板預設值）。
        let shown_restitution = setup
            .bodies
            .iter()
            .find(|b| b.kind == BodyKind::Dynamic)
            .or_else(|| setup.bodies.first())
            .map(|b| b.restitution)
            .unwrap_or(self.anim.physics_restitution);
        ui.horizontal_wrapped(|ui| {
            ui.label(self.tr("panel.anim.physics_duration"));
            let mut dur = setup.duration;
            let r = ui.push_id("physics_duration", |ui| ui.add(
                egui::DragValue::new(&mut dur)
                    .range(0.1..=600.0)
                    .speed(0.1)
                    .fixed_decimals(2)
                    .suffix(" s"),
            )).inner;
            if confirmed(&r) && (dur - setup.duration).abs() > 1e-9 {
                let mut s2 = new_setup.take().unwrap_or_else(|| setup.clone());
                s2.duration = dur;
                new_setup = Some(s2);
            }
            // 重力以百分比顯示：100%＝地球重力 9810 mm/s² 向下（-Z），
            // 可超過 100（範圍 0..=500）。文件仍存 mm/s² 向量；舊檔若
            // 有 X／Y 分量或向上重力，顯示值會被夾在範圍內，使用者確認
            // 改值時才寫成純 -Z，沒改就不動舊設定。
            ui.label(self.tr("panel.anim.physics_gravity"));
            let raw_pct = -setup.gravity[2] / 9810.0 * 100.0;
            let mut pct = raw_pct.clamp(0.0, 500.0);
            let r = ui.push_id("physics_gravity_pct", |ui| ui.add(
                egui::DragValue::new(&mut pct)
                    .range(0.0..=500.0)
                    .speed(1.0)
                    .fixed_decimals(0)
                    .suffix(" %"),
            )).inner;
            if confirmed(&r) && (pct - raw_pct).abs() > 1e-9 {
                let mut s2 = new_setup.take().unwrap_or_else(|| setup.clone());
                s2.gravity = [0.0, 0.0, -9810.0 * pct / 100.0];
                new_setup = Some(s2);
            }
            // 反彈係數單一欄位：顯示文件設定（第一個動態物件，否則第一個
            // 物件，否則面板預設值）；確認改值時寫入全部物件，之後新設為
            // 動態的物件也套用同值。摩擦／密度不顯示（固定預設，見
            // `anim_physics_start`）。
            ui.label(self.tr("panel.anim.physics_restitution"));
            let mut restitution = shown_restitution;
            let r = ui.push_id("physics_restitution", |ui| ui.add(
                egui::DragValue::new(&mut restitution)
                    .range(0.0..=1.0)
                    .speed(0.05)
                    .fixed_decimals(2),
            )).inner;
            if confirmed(&r) && (restitution - shown_restitution).abs() > 1e-9 {
                self.anim.physics_restitution = restitution;
                if !setup.bodies.is_empty() {
                    let mut s2 = new_setup.take().unwrap_or_else(|| setup.clone());
                    for b in &mut s2.bodies {
                        b.restitution = restitution;
                    }
                    new_setup = Some(s2);
                }
            }
        });
        // 物件角色列表（攤平實體去重複目標）：只分固定／動態。
        // 舊檔的運動學物件照原設定模擬、面板只顯示其名稱供改回固定／
        // 動態，不再提供選項；關節同理只保留在底層設定。
        let scene = self.session.doc.anim_scene();
        let mut rows: Vec<(AnimTarget, String, BodyKind, Option<[f64; 3]>)> = Vec::new();
        for flat in self.session.doc.flatten(false) {
            let target = match flat.instance_id {
                Some(inst) => scene
                    .nodes
                    .keys()
                    .find(|t| matches!(t, AnimTarget::Instance { .. }) && t.leaf_id() == inst)
                    .cloned()
                    .unwrap_or_else(|| AnimTarget::node(flat.id)),
                None => AnimTarget::node(flat.id),
            };
            if rows.iter().any(|(t, _, _, _)| t == &target) {
                continue;
            }
            let body = setup.body(&target);
            let kind = body.map(|b| b.kind).unwrap_or_default();
            let bounce_dir = body.and_then(|b| b.bounce_dir);
            rows.push((target, flat.name.clone().into_owned(), kind, bounce_dir));
        }
        // 編輯中的反彈方向物件已改成固定／被刪：收起 overlay。
        if let Some(edit) = &self.anim.physics_bounce_edit
            && !rows
                .iter()
                .any(|(t, _, k, _)| t == edit && *k == BodyKind::Dynamic)
        {
            self.anim.physics_bounce_edit = None;
            self.anim.physics_bounce_ring_drag = None;
        }
        let kind_labels: Vec<(BodyKind, String)> = [
            (BodyKind::Fixed, "panel.anim.physics_fixed"),
            (BodyKind::Dynamic, "panel.anim.physics_dynamic"),
        ]
        .into_iter()
        .map(|(k, key)| (k, self.tr(key).to_owned()))
        .collect();
        let mut kind_change: Option<(AnimTarget, BodyKind)> = None;
        let mut bounce_toggle: Option<AnimTarget> = None;
        let mut bounce_clear: Option<AnimTarget> = None;
        let bounce_label = self.tr("panel.anim.physics_bounce_dir").to_owned();
        let bounce_clear_label = self.tr("panel.anim.physics_bounce_clear").to_owned();
        let kinematic_label = self.tr("panel.anim.physics_kinematic").to_owned();
        for (i, (target, name, kind, bounce_dir)) in rows.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(name);
                let mut k = *kind;
                let label = kind_labels
                    .iter()
                    .find(|(kk, _)| kk == &k)
                    .map(|(_, l)| l.clone())
                    .unwrap_or_else(|| kinematic_label.clone());
                egui::ComboBox::from_id_salt(format!("anim_physics_kind_{i}"))
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (kk, l) in &kind_labels {
                            ui.selectable_value(&mut k, *kk, l);
                        }
                    });
                if k != *kind {
                    kind_change = Some((target.clone(), k));
                }
                // 動態物件旁的「反彈方向」：切換箭頭＋三軸環編輯
                // （overlay 在舞台上）；已設方向時另有「清除方向」恢復
                // 沿接觸法線反彈。未設方向時箭頭先朝上（+Z），拖環
                // 放開才寫入，不拖就不存。
                if *kind == BodyKind::Dynamic {
                    let editing = self.anim.physics_bounce_edit.as_ref() == Some(target);
                    let text = if editing {
                        RichText::new(&bounce_label).strong()
                    } else {
                        RichText::new(&bounce_label)
                    };
                    if ui.selectable_label(editing, text).clicked() {
                        bounce_toggle = Some(target.clone());
                    }
                    if let Some(dir) = bounce_dir {
                        ui.label(
                            RichText::new(format!("({:.2}, {:.2}, {:.2})", dir[0], dir[1], dir[2]))
                                .size(11.0)
                                .color(LIGHT_CAD.muted),
                        );
                        if ui.small_button(bounce_clear_label.as_str()).clicked() {
                            bounce_clear = Some(target.clone());
                        }
                    }
                }
            });
        }
        if self.anim.physics_bounce_edit.is_some() {
            ui.label(
                RichText::new(self.tr("panel.anim.physics_bounce_hint"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
        }
        // 預覽／烘焙與進度。
        let running = self.anim.physics_job.is_some();
        if running {
            ui.horizontal(|ui| {
                if let Some(ctl) = &self.anim.physics_ctl {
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
                let cancel_label = self.tr("panel.anim.physics_cancel").to_owned();
                if ui.button(cancel_label).clicked()
                    && let Some(ctl) = &self.anim.physics_ctl
                {
                    ctl.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            });
        }
        let mut start: Option<u8> = None;
        ui.horizontal_wrapped(|ui| {
            let preview_label = if running {
                self.tr("panel.anim.physics_running")
            } else {
                self.tr("panel.anim.physics_preview")
            };
            if ui
                .add_enabled(!running, egui::Button::new(preview_label))
                .clicked()
            {
                start = Some(0);
            }
            if ui
                .add_enabled(
                    !running,
                    egui::Button::new(self.tr("panel.anim.physics_bake")),
                )
                .clicked()
            {
                start = Some(1);
            }
            // 「加入段落」：模擬結果接在目前段落最後（仿爆炸圖）；
            // 還沒有段落時等同烘焙成新段落。
            if ui
                .add_enabled(
                    !running,
                    egui::Button::new(RichText::new(self.tr("panel.anim.physics_append")).strong()),
                )
                .on_hover_text(self.tr("panel.anim.physics_append_tip"))
                .clicked()
            {
                start = Some(2);
            }
        });
        if let Some(lines) = &self.anim.physics_lines {
            for line in lines {
                ui.label(RichText::new(line).size(11.5));
            }
        }
        // 套用收集到的修改（每項一筆 Undo）。
        if let Some(s2) = new_setup {
            self.exec(Command::SetPhysics { setup: s2 });
        }
        if let Some((target, kind)) = kind_change {
            if kind != BodyKind::Dynamic && self.anim.physics_bounce_edit.as_ref() == Some(&target)
            {
                self.anim.physics_bounce_edit = None;
                self.anim.physics_bounce_ring_drag = None;
            }
            let mut s2 = self.session.doc.physics.clone();
            match s2.bodies.iter_mut().find(|b| b.target == target) {
                Some(b) => b.kind = kind,
                None => {
                    let mut b = BodySetup::new(target, kind);
                    b.restitution = shown_restitution;
                    s2.bodies.push(b);
                }
            }
            self.exec(Command::SetPhysics { setup: s2 });
        }
        if let Some(target) = bounce_toggle {
            if self.anim.physics_bounce_edit.as_ref() == Some(&target) {
                self.anim.physics_bounce_edit = None;
            } else {
                self.anim.physics_bounce_edit = Some(target);
            }
            self.anim.physics_bounce_ring_drag = None;
        }
        if let Some(target) = bounce_clear {
            let mut s2 = self.session.doc.physics.clone();
            if let Some(b) = s2.bodies.iter_mut().find(|b| b.target == target) {
                b.bounce_dir = None;
            }
            self.exec(Command::SetPhysics { setup: s2 });
        }
        if let Some(mode) = start {
            self.anim_physics_start(mode);
        }
    }

    fn anim_physics_start(&mut self, mode: u8) {
        // 預覽播放時收起反彈方向箭頭，避免箭頭停在原位誤導。
        self.anim.physics_bounce_edit = None;
        self.anim.physics_bounce_ring_drag = None;
        let mut setup = self.session.doc.physics.clone();
        // 摩擦不顯示欄位，固定預設 0.5（烘焙時隨設定寫回文件）；
        // 反彈係數已由面板寫入文件設定，這裡不覆寫。
        for b in &mut setup.bodies {
            b.friction = 0.5;
        }
        let ctl = std::sync::Arc::new(automation::collision::Control::default());
        self.anim.physics_ctl = Some(ctl.clone());
        self.anim.physics_bake_pending = mode != 0;
        self.anim.physics_append_pending = mode == 2;
        let opts = automation::physics::PhysicsOptions {
            setup: Some(setup),
            duration: None,
            // 密度不顯示欄位，固定預設 1000 kg/m³（只補缺密度者）。
            density: Some(1000.0),
            clip_name: Some(self.tr("panel.anim.physics").to_owned()),
            control: Some(ctl),
        };
        let doc = self.session.doc.clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            self.anim.physics_job = Some(rx);
            std::thread::spawn(move || {
                let mut api = automation::Api::new(automation::Paths::unrestricted());
                let r = automation::physics::simulate_doc(&doc, &mut api.kernel, &opts)
                    .map_err(|e| e.message);
                let _ = tx.send(r);
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut api = automation::Api::new(automation::Paths::unrestricted());
            match automation::physics::simulate_doc(&doc, &mut api.kernel, &opts) {
                Ok(outcome) => self.anim_physics_apply(outcome),
                Err(e) => self.set_err(e.message),
            }
        }
    }

    fn anim_physics_apply(&mut self, outcome: automation::physics::PhysicsOutcome) {
        let mut lines = Vec::new();
        if outcome.report["cancelled"].as_bool() == Some(true) {
            lines.push(self.tr("panel.anim.physics_cancelled").to_owned());
        }
        lines.push(self.tr_args(
            "panel.anim.physics_done",
            &[
                (
                    "steps",
                    &outcome.report["steps"].as_u64().unwrap_or(0).to_string(),
                ),
                ("name", &outcome.clip.name),
            ],
        ));
        if let Some(warnings) = outcome.report["warnings"].as_array() {
            for w in warnings {
                if let Some(w) = w.as_str() {
                    lines.push(w.to_owned());
                }
            }
        }
        self.anim.physics_lines = Some(lines);
        self.anim.t = 0.0;
        self.anim.set_clock(0.0);
        self.anim.previewing = true;
        self.anim.playing = true;
        if self.anim.physics_bake_pending {
            self.anim.physics_preview = None;
            self.exec(Command::SetPhysics {
                setup: outcome.setup,
            });
            // 加入段落：把模擬動作接在目前段落最後（清舊碰撞停點，
            // 比照追加動作）；沒有目前段落時烘焙成新段落。
            let current = if self.anim.physics_append_pending {
                self.anim_clip()
            } else {
                None
            };
            match current {
                Some(mut clip) => {
                    let clip_id = clip.id.clone();
                    for mut a in outcome.clip.actions {
                        // 動作 id 唯一化，避免重複加入時撞名。
                        let base = a.id.clone();
                        let mut n = 2;
                        while clip.actions.iter().any(|x| x.id == a.id) {
                            a.id = format!("{base}-{n}");
                            n += 1;
                        }
                        a.start = geom::anim::StartRule::AfterPrevious;
                        a.delay = 0.0;
                        clip.actions.push(a);
                    }
                    clip.play.stop_at = None;
                    self.exec(Command::UpsertAnimClip { clip });
                    self.anim.clip = Some(clip_id);
                }
                None => {
                    let clip_id = outcome.clip.id.clone();
                    self.exec(Command::UpsertAnimClip { clip: outcome.clip });
                    self.anim.clip = Some(clip_id);
                }
            }
            self.anim.physics_append_pending = false;
        } else {
            self.anim.physics_preview = Some(outcome.clip);
        }
    }

    /// 反彈方向箭頭 overlay（0.38.0，比照爆炸圖箭頭的簡化版）：面板點
    /// 動態物件旁的「反彈方向」後，物件中心出現箭頭（未設方向時先朝上
    /// +Z）與紅 X／綠 Y／藍 Z 三軸旋轉環；拖環繞該軸旋轉，箭頭即時
    /// 跟著轉，放開寫入文件設定（單筆 Undo）。不拖就關閉不會寫入，
    /// 仍沿接觸法線反彈；「清除方向」在面板上。
    ///
    /// 呼叫點：main.rs 舞台 overlay 區，與 `explode_arrows_overlay_ui`
    /// 同處呼叫 `self.physics_bounce_overlay_ui(&ctx, stage);`。
    /// 狀態欄位：`anim.physics_bounce_edit`（編輯中的物件）、
    /// `anim.physics_bounce_ring_drag`（拖環草稿），見 anim_ctrl.rs。
    pub(crate) fn physics_bounce_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        let Some(target) = self.anim.physics_bounce_edit.clone() else {
            return;
        };
        let setup = self.session.doc.physics.clone();
        let Some(body) = setup.body(&target) else {
            self.anim.physics_bounce_edit = None;
            self.anim.physics_bounce_ring_drag = None;
            return;
        };
        if body.kind != BodyKind::Dynamic {
            self.anim.physics_bounce_edit = None;
            self.anim.physics_bounce_ring_drag = None;
            return;
        }
        let scene = self.session.doc.anim_scene();
        let Some(world) = scene.rest_world(&target) else {
            return;
        };
        let center = [world[12], world[13], world[14]];
        let name = scene
            .nodes
            .get(&target)
            .map(|n| n.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| target.leaf_id().to_owned());
        let normalize = |d: [f64; 3]| -> [f64; 3] {
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if len > 1e-12 {
                [d[0] / len, d[1] / len, d[2] / len]
            } else {
                [0.0, 0.0, 1.0]
            }
        };
        let orig_dir = normalize(body.bounce_dir.unwrap_or([0.0, 0.0, 1.0]));
        let dir = self
            .anim
            .physics_bounce_ring_drag
            .map(|(_, _, d)| d)
            .unwrap_or(orig_dir);
        // 箭頭長度依鏡頭距離縮放，遠近都看得清楚。
        let cam = self.camera.pos;
        let cam_dist = ((cam.x as f64 - center[0]).powi(2)
            + (cam.y as f64 - center[1]).powi(2)
            + (cam.z as f64 - center[2]).powi(2))
        .sqrt();
        let len = (cam_dist * 0.18).clamp(20.0, 600.0);
        let tip = [
            center[0] + dir[0] * len,
            center[1] + dir[1] * len,
            center[2] + dir[2] * len,
        ];
        let painter = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("physics_bounce_overlay"),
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
        let (Some(a), Some(b)) = (to_screen(self, center), to_screen(self, tip)) else {
            return;
        };
        // 三軸環（真實 3D 平面投影，同爆炸圖寫法）。
        let axes = [
            (0usize, Color32::from_rgb(0xD9, 0x3A, 0x2B), "X"),
            (1usize, Color32::from_rgb(0x1E, 0x9E, 0x4A), "Y"),
            (2usize, Color32::from_rgb(0x2B, 0x6C, 0xD9), "Z"),
        ];
        let radius = len * 0.45;
        let mut rings: Vec<(usize, Color32, &'static str, Vec<egui::Pos2>, egui::Pos2)> =
            Vec::new();
        for (axis, color, label) in axes {
            let (u, v) = match axis {
                0 => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
                1 => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                _ => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            };
            let mut pts = Vec::new();
            for i in 0..=48 {
                let t = i as f64 / 48.0 * std::f64::consts::TAU;
                let p = [
                    center[0] + radius * (t.cos() * u[0] + t.sin() * v[0]),
                    center[1] + radius * (t.cos() * u[1] + t.sin() * v[1]),
                    center[2] + radius * (t.cos() * u[2] + t.sin() * v[2]),
                ];
                if let Some(sp) = to_screen(self, p) {
                    pts.push(sp);
                }
            }
            let mut axis_vec = [0.0; 3];
            axis_vec[axis] = 1.0;
            let tip3 = [
                center[0] + axis_vec[0] * radius * 1.25,
                center[1] + axis_vec[1] * radius * 1.25,
                center[2] + axis_vec[2] * radius * 1.25,
            ];
            let axis_tip = to_screen(self, tip3).unwrap_or(a);
            if pts.len() >= 8 {
                rings.push((axis, color, label, pts, axis_tip));
            }
        }
        let pointer = ctx.input(|i| i.pointer.clone());
        let hover_axis = pointer.interact_pos().and_then(|p| {
            rings
                .iter()
                .map(|(axis, _, _, pts, _)| {
                    let d = pts
                        .windows(2)
                        .map(|w| seg_dist(p, w[0], w[1]))
                        .fold(f32::INFINITY, f32::min);
                    (*axis, d)
                })
                .filter(|(_, d)| *d <= 10.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(axis, _)| axis)
        });
        let dragging_axis = self.anim.physics_bounce_ring_drag.map(|(axis, _, _)| axis);
        // 畫箭頭、中心原點與物件名。
        let color = Color32::from_rgb(0xD9, 0x3A, 0x2B);
        painter.arrow(a, b - a, egui::Stroke::new(3.5, color));
        painter.circle_filled(a, 7.0, color);
        painter.circle_stroke(a, 7.0, egui::Stroke::new(1.5, Color32::WHITE));
        painter.text(
            b + egui::vec2(6.0, -6.0),
            egui::Align2::LEFT_BOTTOM,
            &name,
            egui::FontId::proportional(11.5),
            color,
        );
        // 畫三軸環、軸線與軸名，中心下方加一行操作提示。
        for (axis, ring_color, label, pts, axis_tip) in &rings {
            let active = dragging_axis == Some(*axis) || hover_axis == Some(*axis);
            let width = if active { 4.0 } else { 2.0 };
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], egui::Stroke::new(width, *ring_color));
            }
            painter.arrow(a, *axis_tip - a, egui::Stroke::new(width, *ring_color));
            painter.circle_filled(*axis_tip, 9.0, *ring_color);
            painter.text(
                *axis_tip,
                egui::Align2::CENTER_CENTER,
                *label,
                egui::FontId::proportional(11.0),
                Color32::WHITE,
            );
        }
        let hint = self.tr("panel.anim.physics_bounce_ring_hint").to_owned();
        let at = a + egui::vec2(0.0, 14.0);
        let galley = painter.layout_no_wrap(
            hint,
            egui::FontId::proportional(11.5),
            Color32::from_gray(0x33),
        );
        let rect = egui::Rect::from_min_size(
            at - egui::vec2(galley.size().x / 2.0 + 6.0, 2.0),
            galley.size() + egui::vec2(12.0, 4.0),
        );
        painter.rect_filled(
            rect,
            4.0,
            Color32::from_rgba_unmultiplied(255, 255, 255, 220),
        );
        painter.galley(
            at - egui::vec2(galley.size().x / 2.0, 0.0),
            galley,
            Color32::BLACK,
        );
        // 拖環：按下最接近的環開始，角度差繞該軸旋轉（依軸朝向鏡頭與否
        // 修正正負，同爆炸圖）；放開寫入 SetPhysics。
        if pointer.primary_pressed()
            && let Some(axis) = hover_axis
            && let Some(p) = pointer.interact_pos()
        {
            let ang = (p.y - a.y).atan2(p.x - a.x);
            self.anim.physics_bounce_ring_drag = Some((axis, ang, dir));
            ctx.request_repaint();
            return;
        }
        if let Some((axis, last_ang, draft)) = self.anim.physics_bounce_ring_drag {
            if pointer.primary_down()
                && let Some(p) = pointer.interact_pos()
            {
                let ang = (p.y - a.y).atan2(p.x - a.x);
                let mut delta = (ang - last_ang) as f64;
                while delta > std::f64::consts::PI {
                    delta -= std::f64::consts::TAU;
                }
                while delta < -std::f64::consts::PI {
                    delta += std::f64::consts::TAU;
                }
                let to_cam = [
                    cam.x as f64 - center[0],
                    cam.y as f64 - center[1],
                    cam.z as f64 - center[2],
                ];
                let sign = if to_cam[axis] > 0.0 { -1.0 } else { 1.0 };
                let rotated = rotate_around_axis(draft, axis, sign * delta);
                self.anim.physics_bounce_ring_drag = Some((axis, ang, rotated));
                ctx.request_repaint();
            } else {
                self.anim.physics_bounce_ring_drag = None;
                if draft != orig_dir {
                    let mut s2 = setup.clone();
                    if let Some(b) = s2.bodies.iter_mut().find(|b| b.target == target) {
                        b.bounce_dir = Some(normalize(draft));
                    }
                    self.exec(Command::SetPhysics { setup: s2 });
                }
            }
        }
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
            self.anim_physics_ui(ui);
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
            if ui
                .add_enabled(
                    self.anim.rec.is_none()
                        && self.frames_job.is_none()
                        && self.anim.mp4_job.is_none(),
                    egui::Button::new(self.tr("panel.anim.export_mp4")).small(),
                )
                .on_hover_text(self.tr("panel.anim.export_mp4_tip"))
                .clicked()
            {
                self.anim.stop_preview_pub();
                self.open_mp4_dialog();
            }
        });
        self.anim_collision_ui(ui);
        self.anim_physics_ui(ui);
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
        let mut set_duration: Option<(String, f64)> = None;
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
                } else {
                    if ui.selectable_label(selected, name).clicked() {
                        pick = Some(id.clone());
                    }
                    if *dur > 1e-9 {
                        // 秒數每列都可直接改（0.38.1，含物理烘焙段落）：
                        // 整段等比例變快／變慢。push_id 讓欄位身分不隨
                        // 選取列版面變動而跳掉，輸入才不會被重置。
                        let mut new_dur = *dur;
                        let resp = ui.push_id(("clip_duration", id), |ui| {
                            ui.add(
                                egui::DragValue::new(&mut new_dur)
                                    .range(0.05..=3600.0)
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix(format!(" {sec}")),
                            )
                            .on_hover_text(self.tr("panel.anim.clip_duration_tip"))
                        }).inner;
                        if confirmed(&resp) && (new_dur - dur).abs() > 1e-9 {
                            set_duration = Some((id.clone(), new_dur));
                        }
                    } else {
                        ui.label(format!("{dur:.2} {sec}"));
                    }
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
        if let Some((id, new_dur)) = set_duration
            && let Some(mut clip) = self.session.doc.anim_clip(&id).cloned()
            && scale_clip_to_duration(&mut clip, new_dur)
        {
            self.exec(Command::UpsertAnimClip { clip });
            if self.anim.clip.as_deref() == Some(id.as_str()) {
                let total = self.anim_clip().map(|c| clip_duration(&c)).unwrap_or(0.0);
                self.anim.t = self.anim.t.min(total);
                self.anim.set_clock(self.anim.t);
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
        self.anim_fragment_ui(ui, &clip, &list);
    }

    /// 時間軸下方：點選的片段可刪除或調整順序（0.33.9，動作面板移除後補回）。
    fn anim_fragment_ui(&mut self, ui: &mut Ui, clip: &AnimClip, list: &[Row]) {
        let Some(row) = list.iter().find(|r| self.anim.sel.contains(&r.id)) else {
            ui.label(
                RichText::new(self.tr("panel.anim.fragment_hint"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
            return;
        };
        let Some((index, siblings)) = sibling_pos(&clip.actions, &row.id) else {
            return;
        };
        let kind = self.tr(row.kind).to_owned();
        let label = if row.name.is_empty() {
            format!("{}：{kind} {}", self.tr("panel.anim.fragment"), row.targets)
        } else {
            format!(
                "{}：{kind}「{}」{}",
                self.tr("panel.anim.fragment"),
                row.name,
                row.targets
            )
        };
        let mut planned: Option<Result<Command, ApiError>> = None;
        let mut deleted = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(label).size(11.5));
            if ui
                .add_enabled(
                    index > 0,
                    egui::Button::new(self.tr("panel.anim.fragment_earlier")).small(),
                )
                .clicked()
            {
                planned = Some(ops::action_move(
                    &self.session.doc,
                    &clip.id,
                    &row.id,
                    index - 1,
                ));
            }
            if ui
                .add_enabled(
                    index + 1 < siblings,
                    egui::Button::new(self.tr("panel.anim.fragment_later")).small(),
                )
                .clicked()
            {
                planned = Some(ops::action_move(
                    &self.session.doc,
                    &clip.id,
                    &row.id,
                    index + 1,
                ));
            }
            if ui
                .small_button(self.tr("panel.anim.fragment_delete"))
                .clicked()
            {
                deleted = true;
                planned = Some(ops::action_delete(
                    &self.session.doc,
                    &clip.id,
                    std::slice::from_ref(&row.id),
                ));
            }
        });
        if let Some(p) = planned {
            let ok = p.is_ok();
            self.anim_run(p);
            if ok {
                if deleted {
                    self.anim.sel.clear();
                }
                // 順序／內容改了：舊碰撞停點已在 ops 清除，時間夾回新總長。
                let total = self.anim_clip().map(|c| clip_duration(&c)).unwrap_or(0.0);
                self.anim.t = self.anim.t.min(total);
                self.anim.set_clock(self.anim.t);
            }
        }
    }

    fn anim_seek(&mut self, t: f64) {
        self.anim.t = t;
        self.anim.set_clock(t);
        self.anim.playing = false;
        self.anim.previewing = true;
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
            let selected = self.anim.explode_arrow_sel.as_ref() == Some(&(aid.clone(), id.clone()));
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

    /// 爆炸方向箭頭 overlay（0.33.6 改善）：點箭頭選取該件，箭頭根部立刻
    /// 出現三軸旋轉圖示——紅 X／綠 Y／藍 Z 是照真實 3D 平面投影的環（不是
    /// 同心圓），環上標軸名，滑鼠靠近哪個環就加粗哪個；拖環繞該軸旋轉，
    /// 箭頭即時跟著轉，放開寫入（單筆 Undo）。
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
        // 拖曳中的方向草稿：選取箭頭即時以草稿方向顯示。
        let draft_dir = self.anim.explode_ring_drag.map(|(_, _, d)| d);
        struct Drawn {
            aid: Option<String>,
            id: String,
            name: String,
            root: [f64; 3],
            dir: [f64; 3],
            dist: f64,
            len: f64,
            a: egui::Pos2,
            b: egui::Pos2,
            selected: bool,
        }
        let mut drawn: Vec<Drawn> = Vec::new();
        for (aid, id, name, pos, dir, dist, _) in &arrows {
            let selected =
                self.anim.explode_arrow_sel.as_ref() == Some(&(aid.clone(), id.clone()));
            let dir = if selected {
                draft_dir.unwrap_or(*dir)
            } else {
                *dir
            };
            let root = [
                pos[0] + dir[0] * dist * percent / 100.0,
                pos[1] + dir[1] * dist * percent / 100.0,
                pos[2] + dir[2] * dist * percent / 100.0,
            ];
            let len = (dist * 0.6).clamp(15.0, 120.0);
            let tip = [
                root[0] + dir[0] * len,
                root[1] + dir[1] * len,
                root[2] + dir[2] * len,
            ];
            let (Some(a), Some(b)) = (to_screen(self, root), to_screen(self, tip)) else {
                continue;
            };
            drawn.push(Drawn {
                aid: aid.clone(),
                id: id.clone(),
                name: name.clone(),
                root,
                dir,
                dist: *dist,
                len,
                a,
                b,
                selected,
            });
        }
        // 選取件的三軸環（真實平面投影）先算好，拖曳判定優先於點選箭頭。
        let axes = [
            (0usize, Color32::from_rgb(0xD9, 0x3A, 0x2B), "X"),
            (1usize, Color32::from_rgb(0x1E, 0x9E, 0x4A), "Y"),
            (2usize, Color32::from_rgb(0x2B, 0x6C, 0xD9), "Z"),
        ];
        let sel = drawn.iter().find(|d| d.selected);
        let mut rings: Vec<(usize, Color32, &'static str, Vec<egui::Pos2>, egui::Pos2)> =
            Vec::new();
        if let Some(sel) = sel {
            let radius = (sel.len * 0.45).clamp(12.0, 90.0);
            for (axis, color, label) in axes {
                let (u, v) = match axis {
                    0 => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
                    1 => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                    _ => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                };
                let mut pts = Vec::new();
                for i in 0..=48 {
                    let t = i as f64 / 48.0 * std::f64::consts::TAU;
                    let p = [
                        sel.root[0] + radius * (t.cos() * u[0] + t.sin() * v[0]),
                        sel.root[1] + radius * (t.cos() * u[1] + t.sin() * v[1]),
                        sel.root[2] + radius * (t.cos() * u[2] + t.sin() * v[2]),
                    ];
                    if let Some(sp) = to_screen(self, p) {
                        pts.push(sp);
                    }
                }
                let mut axis_vec = [0.0; 3];
                axis_vec[axis] = 1.0;
                let tip3 = [
                    sel.root[0] + axis_vec[0] * radius * 1.25,
                    sel.root[1] + axis_vec[1] * radius * 1.25,
                    sel.root[2] + axis_vec[2] * radius * 1.25,
                ];
                let tip = to_screen(self, tip3).unwrap_or(sel.a);
                if pts.len() >= 8 {
                    rings.push((axis, color, label, pts, tip));
                }
            }
        }
        // 滑鼠最接近的環（按下或懸停時加粗提示）。
        let hover_axis = pointer.interact_pos().and_then(|p| {
            rings
                .iter()
                .map(|(axis, _, _, pts, _)| {
                    let d = pts
                        .windows(2)
                        .map(|w| seg_dist(p, w[0], w[1]))
                        .fold(f32::INFINITY, f32::min);
                    (*axis, d)
                })
                .filter(|(_, d)| *d <= 10.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(axis, _)| axis)
        });
        let dragging_axis = self.anim.explode_ring_drag.map(|(a, _, _)| a);
        // 畫箭頭與根部原點。
        for d in &drawn {
            let color = if d.selected {
                Color32::from_rgb(0xD9, 0x3A, 0x2B)
            } else {
                Color32::from_rgb(0xE8, 0x8B, 0x0C)
            };
            painter.arrow(
                d.a,
                d.b - d.a,
                egui::Stroke::new(if d.selected { 3.5 } else { 2.5 }, color),
            );
            painter.circle_filled(d.a, if d.selected { 7.0 } else { 5.0 }, color);
            painter.circle_stroke(
                d.a,
                if d.selected { 7.0 } else { 5.0 },
                egui::Stroke::new(1.5, Color32::WHITE),
            );
            painter.text(
                d.b + egui::vec2(6.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                &d.name,
                egui::FontId::proportional(11.5),
                color,
            );
        }
        // 畫三軸環、軸線與軸名，根部下方加一行操作提示。
        if let Some(sel) = sel {
            for (axis, color, label, pts, tip) in &rings {
                let active = dragging_axis == Some(*axis) || hover_axis == Some(*axis);
                let width = if active { 4.0 } else { 2.0 };
                for w in pts.windows(2) {
                    painter.line_segment([w[0], w[1]], egui::Stroke::new(width, *color));
                }
                painter.arrow(sel.a, *tip - sel.a, egui::Stroke::new(width, *color));
                painter.circle_filled(*tip, 9.0, *color);
                painter.text(
                    *tip,
                    egui::Align2::CENTER_CENTER,
                    *label,
                    egui::FontId::proportional(11.0),
                    Color32::WHITE,
                );
            }
            let hint = self.tr("panel.anim.explode_ring_hint").to_owned();
            let at = sel.a + egui::vec2(0.0, 14.0);
            let galley = painter.layout_no_wrap(
                hint,
                egui::FontId::proportional(11.5),
                Color32::from_gray(0x33),
            );
            let rect = egui::Rect::from_min_size(
                at - egui::vec2(galley.size().x / 2.0 + 6.0, 2.0),
                galley.size() + egui::vec2(12.0, 4.0),
            );
            painter.rect_filled(rect, 4.0, Color32::from_rgba_unmultiplied(255, 255, 255, 220));
            painter.galley(at - egui::vec2(galley.size().x / 2.0, 0.0), galley, Color32::BLACK);
        }
        // 拖環：按下最接近的環開始，角度差繞該軸旋轉（依軸朝向鏡頭與否修正正負）。
        if let Some(sel) = sel
            && pointer.primary_pressed()
            && let Some(axis) = hover_axis
            && let Some(p) = pointer.interact_pos()
        {
            let ang = (p.y - sel.a.y).atan2(p.x - sel.a.x);
            self.anim.explode_ring_drag = Some((axis, ang, sel.dir));
            ctx.request_repaint();
            return;
        }
        if let Some((axis, last_ang, draft)) = self.anim.explode_ring_drag {
            let Some(sel) = sel else {
                self.anim.explode_ring_drag = None;
                return;
            };
            if pointer.primary_down()
                && let Some(p) = pointer.interact_pos()
            {
                let ang = (p.y - sel.a.y).atan2(p.x - sel.a.x);
                let mut delta = (ang - last_ang) as f64;
                while delta > std::f64::consts::PI {
                    delta -= std::f64::consts::TAU;
                }
                while delta < -std::f64::consts::PI {
                    delta += std::f64::consts::TAU;
                }
                let cam = self.camera.pos;
                let to_cam = [
                    cam.x as f64 - sel.root[0],
                    cam.y as f64 - sel.root[1],
                    cam.z as f64 - sel.root[2],
                ];
                let sign = if to_cam[axis] > 0.0 { -1.0 } else { 1.0 };
                let rotated = rotate_around_axis(draft, axis, sign * delta);
                self.anim.explode_ring_drag = Some((axis, ang, rotated));
                ctx.request_repaint();
            } else {
                self.anim.explode_ring_drag = None;
                let orig = arrows
                    .iter()
                    .find(|(a, i, ..)| *a == sel.aid && *i == sel.id)
                    .map(|(_, _, _, _, d, _, _)| *d);
                if orig.is_some_and(|d| d != draft) {
                    let (aid, id, dist) = (sel.aid.clone(), sel.id.clone(), sel.dist);
                    self.exec(Command::SetExplodeOverride {
                        assembly_id: aid,
                        instance_id: id,
                        dir: Some(draft),
                        dist: Some(dist),
                    });
                }
            }
            return;
        }
        // 點箭頭或根部選取該件（三軸環隨即出現在根部）。
        if pointer.primary_clicked()
            && let Some(p) = pointer.interact_pos()
            && let Some(d) = drawn
                .iter()
                .find(|d| p.distance(d.a) <= 12.0 || seg_dist(p, d.a, d.b) <= 6.0)
        {
            self.anim.explode_arrow_sel = Some((d.aid.clone(), d.id.clone()));
            ctx.request_repaint();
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
                    // 「加入段落」：加到目前段落最後（例如撞到之後爆炸）；
                    // 還沒有段落時直接產生新段落。
                    if ui
                        .button(RichText::new(self.tr("panel.anim.explode_append")).strong())
                        .on_hover_text(self.tr("panel.anim.explode_append_tip"))
                        .clicked()
                    {
                        act = Some(if clip.is_some() {
                            Act::Append
                        } else {
                            Act::New
                        });
                    }
                    if clip.is_some() && ui.button(self.tr("panel.anim.explode_new")).clicked() {
                        act = Some(Act::New);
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
    fn panel_draws_without_action_editor() {
        // 0.33.6：動作編輯面板已移除，面板照常畫出（段落／播放／時間軸／工具）。
        let mut app = App::new();
        let (_, _clip) = recorded(&mut app);
        frame(&mut app);
    }

    #[test]
    fn edits_from_the_panel_are_single_undo_steps() {
        let mut app = App::new();
        let (_, clip) = recorded(&mut app);
        let mut a = clip.actions[0].clone();
        a.duration = 3.0;
        a.start = geom::anim::StartRule::WithPrevious;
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
