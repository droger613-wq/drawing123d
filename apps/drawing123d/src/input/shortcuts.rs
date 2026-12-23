//! 快速鍵與直接打數字：Esc／Enter 分派、草圖點擊結果套用、Gizmo 指令執行。

//! 鍵盤輸入的總分派。判斷順序即優先權：對話框與文字欄位先讓路，
//! 再 Esc／直接打數字／Enter，最後才是一般快速鍵，避免打字觸發工具。
use super::context::{ArrangeKind, InputCtx, InputExit, ShortcutStep};
use super::state::LastOp;
use crate::chrome::Act;
use crate::gizmo_ctrl::{CustomPivot, GizmoNumericPrompt};
use crate::measure_ctrl::MeasureMode;
use crate::sketch_ctrl::{SketchClickAction, SketchTool};
use doc::SceneNode;
use egui::{Context, Event, Key};
use glam::DVec3;
use session::Command;
use ui_kit::normalize_ime_digits;
use viewport::gizmo::GizmoHandle;

/// 取走本幀「直接打的數字」文字事件（含全形數字）。
fn take_typed_number(ctx: &Context) -> Option<String> {
    ctx.input_mut(|i| {
        let mut out = String::new();
        i.events.retain(|e| match e {
            Event::Text(t)
                if !t.is_empty()
                    && t.chars().all(|c| {
                        c.is_ascii_digit() || "０１２３４５６７８９.．-－".contains(c)
                    }) =>
            {
                out.push_str(&normalize_ime_digits(t));
                false
            }
            _ => true,
        });
        (!out.is_empty()).then_some(out)
    })
}

