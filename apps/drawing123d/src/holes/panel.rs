//! 螺紋孔面板、打孔控制列與點擊打孔。

use super::*;

impl<'a> HolesCtx<'a> {
    /// 螺紋孔規格浮動視窗：命名規格列表（明細＋引用數）、
    /// 「打這個螺孔」直接進入待鑽狀態、新增／編輯／刪除、
    /// 每列可把全部引用該規格的孔批次改指到另一規格；每條規格
    /// 展開已打螺孔管理樹（宿主＋位置＋貫穿／盲孔深度），點一列
    /// 選取宿主並定位、每列可刪除（零件模板孔分開標示）。
    pub(crate) fn holes_panel_ui(&mut self, ui: &mut egui::Ui, view: DefView) {
        // 編輯零件期間照常可用（0.23.1）：場景種入了原文件規格，
        // 打的孔完成編輯時同步回零件定義與全部連結零件
        if !self.holes.open {
            return;
        }
        if self.shared_hole_editing().is_some() {
            ui.weak(self.tr("panel.dock.editing_busy"));
            return;
        }
        let ctx = ui.ctx().clone();
        self.validate_hole_state();
        let use_label = self.tr("panel.holes.use_spec").to_owned();
        let edit_label = self.tr("panel.parts.edit").to_owned();
        let delete_label = self.tr("panel.parts.delete").to_owned();
        let mut refs: Vec<Vec<HoleUseRef>> = Vec::new();
        let rows: Vec<DefRow> = self.doc()
            .hole_specs
            .iter()
            .map(|spec| {
                // 管理樹：場景已打螺孔＋零件模板（模板不計入已打數）
                let uses =
                    collect_hole_uses(&self.doc().nodes, &self.doc().part_library.parts, spec);
                let items: Vec<DefUse> = uses
                    .iter()
                    .map(|r| DefUse {
                        label: self.hole_use_label(
                            r.template_part.as_deref(),
                            r.assembly_id.as_deref(),
                            r.focus_id.as_deref(),
                            &r.host_name,
                        ),
                        detail: self.hole_use_detail(r.position, r.depth),
                        selected: match (&r.assembly_id, &r.focus_id) {
                            (Some(aid), Some(iid)) => self
                                .core
                                .selected_instance
                                .as_ref()
                                .is_some_and(|(a, i)| a == aid && i == iid),
                            _ => [&r.focus_id, &r.top_id]
                                .into_iter()
                                .flatten()
                                .any(|id| self.selection().iter().any(|s| s == id)),
                        },
                        pickable: r.template_part.is_none(),
                        deletable: r.target.is_some(),
                    })
                    .collect();
                let scene_count = uses.iter().filter(|u| u.template_part.is_none()).count();
                refs.push(uses);
                DefRow {
                    id: spec.id.clone(),
                    name: spec.name.clone(),
                    badge: DefBadge::None,
                    buttons: vec![
                        DefButton::new(use_label.as_str()).toggle(
                            self.holes.armed && self.holes.selected_spec_id.as_deref() == Some(spec.id.as_str()),
                        ),
                        DefButton::new(edit_label.as_str()),
                        DefButton::new(delete_label.as_str()),
                    ],
                    detail: self.hole_spec_detail(spec),
                    uses_header: self
                        .tr_args("panel.shared.uses_header", &[("count", &scene_count.to_string())]),
                    uses: items,
                }
            })
            .collect();
        let options = self.hole_spec_options();
        let texts = DefTexts {
            heading: None,
            empty: self.tr("panel.holes.empty").to_owned(),
            empty_hint: self.tr("panel.holes.empty_hint").to_owned(),
            delete_use: self.tr("panel.holes.delete_hole").to_owned(),
            use_prefix: Some(self.tr("panel.dock.holes_prefix").to_owned()),
            uses_empty: self.tr("panel.dock.holes_none").to_owned(),
        };
        let add_label = self.tr("panel.holes.add_spec").to_owned();
        let replace_label = self.tr("panel.holes.replace_to").to_owned();
        let batch_label = self.tr("panel.holes.batch_apply").to_owned();
        let now_sec = ctx.input(|i| i.time);
        let mut search = std::mem::take(&mut self.holes.search);
        let mut replace_targets = std::mem::take(&mut self.holes.replace_targets);
        let mut add = false;
        let mut replace_all: Option<(String, String)> = None;
        let mut event = None;
        if view == DefView::Uses {
            event = self.def_list_ui(ui, &texts, &rows, &mut search, view, |_, _| {});
        } else {
        dock_scroll(ui, "hole_specs_scroll", |ui| {
            if ui.button(add_label.as_str()).clicked() {
                add = true;
            }
            // 每列：把全部引用這條規格的孔批次改指到另一條規格
            event = self.def_list_ui(ui, &texts, &rows, &mut search, view, |ui, i| {
                let row_id = &rows[i].id;
                if options.len() < 2 {
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(replace_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
                    let fallback = options.iter().find(|(id, _)| id != row_id).map(|(id, _)| id.clone());
                    let target = replace_targets
                        .entry(row_id.clone())
                        .or_insert_with(|| fallback.clone().unwrap_or_default());
                    if target == row_id || !options.iter().any(|(id, _)| id == target) {
                        *target = fallback.unwrap_or_default();
                    }
                    let mut selected = Some(target.clone());
                    spec_combo(ui, &format!("hole_replace_{row_id}"), &options, &mut selected, 150.0);
                    if let Some(to) = selected {
                        *target = to.clone();
                        if ui.small_button(batch_label.as_str()).clicked() {
                            replace_all = Some((row_id.clone(), to));
                        }
                    }
                });
            });
            // 選取項動作區：選規格／待鑽深度／選取宿主的孔清單
            if !rows.is_empty() {
                ui.separator();
                self.hole_controls_ui(ui);
            }
        });
        }
        self.holes.search = search;
        self.holes.replace_targets = replace_targets;
        if add {
            self.open_add_hole_spec_dialog();
        }
        if let Some((from, to)) = replace_all {
            self.exec(Command::ReplaceHoleSpec {
                from_spec_id: from,
                to_spec_id: to,
                scope: HoleSpecScope::All,
            });
        }
        let Some(event) = event else { return };
        match event {
            DefEvent::Button { row, button } => {
                let spec_id = rows[row].id.clone();
                match button {
                    // 按命名孔直接待鑽：點實體或零件的面就照這條規格鑽，
                    // 可連打；再按一次同一條就停止
                    0 => self.apply_hole_control_action(Some(ControlAction::UseSpec(spec_id)), None),
                    1 => self.open_edit_hole_spec_dialog(spec_id),
                    _ => self.exec(Command::DeleteHoleSpec { spec_id }),
                }
            }
            DefEvent::PickUse { row, item } => {
                let r = &refs[row][item];
                let label = rows[row].uses[item].label.clone();
                // 選宿主本身（群組內的實體也選得到，孔清單立刻對上）
                self.pick_def_use(
                    r.assembly_id.as_deref(),
                    r.focus_id.as_deref(),
                    r.focus_id.as_deref(),
                    r.focus_id.as_deref(),
                    &label,
                    "msg.shared.located",
                    now_sec,
                );
            }
            DefEvent::DeleteUse { row, item } => {
                let r = &refs[row][item];
                if let Some(target) = r.target.clone() {
                    self.exec(Command::DeleteHole { target, hole_id: r.hole_id.clone() });
                }
            }
        }
    }

