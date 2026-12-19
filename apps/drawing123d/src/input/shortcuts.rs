//! 快速鍵與直接打數字：Esc／Enter 分派、草圖點擊結果套用、Gizmo 指令執行。

//! 鍵盤輸入的總分派。判斷順序即優先權：對話框與文字欄位先讓路，
//! 再 Esc／直接打數字／Enter，最後才是一般快速鍵，避免打字觸發工具。
use super::state::LastOp;
use crate::arrange_ctrl::Arrange;
use crate::chrome::Act;
use crate::gizmo_ctrl::GizmoNumericPrompt;
use crate::measure_ctrl::MeasureMode;
use crate::sketch_ctrl::{SketchClickAction, SketchTool};
use crate::App;
use doc::SceneNode;
use egui::{Context, Event, Key, Rect};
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

impl App {
    // ---------- 快速鍵 ----------

    pub(crate) fn handle_shortcuts(&mut self, ctx: &Context) {
        let was_focused = std::mem::take(&mut self.input.field_focused);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F1)) {
            self.chrome.help_open = !self.chrome.help_open;
        }
        // 匯入／單位／STEP 分流／匯出格式／截圖對話框自行處理 Enter／Esc
        if self.svg_dialog.is_some()
            || self.unit_dialog.is_some()
            || self.step_import_dialog.is_some()
            || self.export_format_dialog.is_some()
            || self.chrome.shot_dialog_open()
            || ctx.egui_wants_keyboard_input()
        {
            return;
        }
        let pressed = |key: Key| ctx.input(|i| i.key_pressed(key));
        let mods = ctx.input(|i| i.modifiers);
        if pressed(Key::Escape) {
            if !was_focused {
                self.escape();
            }
            return;
        }
        if self.chrome.help_open {
            return;
        }
        if let Some(text) = take_typed_number(ctx) {
            self.type_number(&text);
            return;
        }
        if pressed(Key::Enter) {
            self.enter_key();
            return;
        }
        let editing = self.sketch_session.is_some() || self.feature_session.is_some();
        let run = |app: &mut App, act: Act| app.run_act(act, Rect::NOTHING, ctx);
        // egui 把 Ctrl+C／V 轉成剪貼簿事件
        let copy = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)));
        let paste = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Paste(_))));
        if copy || paste {
            if !editing {
                run(self, if copy { Act::Copy } else { Act::Paste });
            }
            return;
        }
        if mods.command {
            if pressed(Key::D) && !editing {
                run(self, Act::Duplicate);
            } else if pressed(Key::Z) && !mods.shift {
                run(self, Act::Undo);
            } else if pressed(Key::Y) || (pressed(Key::Z) && mods.shift) {
                run(self, Act::Redo);
            } else if pressed(Key::T) && !editing {
                run(self, Act::ToggleGizmo);
            } else if pressed(Key::A) && !editing {
                self.select_all();
            } else if pressed(Key::G) && !editing {
                run(self, if mods.shift { Act::Ungroup } else { Act::Group });
            } else if pressed(Key::S) {
                run(self, if mods.shift { Act::SaveAs } else { Act::Save });
            } else if pressed(Key::O) {
                run(self, Act::Open);
            } else if pressed(Key::N) {
                run(self, Act::NewDoc);
            } else if pressed(Key::E) {
                run(self, Act::ExportStl);
            }
            return;
        }
        if pressed(Key::F) {
            let now = ctx.input(|i| i.time);
            self.fit_all(now);
            ctx.request_repaint();
            return;
        }
        // v0.24：草圖模式按 D 切到智慧尺寸。
        if let Some(ss) = &mut self.sketch_session
            && !mods.alt
            && !mods.shift
            && pressed(Key::D)
        {
            ss.set_tool(SketchTool::Dimension);
            return;
        }
        if editing || mods.alt {
            return;
        }
        let has_sel = !self.session.selection.is_empty();
        if (pressed(Key::Delete) || pressed(Key::Backspace)) && has_sel {
            run(self, Act::Delete);
        } else if pressed(Key::H) {
            if mods.shift {
                run(self, Act::ShowAll);
            } else if has_sel {
                run(self, Act::Hide);
            }
        } else if mods.shift {
        } else if pressed(Key::M) {
            run(self, Act::ToggleGizmo);
        } else if pressed(Key::S) {
            if has_sel {
                run(self, Act::ScaleGizmo);
            } else {
                self.set_err(self.tr("err.scale.need_selection").to_owned());
            }
        } else if pressed(Key::U) {
            run(self, Act::Extrude);
        } else if pressed(Key::V) {
            run(self, Act::Revolve);
        } else if pressed(Key::P) {
            run(self, Act::PushPull);
        } else if pressed(Key::E) {
            run(self, Act::Fillet);
        } else if pressed(Key::K) {
            run(self, Act::EdgeTweak);
        } else if pressed(Key::C) {
            run(self, Act::Chamfer);
        } else if pressed(Key::J) {
            run(self, Act::Shell);
        } else if pressed(Key::A) {
            run(self, Act::Align);
        } else if pressed(Key::I) {
            run(self, Act::Measure(MeasureMode::Measure));
        } else if pressed(Key::T) {
            run(self, Act::Snap);
        }
    }

    /// Esc 由內而外逐層取消（順序同 V16）。
    // Esc 一次只退最上層（拖曳→待選工具→草圖→特徵→選取…），
    // 不一次全清：使用者按錯時還能停在上一層繼續工作。
    fn escape(&mut self) {
        // v0.18 Stage 5：草圖拖曳中的 Esc 先取消拖曳（丟掉預覽，doc 沒動過）。
        let sketch_drag_cancelled = self
            .sketch_session
            .as_mut()
            .is_some_and(|ss| ss.drag_cancel());
        if sketch_drag_cancelled {
            self.set_ok(self.tr("msg.sketch.drag_cancelled").to_owned());
            return;
        }
        // 動畫沿路徑移動正在點草圖線段：先停止點選（已選的段落保留）
        if self.anim_path_picking() {
            if let Some(p) = self.anim.path.as_mut() {
                p.picking = false;
            }
            return;
        }
        // 打孔／共用孔待挖工具啟用中先取消
        if self.cancel_shared_hole_tool() {
            return;
        }
        if self.cancel_hole_tool() {
            return;
        }
        // 物件樹兩側面板不由 Esc 收起：按工具列其他功能按鈕才切換（使用者要求）。
        // 放置與縮放面板自行處理 Esc
        if self.panels.place.is_some() || self.scale_panel_open() {
            return;
        }
        if self.input.drag.take().is_some() || self.gizmo.is_dragging() {
            self.gizmo.cancel();
        } else if self.chrome.help_open {
            self.chrome.help_open = false;
        } else if self.mat_picker.open {
            self.mat_picker.open = false;
            self.mat_live_preview = None;
        } else if let Some(ss) = &mut self.sketch_session {
            self.input.dim = None;
            if !ss.cancel_step() {
                self.sketch_session = None;
                self.set_ok(self.tr("msg.sketch.exited").to_owned());
            }
        } else if self.feature_session.is_some() {
            self.feature_session = None;
            self.feature_preview = None;
            self.pending_verify = None;
            self.set_ok(self.tr("msg.feature.edit_cancelled").to_owned());
        } else if self.arrange.take().is_some() {
            self.set_ok(self.tr("msg.tool.cancelled").to_owned());
        } else if self.input.armed.take().is_some() {
            self.set_ok(self.tr("msg.tool.cancelled").to_owned());
        } else if self.chrome.nav.is_some() {
            self.chrome.nav = None;
        } else if self.gizmo.prompt.is_some() {
            self.gizmo.prompt = None;
            self.input.last_op = None;
        } else if self.gizmo.enabled && !self.session.selection.is_empty() {
            self.gizmo.enabled = false;
            self.input.last_op = None;
        } else if self.sub_sel.is_some() {
            self.sub_sel = None;
        } else {
            self.session.selection.clear();
            self.mat_live_preview = None;
        }
    }

    fn enter_key(&mut self) {
        if matches!(self.arrange, Some(Arrange::Nurbs(_))) {
            self.nurbs_commit();
            return;
        }
        if matches!(self.arrange, Some(Arrange::Pattern(_))) {
            self.pattern_commit();
            return;
        }
        if matches!(self.arrange, Some(Arrange::Resize(_))) {
            self.resize_confirm();
            return;
        }
        if matches!(self.arrange, Some(Arrange::Mesh(_))) {
            self.mesh_enter();
            return;
        }
        if self
            .feature_session
            .as_ref()
            .is_some_and(|f| f.verify_req_id.is_none())
        {
            self.commit_feature_session();
            return;
        }
        // 智慧尺寸的 Enter 由圖上的輸入框自己處理。
        if self
            .sketch_session
            .as_ref()
            .is_some_and(|ss| ss.tool == SketchTool::Dimension)
        {
            return;
        }
        // 草圖模式中按 Enter 完成開放聚合線／樣條線
        if let Some(ss) = &mut self.sketch_session
            && let Some(SceneNode::Sketch(sk)) = self.session.doc.find(&ss.sketch_id).cloned()
        {
            let sid = ss.sketch_id.clone();
            let action = ss.finish_open_chain(&sk, &self.i18n);
            self.apply_sketch_action(sid, action);
        }
    }

    // 草圖點擊的結果統一在這裡落成 Command：sketch_ctrl 只回傳意圖，
    // 不直接改 doc，Undo 與 doc_rev 記帳才只有一個入口。
    pub(super) fn apply_sketch_action(&mut self, sketch_id: String, action: SketchClickAction) {
        match action {
            SketchClickAction::UpdateEntities(entities, msg) => {
                self.exec(Command::SetSketchEntities {
                    id: sketch_id,
                    entities,
                });
                self.set_ok(msg);
            }
            SketchClickAction::UpdateEntitiesWithConstraints(entities, constraints, msg) => {
                // 先寫圖元，再逐條發 AddConstraint（走 session.execute 才能逐條收錯誤，
                // 其餘記帳比照 exec：成功加 doc_rev、失敗 force_resync）。
                match self.session.execute(Command::SetSketchEntities {
                    id: sketch_id.clone(),
                    entities,
                }) {
                    Ok(_) => {
                        self.doc_rev = self.doc_rev.wrapping_add(1);
                        self.gizmo.prompt = None;
                        let mut failed: Option<String> = None;
                        for c in constraints {
                            match self.session.execute(Command::AddConstraint {
                                sketch_id: sketch_id.clone(),
                                constraint: c,
                            }) {
                                Ok(_) => self.doc_rev = self.doc_rev.wrapping_add(1),
                                Err(e) => {
                                    if failed.is_none() {
                                        failed = Some(e);
                                    }
                                }
                            }
                        }
                        match failed {
                            None => self.set_ok(msg),
                            Some(e) => self.set_err(e),
                        }
                    }
                    Err(e) => {
                        self.inspector.force_resync();
                        self.set_err(e);
                    }
                }
            }
            SketchClickAction::Msg(m) => self.set_ok(m),
            SketchClickAction::Err(e) => self.set_err(e),
            SketchClickAction::None | SketchClickAction::RequestProjectFace => {}
        }
    }

    pub(crate) fn select_all(&mut self) {
        self.sub_sel = None;
        self.session.selection = self
            .session
            .doc
            .nodes
            .iter()
            .filter(|n| !n.hidden())
            .map(|n| n.id().to_owned())
            .collect();
        let n = self.session.selection.len();
        self.set_ok(self.tr_args("msg.select.all", &[("count", &n.to_string())]));
    }

    /// 沒有欄位在輸入時直接打數字：送到目前工具的主要欄位。
    fn type_number(&mut self, text: &str) {
        if self.arrange.is_some() {
            self.pattern_type(text);
        } else if let Some(ss) = &self.sketch_session {
            let key = (ss.tool, ss.draft_pts.len());
            if let Some(d) = self.input.dim.as_mut().filter(|d| d.key == key) {
                d.bufs[0] = text.to_owned();
                d.typed[0] = true;
                d.take_focus = true;
            }
        } else if let Some(fs) = &mut self.feature_session {
            fs.type_into_main(text);
        } else if self.gizmo.enabled
            && let Some(op) = &self.input.last_op
            && op.rev == self.doc_rev
            && op.ids == self.session.selection
        {
            self.gizmo.prompt = Some(GizmoNumericPrompt {
                handle: op.handle,
                pivot: op.pivot,
                ids: op.ids.clone(),
                buf: text.to_owned(),
                focus_requested: true,
                select_all: false,
                replace_rev: Some(op.rev),
            });
        }
    }

    // 只有單軸操作才記成 LastOp：多軸變化無法用一個數字重現，
    // 記下來反而會讓之後打的數字套錯軸。
    /// 執行 Gizmo 產生的指令，並記住單軸操作供「直接打數字修改上一步」。
    pub(crate) fn exec_gizmo(&mut self, cmd: Command) {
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
        let keep_pivot = self
            .gizmo
            .custom_pivot_for(&self.session.selection, self.doc_rev);
        let shift = match &cmd {
            Command::Translate { delta, .. } => DVec3::from_array(*delta),
            _ => DVec3::ZERO,
        };
        self.exec(cmd);
        if !self.status_err
            && let Some(p) = keep_pivot
        {
            self.gizmo.custom_pivot = Some(crate::gizmo_ctrl::CustomPivot {
                ids: self.session.selection.clone(),
                point: p + shift,
                rev: self.doc_rev,
            });
        }
        self.input.last_op = op.filter(|_| !self.status_err).map(|(handle, pivot, ids)| {
            self.session.selection = ids.clone();
            LastOp {
                handle,
                pivot: DVec3::from_array(pivot),
                ids,
                rev: self.doc_rev,
            }
        });
    }
}
