//! 物理模擬面板與反彈方向標記：重力掉落、碰撞反彈、烘焙成段落。
//! 參數寫入文件（單筆 Undo）；預覽段落只在記憶體。

use crate::anim_export_ui::ExportFocus;
use super::{AnimCtx, AnimExit, rotate_around_axis, seg_dist};
use doc::Doc;
use eframe::egui::{self, Color32, RichText, Ui};
use geom::anim::{AnimClip, AnimTarget};
use geom::physics::BodyKind;
use session::Command;
use ui_kit::{LIGHT_CAD, num_field_value};

impl AnimCtx<'_> {
    /// 物理模擬（0.38.0 簡化）：只做重力掉落與碰撞反彈。面板參數僅
    /// 模擬時間（秒）、重力百分比（100%＝地球重力 9810 mm/s²，可超過
    /// 100、範圍 0..=500）、反彈係數（0..=1）、地面開關與高度
    /// （0.39.1，預設開、高度 0＝底板格線面）；摩擦固定 0.5、密度固定
    /// 1000 kg/m³，都不顯示。物件分固定／動態／碰撞後動態，同一物件
    /// 同時吃重力與反彈；碰撞後動態先停在原地，被碰到才轉動態。
    /// 動態／碰撞後動態物件可另設反彈方向（箭頭＋三軸環，見
    /// `physics_bounce_overlay_ui`）與反彈速度（預設 600 mm/s，
    /// 被喚醒／撞地時沿方向以此速度彈出，0＝保留撞擊速度大小）。
    /// 關節／運動學底層保留給舊檔與
    /// CLI／MCP，GUI 不提供（鉸鏈滑軌用移動旋轉錄製即可）。
    /// 設定寫入文件（單筆 Undo）；預覽段落只在記憶體，烘焙才存成段落。
    // 參數欄單擊可輸入、即時寫入文件（單筆 Undo）；
    // 模擬本身是預覽，烘焙成段落才成為文件內容。
    /// 物理區塊本體（poll 由 adapter 先呼叫並 flush 出口後再畫）。
    pub(crate) fn anim_physics_body_ui(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.label(RichText::new(self.tr("panel.anim.physics")).strong());
        ui.label(
            RichText::new(self.tr("panel.anim.physics_hint"))
                .size(11.5)
                .color(LIGHT_CAD.muted),
        );
        let setup = self.doc().physics.clone();
        let mut new_setup: Option<geom::physics::PhysicsSetup> = None;
        // 面板顯示的反彈係數（文件設定優先，否則面板預設值）。
        let shown_restitution = self.physics_shown_restitution(&setup);
        self.physics_params_ui(ui, &setup, shown_restitution, &mut new_setup);
        let mut picking = self.state.physics_brush.is_some();
        if ui
            .toggle_value(&mut picking, self.tr("panel.anim.role_pick_toggle"))
            .changed()
        {
            self.state.physics_brush = picking.then_some(BodyKind::Dynamic);
        }
        let rows = self.physics_body_rows(&setup);
        let mut kind_change: Option<(AnimTarget, BodyKind)> = None;
        let mut bounce_toggle: Option<AnimTarget> = None;
        let mut bounce_clear: Option<AnimTarget> = None;
        let mut bounce_speed_change: Option<(AnimTarget, f64)> = None;
        self.physics_rows_ui(ui, &rows, &mut kind_change, &mut bounce_toggle, &mut bounce_clear, &mut bounce_speed_change);
        let start = self.physics_run_ui(ui);
        self.anim_resim_stale_ui(ui);
        self.physics_apply_panel(new_setup, kind_change, bounce_toggle, bounce_clear, bounce_speed_change, start, shown_restitution, setup);
    }

    /// 收背景模擬結果：成功套用、失敗顯示錯誤、斷線清狀態。
    pub(crate) fn physics_poll_job(&mut self) {
        if let Some(rx) = &self.state.physics_job {
            match rx.try_recv() {
                Ok(Ok(outcome)) => {
                    self.state.physics_job = None;
                    self.state.physics_ctl = None;
                    self.anim_physics_apply(outcome);
                }
                Ok(Err(e)) => {
                    self.state.physics_job = None;
                    self.state.physics_ctl = None;
                    self.queue_set_err(e);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.state.physics_job = None;
                    self.state.physics_ctl = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    /// 物理參數列（時間/重力%/反彈係數）：改值收集成 new_setup，統一寫入。
    fn physics_params_ui(&mut self, ui: &mut Ui, setup: &geom::physics::PhysicsSetup, shown_restitution: f64, new_setup: &mut Option<geom::physics::PhysicsSetup>) {
        ui.horizontal_wrapped(|ui| {
            ui.label(self.tr("panel.anim.physics_duration"));
            let (committed, _) =
                num_field_value(ui, "physics_duration", setup.duration, 0.1..=600.0, 2, "s", 64.0);
            if let Some(dur) = committed && (dur - setup.duration).abs() > 1e-9 {
                let mut s2 = new_setup.take().unwrap_or_else(|| setup.clone());
                s2.duration = dur;
                *new_setup = Some(s2);
            }
            // 重力以百分比顯示：100%＝地球重力 9810 mm/s² 向下（-Z），
            // 可超過 100（範圍 0..=500）。文件仍存 mm/s² 向量；舊檔若
            // 有 X／Y 分量或向上重力，顯示值會被夾在範圍內，使用者確認
            // 改值時才寫成純 -Z，沒改就不動舊設定。
            ui.label(self.tr("panel.anim.physics_gravity"));
            let raw_pct = -setup.gravity[2] / 9810.0 * 100.0;
            let pct = raw_pct.clamp(0.0, 500.0);
            let (committed, _) =
                num_field_value(ui, "physics_gravity_pct", pct, 0.0..=500.0, 0, "%", 56.0);
            if let Some(pct) = committed && (pct - raw_pct).abs() > 1e-9 {
                let mut s2 = new_setup.take().unwrap_or_else(|| setup.clone());
                s2.gravity = [0.0, 0.0, -9810.0 * pct / 100.0];
                *new_setup = Some(s2);
            }
            // 反彈係數單一欄位：顯示文件設定（第一個動態物件，否則第一個
            // 物件，否則面板預設值）；確認改值時寫入全部物件，之後新設為
            // 動態的物件也套用同值。摩擦／密度不顯示（固定預設，見
            // `anim_physics_start`）。
            ui.label(self.tr("panel.anim.physics_restitution"));
            let (committed, _) = num_field_value(
                ui,
                "physics_restitution",
                shown_restitution,
                0.0..=1.0,
                2,
                "",
                56.0,
            );
            if let Some(restitution) = committed
                && (restitution - shown_restitution).abs() > 1e-9
            {
                self.state.physics_restitution = restitution;
                if !setup.bodies.is_empty() {
                    let mut s2 = new_setup.take().unwrap_or_else(|| setup.clone());
                    for b in &mut s2.bodies {
                        b.restitution = restitution;
                    }
                    *new_setup = Some(s2);
                }
            }
        });
        // 地面（0.39.1）：開關＋高度常駐可見（舊入口不藏）。高度
        // 0＝底板格線面；物件中心在 0 時會被頂到半徑／半高處，
        // 想停在原地就把高度設到物件底部。關閉地面時高度欄仍可
        // 編輯（值保留，重新開啟即生效）。
        ui.horizontal_wrapped(|ui| {
            let mut ground_enabled = setup.ground_enabled;
            let ground_label = self.tr("panel.anim.physics_ground").to_owned();
            if ui.checkbox(&mut ground_enabled, ground_label).changed() {
                let mut s2 = new_setup.take().unwrap_or_else(|| setup.clone());
                s2.ground_enabled = ground_enabled;
                *new_setup = Some(s2);
            }
            ui.label(self.tr("panel.anim.physics_ground_height"));
            let (committed, _) = num_field_value(
                ui,
                "physics_ground_height",
                setup.ground_height,
                -100000.0..=100000.0,
                1,
                "mm",
                72.0,
            );
            if let Some(height) = committed && (height - setup.ground_height).abs() > 1e-9 {
                let mut s2 = new_setup.take().unwrap_or_else(|| setup.clone());
                s2.ground_height = height;
                *new_setup = Some(s2);
            }
        });
    }

    /// 面板顯示的反彈係數（文件設定優先，否則面板預設值）。
    pub(super) fn physics_shown_restitution(&self, setup: &geom::physics::PhysicsSetup) -> f64 {
        setup
            .bodies
            .iter()
            .find(|b| matches!(b.kind, BodyKind::Dynamic | BodyKind::WakeOnHit))
            .or_else(|| setup.bodies.first())
            .map(|b| b.restitution)
            .unwrap_or(self.state.physics_restitution)
    }

    /// 物件角色列資料（攤平去重）；編輯中的反彈方向物件失效時收起 overlay。
    fn physics_body_rows(&mut self, setup: &geom::physics::PhysicsSetup) -> Vec<(AnimTarget, String, BodyKind, Option<[f64; 3]>, f64)> {
        // 舊檔的運動學物件照原設定模擬、面板只顯示其名稱供改回其他
        // 角色，不再提供選項；關節同理只保留在底層設定。
        let mut rows: Vec<(AnimTarget, String, BodyKind, Option<[f64; 3]>, f64)> = Vec::new();
        for (target, _, name) in physics_targets(self.doc()) {
            let body = setup.body(&target);
            let kind = body.map(|b| b.kind).unwrap_or_default();
            let bounce_dir = body.and_then(|b| b.bounce_dir);
            let bounce_speed = body
                .map(|b| b.bounce_speed)
                .unwrap_or(geom::physics::DEFAULT_BOUNCE_SPEED);
            rows.push((target, name, kind, bounce_dir, bounce_speed));
        }
        // 編輯中的反彈方向物件已改成固定／被刪：收起 overlay。
        if let Some(edit) = &self.state.physics_bounce_edit
            && !rows.iter().any(|(t, _, k, _, _)| {
                t == edit && matches!(k, BodyKind::Dynamic | BodyKind::WakeOnHit)
            })
        {
            self.state.physics_bounce_edit = None;
            self.state.physics_bounce_ring_drag = None;
        }
        rows
    }

    /// 每件的固定/動態/碰撞後動態下拉與反彈方向入口；修改只收集、迴圈後套用。
    fn physics_rows_ui(&mut self, ui: &mut Ui, rows: &[(AnimTarget, String, BodyKind, Option<[f64; 3]>, f64)],
        kind_change: &mut Option<(AnimTarget, BodyKind)>, bounce_toggle: &mut Option<AnimTarget>, bounce_clear: &mut Option<AnimTarget>,
        bounce_speed_change: &mut Option<(AnimTarget, f64)>) {
        let kind_labels: Vec<(BodyKind, String)> = [
            (BodyKind::Fixed, "panel.anim.physics_fixed"),
            (BodyKind::Dynamic, "panel.anim.physics_dynamic"),
            (BodyKind::WakeOnHit, "panel.anim.physics_wake_on_hit"),
        ]
        .into_iter()
        .map(|(k, key)| (k, self.tr(key).to_owned()))
        .collect();
        let bounce_label = self.tr("panel.anim.physics_bounce_dir").to_owned();
        let bounce_clear_label = self.tr("panel.anim.physics_bounce_clear").to_owned();
        let bounce_speed_label = self.tr("panel.anim.physics_bounce_speed").to_owned();
        let kinematic_label = self.tr("panel.anim.physics_kinematic").to_owned();
        for (i, (target, name, kind, bounce_dir, bounce_speed)) in rows.iter().enumerate() {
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
                    *kind_change = Some((target.clone(), k));
                }
                // 動態／碰撞後動態物件旁的「反彈方向」：切換箭頭＋三軸環編輯
                // （overlay 在舞台上）；已設方向時另有「清除方向」恢復
                // 沿接觸法線反彈。未設方向時箭頭先朝上（+Z），拖環
                // 放開才寫入，不拖就不存。
                if matches!(kind, BodyKind::Dynamic | BodyKind::WakeOnHit) {
                    let editing = self.state.physics_bounce_edit.as_ref() == Some(target);
                    let text = if editing {
                        RichText::new(&bounce_label).strong()
                    } else {
                        RichText::new(&bounce_label)
                    };
                    if ui.selectable_label(editing, text).clicked() {
                        *bounce_toggle = Some(target.clone());
                    }
                    if let Some(dir) = bounce_dir {
                        ui.label(
                            RichText::new(format!("({:.2}, {:.2}, {:.2})", dir[0], dir[1], dir[2]))
                                .size(11.0)
                                .color(LIGHT_CAD.muted),
                        );
                        if ui.small_button(bounce_clear_label.as_str()).clicked() {
                            *bounce_clear = Some(target.clone());
                        }
                        // 反彈速度（0.39.1）：被喚醒／撞地時沿方向的
                        // 速度，預設 600 mm/s；0＝保留撞擊速度大小。
                        ui.label(bounce_speed_label.as_str());
                        let (committed, _) = num_field_value(
                            ui,
                            ("physics_bounce_speed", i),
                            *bounce_speed,
                            0.0..=20000.0,
                            0,
                            "mm/s",
                            72.0,
                        );
                        if let Some(speed) = committed
                            && (speed - bounce_speed).abs() > 1e-9
                        {
                            *bounce_speed_change = Some((target.clone(), speed));
                        }
                    }
                }
            });
        }
        if self.state.physics_bounce_edit.is_some() {
            ui.label(
                RichText::new(self.tr("panel.anim.physics_bounce_hint"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
        }
    }

    /// 預覽／加入段落按鈕與進度列；回傳啟動模式（0＝預覽、1＝加入段落）。
    fn physics_run_ui(&mut self, ui: &mut Ui) -> Option<u8> {
        // 預覽／烘焙與進度。
        let running = self.state.physics_job.is_some();
        if running {
            ui.horizontal(|ui| {
                if let Some(ctl) = &self.state.physics_ctl {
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
                    && let Some(ctl) = &self.state.physics_ctl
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
            // 「加入段落」：預設接在目前段落最後（仿爆炸圖）；勾「另開新段落」
            // 則從靜止姿態起跑、另存一段。還沒有段落時兩者相同。
            if ui
                .add_enabled(
                    !running,
                    egui::Button::new(RichText::new(self.tr("panel.anim.physics_append")).strong()),
                )
                .on_hover_text(self.tr("panel.anim.physics_append_tip"))
                .clicked()
            {
                start = Some(1);
            }
            let (label, tip) = (self.tr("panel.anim.physics_new_clip"), self.tr("panel.anim.physics_new_clip_tip"));
            ui.add_enabled(!running, egui::Checkbox::new(&mut self.state.physics_new_clip, label))
                .on_hover_text(tip);
        });
        self.physics_export_ui(ui);
        if let Some(lines) = &self.state.physics_lines {
            for line in lines {
                ui.label(RichText::new(line).size(11.5));
            }
        }
        start
    }

    /// 單獨匯出即時物理：在瀏覽器裡現場掉落、碰撞，不必先烘焙。
    fn physics_export_ui(&mut self, ui: &mut Ui) {
        let ready = self.doc().physics_moves();
        let button = egui::Button::new(self.tr("panel.anim.export_html"));
        let clicked = ui
            .add_enabled(ready, button)
            .on_hover_text(self.tr("panel.anim.physics_export_tip"))
            .on_disabled_hover_text(self.tr("panel.anim.physics_export_none"))
            .clicked();
        if clicked {
            self.state.stop_preview_pub();
            self.exits.push(AnimExit::OpenAnimExport { html: true, focus: ExportFocus::Physics });
        }
    }

    /// 套用面板收集的修改（每項一筆 Undo），最後依模式啟動模擬。
    fn physics_apply_panel(&mut self, new_setup: Option<geom::physics::PhysicsSetup>, kind_change: Option<(AnimTarget, BodyKind)>,
        bounce_toggle: Option<AnimTarget>, bounce_clear: Option<AnimTarget>, bounce_speed_change: Option<(AnimTarget, f64)>,
        start: Option<u8>, shown_restitution: f64, setup: geom::physics::PhysicsSetup) {
        // 套用收集到的修改（每項一筆 Undo）。出口佇列化後文件快照
        // 還沒更新，用 current 累積每筆 SetPhysics 後的設定，
        // 後續修改與啟動模擬讀累積值，同原 exec 後重讀文件。
        let mut current = setup;
        if let Some(s2) = new_setup {
            current = s2.clone();
            self.queue_exec(Command::SetPhysics { setup: s2 });
        }
        if let Some((target, kind)) = kind_change {
            if !matches!(kind, BodyKind::Dynamic | BodyKind::WakeOnHit)
                && self.state.physics_bounce_edit.as_ref() == Some(&target)
            {
                self.state.physics_bounce_edit = None;
                self.state.physics_bounce_ring_drag = None;
            }
            let mut s2 = current.clone();
            super::role_ui::set_kind(&mut s2, target, kind, shown_restitution);
            current = s2.clone();
            self.queue_exec(Command::SetPhysics { setup: s2 });
        }
        if let Some(target) = bounce_toggle {
            if self.state.physics_bounce_edit.as_ref() == Some(&target) {
                self.state.physics_bounce_edit = None;
            } else {
                self.state.physics_bounce_edit = Some(target);
            }
            self.state.physics_bounce_ring_drag = None;
        }
        if let Some(target) = bounce_clear {
            let mut s2 = current.clone();
            if let Some(b) = s2.bodies.iter_mut().find(|b| b.target == target) {
                b.bounce_dir = None;
            }
            current = s2.clone();
            self.queue_exec(Command::SetPhysics { setup: s2 });
        }
        if let Some((target, speed)) = bounce_speed_change {
            let mut s2 = current.clone();
            if let Some(b) = s2.bodies.iter_mut().find(|b| b.target == target) {
                b.bounce_speed = speed;
            }
            current = s2.clone();
            self.queue_exec(Command::SetPhysics { setup: s2 });
        }
        if let Some(mode) = start {
            self.anim_physics_start(mode, current, None);
        }
    }

    /// `redo`＝(段落 id, 物理片段 id)：只用該片段之前的動作重算並換掉它。
    pub(super) fn anim_physics_start(
        &mut self,
        mode: u8,
        mut setup: geom::physics::PhysicsSetup,
        redo: Option<(String, String)>,
    ) {
        // 預覽播放時收起反彈方向箭頭，避免箭頭停在原位誤導。
        self.state.physics_bounce_edit = None;
        self.state.physics_bounce_ring_drag = None;
        // 摩擦不顯示欄位，固定預設 0.5（烘焙時隨設定寫回文件）；
        // 反彈係數已由面板寫入文件設定，這裡不覆寫。
        for b in &mut setup.bodies {
            b.friction = 0.5;
        }
        let ctl = std::sync::Arc::new(automation::collision::Control::default());
        self.state.physics_ctl = Some(ctl.clone());
        let mut doc = self.doc().clone();
        let mut new_clip = self.state.physics_new_clip;
        let mut handoff = self.anim_clip().map(|c| c.id);
        if let Some((clip_id, action_id)) = &redo {
            let Some(clip) = doc.anim_clips.iter_mut().find(|c| &c.id == clip_id) else {
                return;
            };
            let Some(index) = clip.actions.iter().position(|a| &a.id == action_id) else {
                return;
            };
            clip.actions.truncate(index);
            // 前面沒有動作＝從靜止姿態起跑。
            new_clip = index == 0;
            handoff = Some(clip_id.clone());
        }
        self.state.physics_redo = redo;
        self.state.physics_bake_pending = mode != 0;
        // 啟動當下就定案，模擬中再切勾選框不影響這次結果。
        self.state.physics_append_pending = !new_clip;
        let opts = automation::physics::PhysicsOptions {
            setup: Some(setup),
            duration: None,
            // 密度不顯示欄位，固定預設 1000 kg/m³（只補缺密度者）。
            density: Some(1000.0),
            clip_name: Some(self.tr("panel.anim.physics").to_owned()),
            // 接目前段落末姿態起跑，前段移動中的固定物件延續推擠（碰撞後
            // 動態才接得住前段的碰撞）；另開新段落則從靜止姿態起跑。
            handoff_clip: if new_clip { None } else { handoff },
            // 地面設定直接用文件設定（面板開關／高度已寫入 setup）。
            no_ground: false,
            ground_height: None,
            control: Some(ctl),
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            self.state.physics_job = Some(rx);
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
                Err(e) => self.queue_set_err(e.message),
            }
        }
    }

    // 模擬結果烘焙成一般段落：之後播放/編輯/存檔都走同一條路，
    // 不保留物理引擎的即時狀態。
    fn anim_physics_apply(&mut self, outcome: automation::physics::PhysicsOutcome) {
        let mut lines = Vec::new();
        let cancelled = outcome.report["cancelled"].as_bool() == Some(true);
        if cancelled {
            lines.push(self.tr("panel.anim.physics_cancelled").to_owned());
        }
        if let Some(warnings) = outcome.report["warnings"].as_array() {
            for w in warnings {
                if let Some(w) = w.as_str() {
                    lines.push(crate::core_msg::localize_all(self.core.i18n, w));
                }
            }
        }
        let steps = outcome.report["steps"].as_u64().unwrap_or(0).to_string();
        let mut clip_name = outcome.clip.name.clone();
        if let Some((clip_id, action_id)) = self.state.physics_redo.take() {
            if let Some(name) = self.anim_resim_apply(outcome, &clip_id, &action_id) {
                let done = self.tr_args(
                    "panel.anim.physics_done",
                    &[("steps", &steps), ("name", &name)],
                );
                lines.insert(0, done);
                self.state.physics_preview = None;
            }
            self.state.physics_lines = Some(lines);
            return;
        }
        self.state.t = 0.0;
        self.state.set_clock(0.0);
        self.state.previewing = true;
        self.state.playing = true;
        if self.state.physics_bake_pending {
            self.state.physics_preview = None;
            self.queue_exec(Command::SetPhysics {
                setup: outcome.setup,
            });
            // 加入段落：把模擬動作接在目前段落最後（清舊碰撞停點，
            // 比照追加動作）；沒有目前段落時烘焙成新段落。
            let current = if self.state.physics_append_pending {
                self.anim_clip()
            } else {
                None
            };
            match current {
                Some(mut clip) => {
                    clip_name = clip.name.clone();
                    let clip_id = clip.id.clone();
                    // 從接觸時刻接手：模擬期間段落沒被改過才套用停點時間。
                    let bare = |c: &AnimClip| {
                        let mut c = c.clone();
                        geom::anim::touch::clear_stop_times(&mut c);
                        c.actions
                    };
                    let takeover = outcome
                        .takeover
                        .as_ref()
                        .filter(|t| bare(&t.clip) == bare(&clip));
                    if let Some(t) = takeover {
                        clip = t.clip.clone();
                    }
                    let before = clip.clone();
                    for mut a in outcome.clip.actions {
                        // 動作 id 唯一化，避免重複加入時撞名。
                        let base = a.id.clone();
                        let mut n = 2;
                        while clip.actions.iter().any(|x| x.id == a.id) {
                            a.id = format!("{base}-{n}");
                            n += 1;
                        }
                        match takeover {
                            Some(t) => t.place(&before, &mut a),
                            None => {
                                a.start = geom::anim::StartRule::AfterPrevious;
                                a.delay = 0.0;
                            }
                        }
                        clip.actions.push(a);
                        let last = clip.actions.len() - 1;
                        super::resim_ui::stamp_basis(&mut clip.actions, last);
                    }
                    clip.play.stop_at = None;
                    self.queue_exec(Command::UpsertAnimClip { clip });
                    self.state.clip = Some(clip_id);
                }
                None => {
                    // 模擬固定用同一個段落名稱，同名會沿用 id 而蓋掉舊段落。
                    let mut new_clip = outcome.clip;
                    make_distinct(&mut new_clip, &self.doc().anim_clips);
                    clip_name = new_clip.name.clone();
                    let clip_id = new_clip.id.clone();
                    self.queue_exec(Command::UpsertAnimClip { clip: new_clip });
                    self.state.clip = Some(clip_id);
                }
            }
            self.state.physics_append_pending = false;
        } else {
            self.state.physics_preview = Some(outcome.clip);
        }
        // 完成訊息放在最前面，警告接在後面。
        let done = self.tr_args("panel.anim.physics_done", &[("steps", &steps), ("name", &clip_name)]);
        let at = usize::from(cancelled);
        lines.insert(at, done);
        self.state.physics_lines = Some(lines);
    }

    /// 反彈方向箭頭 overlay（0.38.0，比照爆炸圖箭頭的簡化版）：面板點
    /// 動態／碰撞後動態物件旁的「反彈方向」後，物件中心出現箭頭（未設方向時先朝上
    /// +Z）與紅 X／綠 Y／藍 Z 三軸旋轉環；拖環繞該軸旋轉，箭頭即時
    /// 跟著轉，放開寫入文件設定（單筆 Undo）。不拖就關閉不會寫入，
    /// 仍沿接觸法線反彈；「清除方向」在面板上。
    ///
    /// 呼叫點：main.rs 舞台 overlay 區，與 `explode_arrows_overlay_ui`
    /// 同處呼叫 `self.physics_bounce_overlay_ui(&ctx, stage);`。
    /// 狀態欄位：`anim.physics_bounce_edit`（編輯中的物件）、
    /// `anim.physics_bounce_ring_drag`（拖環草稿），見 anim_ctrl.rs。
    pub(crate) fn physics_bounce_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        let Some(target) = self.state.physics_bounce_edit.clone() else {
            return;
        };
        let setup = self.doc().physics.clone();
        let Some(body) = setup.body(&target) else {
            self.state.physics_bounce_edit = None;
            self.state.physics_bounce_ring_drag = None;
            return;
        };
        if !matches!(body.kind, BodyKind::Dynamic | BodyKind::WakeOnHit) {
            self.state.physics_bounce_edit = None;
            self.state.physics_bounce_ring_drag = None;
            return;
        }
        let scene = self.doc().anim_scene();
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
        let orig_dir = normalize_dir(body.bounce_dir.unwrap_or([0.0, 0.0, 1.0]));
        let dir = self
            .state
            .physics_bounce_ring_drag
            .map(|(_, _, d)| d)
            .unwrap_or(orig_dir);
        // 箭頭長度依鏡頭距離縮放，遠近都看得清楚。
        let cam = self.core.camera.pos;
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
        let (Some(a), Some(b)) = (self.bounce_to_screen(stage, center), self.bounce_to_screen(stage, tip)) else {
            return;
        };
        let rings = self.bounce_rings(stage, center, len, a);
        let (pointer, hover_axis) = self.bounce_draw(ctx, &painter, a, b, &name, &rings);
        let to_cam = [
            cam.x as f64 - center[0],
            cam.y as f64 - center[1],
            cam.z as f64 - center[2],
        ];
        self.bounce_drag(ctx, &pointer, hover_axis, a, dir, to_cam, orig_dir, &setup, &target);
    }

    /// 世界座標轉舞台座標（與爆炸圖箭頭同一套投影）。
    fn bounce_to_screen(&self, stage: egui::Rect, p: [f64; 3]) -> Option<egui::Pos2> {
        self.core.camera
            .world_to_screen(
                glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32),
                stage.width(),
                stage.height(),
            )
            .map(|[x, y]| stage.min + egui::vec2(x, y))
    }

    /// 反彈方向三軸環的投影點列（真實 3D 平面投影）。
    fn bounce_rings(&self, stage: egui::Rect, center: [f64; 3], len: f64, a: egui::Pos2) -> Vec<(usize, Color32, &'static str, Vec<egui::Pos2>, egui::Pos2)> {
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
                if let Some(sp) = self.bounce_to_screen(stage, p) {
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
            let axis_tip = self.bounce_to_screen(stage, tip3).unwrap_or(a);
            if pts.len() >= 8 {
                rings.push((axis, color, label, pts, axis_tip));
            }
        }
        rings
    }

    /// 畫反彈箭頭、三軸環與提示；回傳 pointer 與最接近的環供拖曳判定。
    fn bounce_draw(&self, ctx: &egui::Context, painter: &egui::Painter, a: egui::Pos2, b: egui::Pos2, name: &str,
        rings: &[(usize, Color32, &'static str, Vec<egui::Pos2>, egui::Pos2)]) -> (egui::PointerState, Option<usize>) {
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
        let dragging_axis = self.state.physics_bounce_ring_drag.map(|(axis, _, _)| axis);
        // 畫箭頭、中心原點與物件名。橘黃色（0.39.1）：與紅 X 環
        // 區分，使用者一眼看出哪支是反彈方向箭頭。
        let color = Color32::from_rgb(0xF5, 0x9E, 0x0B);
        painter.arrow(a, b - a, egui::Stroke::new(3.5, color));
        painter.circle_filled(a, 7.0, color);
        painter.circle_stroke(a, 7.0, egui::Stroke::new(1.5, Color32::WHITE));
        painter.text(
            b + egui::vec2(6.0, -6.0),
            egui::Align2::LEFT_BOTTOM,
            name,
            egui::FontId::proportional(11.5),
            color,
        );
        // 畫三軸環、軸線與軸名，中心下方加一行操作提示。
        for (axis, ring_color, label, pts, axis_tip) in rings {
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
        (pointer, hover_axis)
    }

    /// 拖環旋轉反彈方向草稿，放開寫入 SetPhysics（單筆 Undo）。
    fn bounce_drag(&mut self, ctx: &egui::Context, pointer: &egui::PointerState, hover_axis: Option<usize>, a: egui::Pos2,
        dir: [f64; 3], to_cam: [f64; 3], orig_dir: [f64; 3], setup: &geom::physics::PhysicsSetup, target: &AnimTarget) {
        // 拖環：按下最接近的環開始，角度差繞該軸旋轉（依軸朝向鏡頭與否
        // 修正正負，同爆炸圖）；放開寫入 SetPhysics。
        if pointer.primary_pressed()
            && let Some(axis) = hover_axis
            && let Some(p) = pointer.interact_pos()
        {
            let ang = (p.y - a.y).atan2(p.x - a.x);
            self.state.physics_bounce_ring_drag = Some((axis, ang, dir));
            ctx.request_repaint();
            return;
        }
        if let Some((axis, last_ang, draft)) = self.state.physics_bounce_ring_drag {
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
                let sign = if to_cam[axis] > 0.0 { -1.0 } else { 1.0 };
                let rotated = rotate_around_axis(draft, axis, sign * delta);
                self.state.physics_bounce_ring_drag = Some((axis, ang, rotated));
                ctx.request_repaint();
            } else {
                self.state.physics_bounce_ring_drag = None;
                if draft != orig_dir {
                    let mut s2 = setup.clone();
                    if let Some(b) = s2.bodies.iter_mut().find(|b| b.target == *target) {
                        b.bounce_dir = Some(normalize_dir(draft));
                    }
                    self.queue_exec(Command::SetPhysics { setup: s2 });
                }
            }
        }
    }
}

/// 可設角色的零件（攤平實體去重複目標）：(目標, 實體 id, 名稱)。
pub(super) fn physics_targets(doc: &Doc) -> Vec<(AnimTarget, String, String)> {
    let scene = doc.anim_scene();
    let mut out: Vec<(AnimTarget, String, String)> = Vec::new();
    for flat in doc.flatten(false) {
        let target = match flat.instance_id {
            Some(inst) => scene
                .nodes
                .keys()
                .find(|t| matches!(t, AnimTarget::Instance { .. }) && t.leaf_id() == inst)
                .cloned()
                .unwrap_or_else(|| AnimTarget::node(flat.id)),
            None => AnimTarget::node(flat.id),
        };
        if !out.iter().any(|(t, _, _)| t == &target) {
            out.push((target, flat.id.to_owned(), flat.name.clone().into_owned()));
        }
    }
    out
}

/// 方向向量正規化；零向量退回 +Z（未設反彈方向時的預設朝上）。
fn normalize_dir(d: [f64; 3]) -> [f64; 3] {
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len > 1e-12 {
            [d[0] / len, d[1] / len, d[2] / len]
        } else {
            [0.0, 0.0, 1.0]
        }
}

/// 新段落與既有段落撞名（或撞 id）時加上序號，讓它另存而不是覆蓋。
fn make_distinct(clip: &mut AnimClip, existing: &[AnimClip]) {
    let taken = |name: &str, id: &str| existing.iter().any(|c| c.name == name || c.id == id);
    if !taken(&clip.name, &clip.id) {
        return;
    }
    let (name, id) = (clip.name.clone(), clip.id.clone());
    let mut n = 2;
    while taken(&format!("{name} {n}"), &format!("{id}-{n}")) {
        n += 1;
    }
    clip.name = format!("{name} {n}");
    clip.id = format!("{id}-{n}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: &str, name: &str) -> AnimClip {
        serde_json::from_value(serde_json::json!({ "id": id, "name": name, "actions": [] })).unwrap()
    }

    #[test]
    fn new_physics_clip_never_overwrites_an_existing_one() {
        let existing = [clip("physics-1", "物理模擬"), clip("physics-1-2", "物理模擬 2")];
        let mut c = clip("physics-1", "物理模擬");
        make_distinct(&mut c, &existing);
        assert_eq!((c.id.as_str(), c.name.as_str()), ("physics-1-3", "物理模擬 3"));
        let mut fresh = clip("physics-5", "其他");
        make_distinct(&mut fresh, &existing);
        assert_eq!((fresh.id.as_str(), fresh.name.as_str()), ("physics-5", "其他"));
    }
}