    // ---------- 打孔控制區（螺紋孔視窗下方的選取項動作區） ----------

    /// 打孔控制區：選規格、待鑽深度（貫穿／盲孔）、打孔開關、
    /// 選取宿主（一般實體／Instance）的孔清單（單顆改規格／刪除）、
    /// 單一宿主內批次換規格。
    pub(crate) fn hole_controls_ui(&mut self, ui: &mut egui::Ui) {
        if self.shared_hole_editing().is_some() {
            return;
        }
        self.validate_hole_state();
        let options = self.hole_spec_options();
        // 沒有規格時視窗只顯示空清單與「新增規格」（呼叫端不呼叫這裡）
        if options.is_empty() {
            return;
        }
        let mut action: Option<ControlAction> = None;
        self.hole_controls_setup(ui, &options);
        let drill_label = self
            .tr(if self.holes.armed {
                "panel.holes.stop_drill"
            } else {
                "panel.holes.drill"
            })
            .to_owned();
        let drill_hint = self
            .tr(if self.holes.armed {
                "panel.holes.drilling_hint"
            } else {
                "panel.holes.drill_hint"
            })
            .to_owned();
        ui.horizontal_wrapped(|ui| {
            if ui.button(drill_label.as_str()).clicked() {
                action = Some(ControlAction::ToggleDrill);
            }
            ui.label(RichText::new(drill_hint.as_str()).size(11.0).color(LIGHT_CAD.muted));
        });

        // 孔清單目標：選取的一般實體，或 Instance 目標。沒選目標
        // 不解除待鑽狀態，因為按命名孔後是靠點面決定目標；
        // 只提示孔清單需要選取。
        let Some(target) = self.hole_host_target() else {
            if !self.holes.armed {
                let hint = self.tr("panel.holes.need_target").to_owned();
                ui.label(RichText::new(hint.as_str()).size(11.5).color(LIGHT_CAD.muted));
            }
            self.apply_hole_control_action(action, None);
            return;
        };
        self.hole_controls_list(ui, &target, &options, &mut action);

        self.apply_hole_control_action(action, Some(target));
    }