impl InputCtx<'_> {
    // ---------- 快速鍵 ----------

    pub(crate) fn handle_shortcuts(&mut self, ctx: &Context) -> ShortcutStep {
        let was_focused = std::mem::take(&mut self.state.field_focused);
        // F1 切換後的 help 狀態要餵給下面的 Esc 分層與守門（同幀生效）
        let mut help_open = self.core.help_open;
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F1)) {
            help_open = !help_open;
            self.queue(InputExit::SetHelpOpen(help_open));
        }
        // 匯入／單位／STEP 分流／匯出格式／截圖對話框自行處理 Enter／Esc
        if self.core.modal_dialog_open || ctx.egui_wants_keyboard_input() {
            return ShortcutStep::Done;
        }
        let pressed = |key: Key| ctx.input(|i| i.key_pressed(key));
        let mods = ctx.input(|i| i.modifiers);
        if pressed(Key::Escape) {
            if !was_focused {
                self.escape(help_open);
            }
            return ShortcutStep::Done;
        }
        if help_open {
            return ShortcutStep::Done;
        }
        if let Some(text) = take_typed_number(ctx) {
            self.type_number(&text);
            return ShortcutStep::Done;
        }
        if pressed(Key::Enter) {
            return self.enter_key();
        }
        let editing = self.core.sketch.is_some() || self.core.feature.is_some();
        // egui 把 Ctrl+C／V 轉成剪貼簿事件
        let copy = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)));
        let paste = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Paste(_))));
        if copy || paste {
            if !editing {
                self.queue(InputExit::RunAct(if copy { Act::Copy } else { Act::Paste }));
            }
            return ShortcutStep::Done;
        }
        if mods.command {
            if pressed(Key::D) && !editing {
                self.queue(InputExit::RunAct(Act::Duplicate));
            } else if pressed(Key::Z) && !mods.shift {
                self.queue(InputExit::RunAct(Act::Undo));
            } else if pressed(Key::Y) || (pressed(Key::Z) && mods.shift) {
                self.queue(InputExit::RunAct(Act::Redo));
            } else if pressed(Key::T) && !editing {
                self.queue(InputExit::RunAct(Act::ToggleGizmo));
            } else if pressed(Key::A) && !editing {
                self.select_all();
            } else if pressed(Key::G) && !editing {
                self.queue(InputExit::RunAct(if mods.shift { Act::Ungroup } else { Act::Group }));
            } else if pressed(Key::S) {
                self.queue(InputExit::RunAct(if mods.shift { Act::SaveAs } else { Act::Save }));
            } else if pressed(Key::O) {
                self.queue(InputExit::RunAct(Act::Open));
            } else if pressed(Key::N) {
                self.queue(InputExit::RunAct(Act::NewDoc));
            } else if pressed(Key::E) {
                self.queue(InputExit::RunAct(Act::ExportStl));
            }
            return ShortcutStep::Done;
        }
        if pressed(Key::F) {
            let now = ctx.input(|i| i.time);
            self.queue(InputExit::FitAll { now });
            return ShortcutStep::Done;
        }
        // v0.24：草圖模式按 D 切到智慧尺寸。
        if self.core.sketch.is_some() && !mods.alt && !mods.shift && pressed(Key::D) {
            self.queue(InputExit::SetSketchTool(SketchTool::Dimension));
            return ShortcutStep::Done;
        }
        if editing || mods.alt {
            return ShortcutStep::Done;
        }
        let has_sel = !self.selection().is_empty();
        if (pressed(Key::Delete) || pressed(Key::Backspace)) && has_sel {
            self.queue(InputExit::RunAct(Act::Delete));
        } else if pressed(Key::H) {
            if mods.shift {
                self.queue(InputExit::RunAct(Act::ShowAll));
            } else if has_sel {
                self.queue(InputExit::RunAct(Act::Hide));
            }
        } else if mods.shift {
        } else if pressed(Key::M) {
            self.queue(InputExit::RunAct(Act::ToggleGizmo));
        } else if pressed(Key::S) {
            if has_sel {
                self.queue(InputExit::RunAct(Act::ScaleGizmo));
            } else {
                self.queue_set_err(self.tr("err.scale.need_selection").to_owned());
            }
        } else if pressed(Key::U) {
            self.queue(InputExit::RunAct(Act::Extrude));
        } else if pressed(Key::V) {
            self.queue(InputExit::RunAct(Act::Revolve));
        } else if pressed(Key::P) {
            self.queue(InputExit::RunAct(Act::PushPull));
        } else if pressed(Key::E) {
            self.queue(InputExit::RunAct(Act::Fillet));
        } else if pressed(Key::K) {
            self.queue(InputExit::RunAct(Act::EdgeTweak));
        } else if pressed(Key::C) {
            self.queue(InputExit::RunAct(Act::Chamfer));
        } else if pressed(Key::J) {
            self.queue(InputExit::RunAct(Act::Shell));
        } else if pressed(Key::A) {
            self.queue(InputExit::RunAct(Act::Align));
        } else if pressed(Key::I) {
            self.queue(InputExit::RunAct(Act::Measure(MeasureMode::Measure)));
        } else if pressed(Key::T) {
            self.queue(InputExit::RunAct(Act::Snap));
        }
        ShortcutStep::Done
    }

    /// Esc 由內而外逐層取消（順序同 V16）。
    // Esc 一次只退最上層（拖曳→待選工具→草圖→特徵→選取…），
    // 不一次全清：使用者按錯時還能停在上一層繼續工作。
    fn escape(&mut self, help_open: bool) {
        // v0.18 Stage 5：草圖拖曳中的 Esc 先取消拖曳（丟掉預覽，doc 沒動過）。
        if self.core.sketch.as_ref().is_some_and(|sk| sk.drag_active) {
            self.queue(InputExit::SketchDragCancel);
            self.queue_set_ok(self.tr("msg.sketch.drag_cancelled").to_owned());
            return;
        }
        // 動畫沿路徑移動正在點草圖線段：先停止點選（已選的段落保留）
        if self.core.anim_path_picking {
            self.queue(InputExit::StopAnimPathPicking);
            return;
        }
        if self.core.anim_role_picking {
            self.queue(InputExit::StopAnimRolePicking);
            return;
        }
        // 打孔／共用孔待挖工具啟用中先取消
        if self.core.shared_armed {
            self.queue(InputExit::CancelSharedHoleTool);
            return;
        }
        if self.core.holes_armed {
            self.queue(InputExit::CancelHoleTool);
            return;
        }
        // 物件樹兩側面板不由 Esc 收起：按工具列其他功能按鈕才切換（使用者要求）。
        // 放置與縮放面板自行處理 Esc
        if self.core.place_label_key.is_some() || self.core.scale_open {
            return;
        }
        if self.state.drag.take().is_some() || self.core.gizmo_dragging {
            self.queue(InputExit::GizmoCancel);
        } else if help_open {
            self.queue(InputExit::SetHelpOpen(false));
        } else if self.core.mat_picker_open {
            self.queue(InputExit::CloseMatPicker);
        } else if self.core.sketch.is_some() {
            let would = self.core.sketch.as_ref().unwrap().cancel_step_would;
            self.state.dim = None;
            self.queue(InputExit::SketchCancelStep);
            if !would {
                self.queue(InputExit::ExitSketch);
                self.queue_set_ok(self.tr("msg.sketch.exited").to_owned());
            }
        } else if self.core.feature.is_some() {
            self.queue(InputExit::ExitFeature);
            self.queue_set_ok(self.tr("msg.feature.edit_cancelled").to_owned());
        } else if self.core.arrange.is_some() {
            self.queue(InputExit::CancelArrange);
            self.queue_set_ok(self.tr("msg.tool.cancelled").to_owned());
        } else if self.state.armed.take().is_some() {
            self.queue_set_ok(self.tr("msg.tool.cancelled").to_owned());
        } else if self.core.nav_open {
            self.queue(InputExit::ClearNav);
        } else if self.core.gizmo_prompt_open {
            self.queue(InputExit::ClearGizmoPrompt);
            self.state.last_op = None;
        } else if self.core.gizmo_enabled && !self.selection().is_empty() {
            self.queue(InputExit::DisableGizmo);
            self.state.last_op = None;
        } else if self.core.sub_sel.is_some() {
            self.queue(InputExit::ClearSubSel);
        } else {
            self.queue(InputExit::SetSelection(Vec::new()));
            self.queue(InputExit::ClearMatLivePreview);
        }
    }

    fn enter_key(&mut self) -> ShortcutStep {
        match self.core.arrange {
            Some(ArrangeKind::Nurbs) => {
                self.queue(InputExit::NurbsCommit);
                return ShortcutStep::Done;
            }
            Some(ArrangeKind::Pattern) => {
                self.queue(InputExit::PatternCommit);
                return ShortcutStep::Done;
            }
            Some(ArrangeKind::Resize) => {
                self.queue(InputExit::ResizeConfirm);
                return ShortcutStep::Done;
            }
            Some(ArrangeKind::Mesh) => {
                self.queue(InputExit::MeshEnter);
                return ShortcutStep::Done;
            }
            _ => {}
        }
        if self
            .core
            .feature
            .as_ref()
            .is_some_and(|f| !f.verify_pending)
        {
            self.queue(InputExit::CommitFeature);
            return ShortcutStep::Done;
        }
        // 智慧尺寸的 Enter 由圖上的輸入框自己處理。
        if self
            .core
            .sketch
            .as_ref()
            .is_some_and(|sk| sk.tool == SketchTool::Dimension)
        {
            return ShortcutStep::Done;
        }
        // 草圖模式中按 Enter 完成開放聚合線／樣條線（adapter 接 session）
        if let Some(sketch) = &self.core.sketch
            && matches!(self.doc().find(&sketch.sketch_id), Some(SceneNode::Sketch(_)))
        {
            return ShortcutStep::EnterSketchFinish(sketch.sketch_id.clone());
        }
        ShortcutStep::Done
    }

    // 草圖點擊的結果統一在這裡落成 Command：sketch_ctrl 只回傳意圖，
    // 不直接改 doc，Undo 與 doc_rev 記帳才只有一個入口。
    pub(crate) fn apply_sketch_action(&mut self, sketch_id: String, action: SketchClickAction) {
        match action {
            SketchClickAction::UpdateEntities(entities, msg) => {
                self.queue_exec(Command::SetSketchEntities {
                    id: sketch_id,
                    entities,
                });
                self.queue_set_ok(msg);
            }
            SketchClickAction::UpdateEntitiesWithConstraints(entities, constraints, msg) => {
                self.queue(InputExit::ExecSketchWithConstraints {
                    sketch_id,
                    entities,
                    constraints,
                    msg,
                });
            }
            SketchClickAction::Msg(m) => self.queue_set_ok(m),
            SketchClickAction::Err(e) => self.queue_set_err(e),
            SketchClickAction::None | SketchClickAction::RequestProjectFace => {}
        }
    }

    pub(crate) fn select_all(&mut self) {
        self.queue(InputExit::ClearSubSel);
        let ids: Vec<String> = self
            .doc()
            .nodes
            .iter()
            .filter(|n| !n.hidden())
            .map(|n| n.id().to_owned())
            .collect();
        let n = ids.len();
        self.queue(InputExit::SetSelection(ids));
        self.queue_set_ok(self.tr_args("msg.select.all", &[("count", &n.to_string())]));
    }

    /// 沒有欄位在輸入時直接打數字：送到目前工具的主要欄位。
    fn type_number(&mut self, text: &str) {
        if self.core.arrange.is_some() {
            self.queue(InputExit::PatternType(text.to_owned()));
        } else if let Some(sketch) = &self.core.sketch {
            let key = (sketch.tool, sketch.draft_pts.len());
            if let Some(d) = self.state.dim.as_mut().filter(|d| d.key == key) {
                d.bufs[0] = text.to_owned();
                d.typed[0] = true;
                d.take_focus = true;
            }
        } else if self.core.feature.is_some() {
            self.queue(InputExit::FeatureTypeMain(text.to_owned()));
        } else if self.core.gizmo_enabled
            && let Some(op) = &self.state.last_op
            && op.rev == self.core.doc_rev
            && op.ids.as_slice() == self.core.selection
        {
            let prompt = GizmoNumericPrompt {
                handle: op.handle,
                pivot: op.pivot,
                ids: op.ids.clone(),
                buf: text.to_owned(),
                focus_requested: true,
                select_all: false,
                replace_rev: Some(op.rev),
            };
            self.queue(InputExit::SetGizmoPrompt(prompt));
        }
    }

    // 只有單軸操作才記成 LastOp：多軸變化無法用一個數字重現，
    // 記下來反而會讓之後打的數字套錯軸。
    /// Gizmo 指令執行前半：算出單軸操作與自訂中心位移，
    /// adapter 執行指令後再呼叫 `exec_gizmo_finish` 收尾。
    pub(crate) fn exec_gizmo_plan(
        &mut self,
        cmd: Command,
    ) -> (
        Command,
        Option<(GizmoHandle, [f64; 3], Vec<String>)>,
        Option<DVec3>,
        DVec3,
    ) {
        let single = |v: &[f64; 3], rest: f64| {
            let mut axes = (0..3).filter(|&a| (v[a] - rest).abs() > 1e-9);
            axes.next().filter(|_| axes.next().is_none())
        };
        let op = match &cmd {
            Command::Translate { ids, delta } => {
                single(delta, 0.0).map(|a| (GizmoHandle::Move(a as _), [0.0; 3], ids.clone()))
            }
            Command::Rotate {
                ids, axis, pivot, ..
            } => single(axis, 0.0).map(|a| (GizmoHandle::Rotate(a as _), *pivot, ids.clone())),
            Command::Scale { ids, factor, pivot } => {
                let handle = if (factor[0] - factor[1]).abs() < 1e-9
                    && (factor[1] - factor[2]).abs() < 1e-9
                {
                    Some(GizmoHandle::ScaleUniform)
                } else {
                    single(factor, 1.0).map(|a| GizmoHandle::Scale(a as _))
                };
                handle.zip(*pivot).map(|(h, p)| (h, p, ids.clone()))
            }
            _ => None,
        };
        // 使用者指定過 Gizmo 中心時，移動後中心要跟著物體走；旋轉與縮放繞著它，它自己不動
        // （keep_pivot 由 adapter 依執行前的選取/版次先算好放進 core）
        let keep_pivot = self.core.gizmo_custom_pivot;
        let shift = match &cmd {
            Command::Translate { delta, .. } => DVec3::from_array(*delta),
            _ => DVec3::ZERO,
        };
        (cmd, op, keep_pivot, shift)
    }

    /// Gizmo 指令執行後半：記住單軸操作供「直接打數字修改上一步」。
    /// `status_err`/`doc_rev`/`selection` 是 adapter 執行指令後讀到的值。
    pub(crate) fn exec_gizmo_finish(
        &mut self,
        op: Option<(GizmoHandle, [f64; 3], Vec<String>)>,
        keep_pivot: Option<DVec3>,
        shift: DVec3,
        status_err: bool,
        doc_rev: u64,
        selection: Vec<String>,
    ) {
        if !status_err && let Some(p) = keep_pivot {
            self.queue(InputExit::SetCustomPivot(CustomPivot {
                ids: selection,
                point: p + shift,
                rev: doc_rev,
            }));
        }
        let last = op.filter(|_| !status_err);
        if let Some((_, _, ids)) = &last {
            self.queue(InputExit::SetSelection(ids.clone()));
        }
        self.state.last_op = last.map(|(handle, pivot, ids)| LastOp {
            handle,
            pivot: DVec3::from_array(pivot),
            ids,
            rev: doc_rev,
        });
    }
}