    /// 螺孔控制區設定段：規格下拉與深度同步；打孔鈕與孔清單在主體，
    /// 因為目標宿主守門決定清單是否顯示。
    fn hole_controls_setup(&mut self, ui: &mut egui::Ui, options: &[(String, String)]) {
        // 命名螺孔的「打這個螺孔」在上方規格清單（按下去直接待鑽，
        // 再按一次停止），這裡不再重複一排按鈕
        let select_label = self.tr("panel.holes.select_spec").to_owned();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(select_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
            spec_combo(
                ui,
                "hole_selected_spec",
                &options,
                &mut self.holes.selected_spec_id,
                150.0,
            );
        });
        // 規格下拉剛換過時，待鑽深度立刻帶新規格值（不等下一幀）
        self.sync_hole_drill_depth();

        // 待鑽深度：貫穿／盲孔每次選（預設帶規格值，比照共用孔），
        // 打下的每顆孔存自己的深度覆寫
        let through_label = self.tr("panel.shared.through").to_owned();
        let blind_label = self.tr("panel.shared.blind").to_owned();
        let depth_label = self.tr("panel.shared.depth").to_owned();
        let unit = self.unit();
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.holes.drill_through, true, through_label.as_str());
            ui.radio_value(&mut self.holes.drill_through, false, blind_label.as_str());
            if !self.holes.drill_through {
                ui.label(RichText::new(depth_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
                drag_value_length(ui, &mut self.holes.drill_depth, 0.5, 0.1..=10000.0, unit, true);
            }
        });

        // 建議牙型圈數：盲孔用待鑽深度、貫穿用選取實體厚度估計
        // （點選實體先算；沒選實體不顯示，自動上限切削時依實際
        // 宿主厚度算）。自訂上限超過建議值提示效能影響。
        if let Some(spec) = self
            .holes
            .selected_spec_id
            .as_deref()
            .and_then(|id| self.doc().hole_spec(id))
            .cloned()
            && let Some((turns, length)) = self.thread_turn_suggestion(
                self.holes.drill_through,
                self.holes.drill_depth,
                spec.pitch,
            )
        {
            let label = self.tr_args(
                "panel.holes.turns_suggested",
                &[
                    ("turns", &trim_num(turns)),
                    ("length", &self.unit().format_mm(length)),
                    ("pitch", &self.unit().format_mm(spec.pitch.unwrap_or(0.0))),
                    ("unit", self.unit().code()),
                ],
            );
            ui.label(RichText::new(label.as_str()).size(11.5).color(LIGHT_CAD.muted));
            if spec.max_turns.is_some_and(|cap| cap > turns) {
                let over = self.tr("dialog.holes.max_turns_over").to_owned();
                ui.label(RichText::new(over.as_str()).size(11.5).color(egui::Color32::from_rgb(200, 120, 40)));
            }
        }
    }

    fn hole_controls_list(
        &mut self, ui: &mut egui::Ui, target: &HoleTarget,
        options: &[(String, String)], action: &mut Option<ControlAction>,
    ) {
        // 這個宿主的孔清單：規格名稱下拉（單顆改規格）＋生效深度＋刪除
        let holes = self.doc().holes_for_target(&target).unwrap_or_default();
        let list_title = self.tr_args(
            "panel.holes.hole_list",
            &[("count", &holes.len().to_string())],
        );
        ui.label(RichText::new(list_title.as_str()).size(11.5).color(LIGHT_CAD.muted));
        if holes.is_empty() {
            let empty = self.tr("panel.holes.hole_empty").to_owned();
            ui.label(RichText::new(empty.as_str()).size(11.5).color(LIGHT_CAD.muted));
        }
        for (idx, hole) in holes.iter().enumerate() {
            self.hole_controls_row(ui, idx, hole, options, action);
        }
        self.hole_controls_batch(ui, &holes, options, action);
    }

    fn hole_controls_row(
        &self, ui: &mut egui::Ui, idx: usize, hole: &doc::HoleFeature,
        options: &[(String, String)], action: &mut Option<ControlAction>,
    ) {
        let delete_label = self.tr("panel.holes.delete_hole").to_owned();
        let missing_label = self.tr("panel.holes.missing_spec").to_owned();
        let through_word = self.tr("panel.shared.through").to_owned();
        let row_label = self.tr_args(
            "panel.holes.hole_row",
            &[("n", &(idx + 1).to_string())],
        );
        // 生效深度：這顆孔的覆寫優先，沒有覆寫用規格深度
        let depth_text = match self.doc().hole_spec(&hole.spec_id) {
            Some(spec) => match hole.effective_depth(spec) {
                None => through_word.clone(),
                Some(d) => self.tr_args(
                    "panel.shared.blind_depth",
                    &[("depth", &self.unit().format_mm(d)), ("unit", self.unit().code())],
                ),
            },
            None => match hole.depth_override {
                Some(HoleDepth::Blind(d)) => self.tr_args(
                    "panel.shared.blind_depth",
                    &[("depth", &self.unit().format_mm(d)), ("unit", self.unit().code())],
                ),
                _ => through_word.clone(),
            },
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(row_label.as_str()).size(11.5));
            if options.iter().any(|(id, _)| id == &hole.spec_id) {
                let mut selected = Some(hole.spec_id.clone());
                spec_combo(
                    ui,
                    &format!("hole_row_spec_{}", hole.id),
                    &options,
                    &mut selected,
                    150.0,
                );
                if let Some(spec_id) = selected
                    && spec_id != hole.spec_id
                {
                    *action = Some(ControlAction::SetHoleSpec {
                        hole_id: hole.id.clone(),
                        spec_id,
                    });
                }
            } else {
                // 引用不存在的規格（壞檔）：顯示缺失，仍可刪除這顆孔
                ui.label(
                    RichText::new(missing_label.as_str())
                        .size(11.5)
                        .color(LIGHT_CAD.muted),
                );
            }
            ui.label(
                RichText::new(depth_text.as_str())
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
            if ui.small_button(delete_label.as_str()).clicked() {
                *action = Some(ControlAction::DeleteHole { hole_id: hole.id.clone() });
            }
        });
    }

    fn hole_controls_batch(
        &mut self, ui: &mut egui::Ui, holes: &[doc::HoleFeature],
        options: &[(String, String)], action: &mut Option<ControlAction>,
    ) {
        // 單一宿主內批次換規格
        if options.len() >= 2 && !holes.is_empty() {
            let batch_title = self.tr("panel.holes.batch_instance").to_owned();
            let from_label = self.tr("panel.holes.batch_from").to_owned();
            let to_label = self.tr("panel.holes.batch_to").to_owned();
            let apply_label = self.tr("panel.holes.batch_apply").to_owned();
            ui.label(RichText::new(batch_title.as_str()).size(11.5).color(LIGHT_CAD.muted));
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(from_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
                spec_combo(ui, "hole_batch_from", &options, &mut self.holes.batch_from, 130.0);
                ui.label(RichText::new(to_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
                spec_combo(ui, "hole_batch_to", &options, &mut self.holes.batch_to, 130.0);
                let ready = self.holes.batch_from.is_some()
                    && self.holes.batch_to.is_some()
                    && self.holes.batch_from != self.holes.batch_to;
                if ui
                    .add_enabled(ready, egui::Button::new(apply_label.as_str()))
                    .clicked()
                    && let (Some(from), Some(to)) =
                        (self.holes.batch_from.clone(), self.holes.batch_to.clone())
                {
                    *action = Some(ControlAction::BatchHost { from, to });
                }
            });
        }
    }

    fn apply_hole_control_action(
        &mut self,
        action: Option<ControlAction>,
        target: Option<HoleTarget>,
    ) {
        match action {
            Some(ControlAction::UseSpec(spec_id)) => {
                // 再按一次同一條命名孔就停止待鑽（切換）
                if self.holes.armed
                    && self.holes.selected_spec_id.as_deref() == Some(spec_id.as_str())
                {
                    self.holes.armed = false;
                    self.set_ok(self.tr("msg.holes.cancelled").to_owned());
                } else {
                    self.holes.selected_spec_id = Some(spec_id);
                    self.sync_hole_drill_depth();
                    self.holes.armed = true;
                    self.shared.armed = false;
                    self.set_ok(self.tr("msg.holes.armed").to_owned());
                }
            }
            Some(ControlAction::ToggleDrill) => {
                self.holes.armed = !self.holes.armed;
                if self.holes.armed {
                    self.sync_hole_drill_depth();
                    self.shared.armed = false;
                    self.set_ok(self.tr("msg.holes.armed").to_owned());
                } else {
                    self.set_ok(self.tr("msg.holes.cancelled").to_owned());
                }
            }
            Some(ControlAction::SetHoleSpec { hole_id, spec_id }) => {
                if let Some(target) = target {
                    self.exec(Command::SetHoleSpec { target, hole_id, spec_id });
                }
            }
            Some(ControlAction::DeleteHole { hole_id }) => {
                if let Some(target) = target {
                    self.exec(Command::DeleteHole { target, hole_id });
                }
            }
            Some(ControlAction::BatchHost { from, to }) => {
                if let Some(target) = target {
                    self.exec(Command::ReplaceHoleSpec {
                        from_spec_id: from,
                        to_spec_id: to,
                        scope: HoleSpecScope::Target(target),
                    });
                }
            }
            None => {}
        }
    }

    // ---------- 3D 點面打孔 ----------

    /// 打孔工具啟用時點到實體面：把世界座標的命中點／法線換算回
    /// 宿主局部座標（一般實體是實體局部、Instance 是原型局部，
    /// 扣除爆炸顯示位移與擺放變換），再 exec `AddHole`（深度用
    /// 待鑽區選的貫穿／盲孔，存成這顆孔的覆寫）。一般實體不必
    /// 先變零件就能打；工具保持啟用，可連打多顆，Esc 或
    /// 「停止打孔」結束。
    pub(crate) fn hole_click(&mut self, hit: viewport::PickHit) {
        if !self.holes.armed {
            return;
        }
        let Some(spec_id) = self.holes.selected_spec_id.clone() else {
            self.set_err(self.tr("err.holes.need_spec").to_owned());
            self.holes.open = true;
            return;
        };
        // 目標：組裝實例（solid_id 是 instance id）、Instance 節點，
        // 或一般實體
        let Some((target, select_id)) = self.hole_target_for_pick(&hit.top_id, &hit.solid_id) else {
            self.set_err(self.tr("err.holes.need_instance").to_owned());
            return;
        };
        // 顯示世界矩陣（含爆炸位移）求逆，命中點／法線換回局部座標
        let Some(world) = self.display_world(&hit.top_id, &hit.solid_id) else {
            self.set_err(self.tr("err.holes.need_face").to_owned());
            return;
        };
        let inv = world.inverse();
        let local_point = inv.transform_point3(DVec3::new(
            hit.point.x as f64,
            hit.point.y as f64,
            hit.point.z as f64,
        ));
        let local_dir = inv.transform_vector3(DVec3::new(
            hit.normal.x as f64,
            hit.normal.y as f64,
            hit.normal.z as f64,
        ));
        if !local_point.is_finite() || !local_dir.is_finite() || local_dir.length_squared() <= 1e-18 {
            self.set_err(self.tr("err.holes.need_face").to_owned());
            return;
        }
        // 選取同步到被打的宿主，孔清單立刻顯示新孔
        match &target {
            HoleTarget::Instance { assembly_id: Some(aid), .. } => {
                self.select_assembly_instance(aid.clone(), select_id);
            }
            _ => self.select_host(select_id),
        }
        let depth_override = self.hole_drill_depth_override();
        self.exec(Command::AddHole {
            target,
            position: local_point.to_array(),
            direction: local_dir.normalize().to_array(),
            spec_id,
            depth_override,
        });
    }
}
