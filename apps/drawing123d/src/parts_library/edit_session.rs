//! 零件幾何編輯場景：開始、橫幅、完成與取消。

use super::*;

impl<'a> PartsCtx<'a> {
    /// 進入／離開編輯場景時清掉綁在舊文件上的暫態工具狀態，
    /// 避免選取／草圖／特徵預覽指向不存在的節點。
    pub(super) fn clear_part_edit_transients(&mut self) {
        // 跨領域暫態（草圖／特徵／排列／面選取／gizmo／孔工具／inspector）
        // 走出口由 adapter 清；實例選取是自己狀態，直接清。
        self.clear_selected_instance();
        self.exits.push(PartsExit::ClearTransients);
    }

    /// 是否有非同步作業或工具狀態會和編輯場景切換打架。
    fn part_edit_busy(&self) -> bool {
        self.core.pending_bools
            || self.core.pending_verify
            || self.core.step_parsing
            || self.assembly.pending.is_some()
            || self.assembly.dialog.is_some()
            || self.parts.pending_solid.is_some()
            || self.parts.pending_edit_save.is_some()
            || self.parts_dialog_open()
            || self.core.holes_dialog_open
            || self.core.sketch_active
            || self.core.feature_active
            || self.core.arrange_active
    }

    /// 零件庫面板「編輯幾何」入口：切到獨立編輯場景（原文件收起來）。
    pub(super) fn begin_part_edit(&mut self, part_id: String) {
        if self.part_editing().is_some() || self.part_edit_busy() {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        // 成功收尾（清暫態、關零件庫、開爆炸圖、自動取景）見 parts_after；
        // 共用孔／螺紋孔視窗不關（0.23.1，編輯場景已種入規格／定義）
        let rev = self.core.doc_rev;
        self.exec_then(Command::BeginPartEdit { part_id }, PartsAfter::BeginEditDone(rev));
    }

    /// 編輯中橫幅：顯示正在編輯哪個零件＋完成／取消（手機也好點的大按鈕）。
    pub(crate) fn part_edit_banner_ui(&mut self, ctx: &Context, stage: Rect) {
        // 巢狀編輯共用孔草圖時先讓草圖橫幅顯示，完成／取消零件
        // 編輯等草圖編輯結束（session 也擋下）
        if self.shared_hole_editing().is_some() {
            return;
        }
        let Some((_, part_name)) = self.part_editing() else {
            return;
        };
        let part_name = part_name.to_owned();
        let saving = self.parts.pending_edit_save.is_some();
        let title = self.tr_args("panel.parts.editing_title", &[("name", part_name.as_str())]);
        let hint = self.tr(if saving {
            "panel.parts.editing_saving"
        } else {
            "panel.parts.editing_hint"
        })
        .to_owned();
        let finish_label = self.tr("panel.parts.edit_finish").to_owned();
        let cancel_label = self.tr("panel.parts.edit_cancel").to_owned();
        let mut action = 0u8; // 1=完成 2=取消
        egui::Window::new(title)
            .default_pos(egui::pos2(stage.center().x - 170.0, stage.top() + 10.0))
            .default_width(340.0)
            .resizable(false)
            .collapsible(false)
            .constrain_to(stage)
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.label(RichText::new(hint.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!saving, egui::Button::new(finish_label.as_str()))
                        .clicked()
                    {
                        action = 1;
                    }
                    if ui
                        .add_enabled(!saving, egui::Button::new(cancel_label.as_str()))
                        .clicked()
                    {
                        action = 2;
                    }
                });
            });
        match action {
            1 => self.finish_part_edit(),
            2 => self.cancel_part_edit(),
            _ => {}
        }
    }

    /// 完成編輯：編輯場景必須恰好一顆實體（草圖不算），世界擺放烘進
    /// 幾何送背景 worker 匯出 STEP 驗證，回來才 exec 存回。
    fn finish_part_edit(&mut self) {
        if self.part_editing().is_none()
            || self.shared_hole_editing().is_some()
            || self.parts.pending_edit_save.is_some()
        {
            return;
        }
        if self.core.pending_bools || self.core.pending_verify {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        // 收集編輯場景的實體；組裝／零件幾何存回時會遺失，直接擋下
        fn collect(nodes: &[SceneNode], solids: &mut Vec<String>, has_assembly: &mut bool) {
            for n in nodes {
                match n {
                    SceneNode::Solid(s) => solids.push(s.id.clone()),
                    SceneNode::Group(g) => collect(&g.children, solids, has_assembly),
                    SceneNode::Assembly(_) | SceneNode::Instance(_) => *has_assembly = true,
                    SceneNode::Sketch(_) => {}
                }
            }
        }
        let mut solids = Vec::new();
        let mut has_assembly = false;
        collect(&self.doc().nodes, &mut solids, &mut has_assembly);
        if has_assembly {
            self.set_err(self.tr("err.parts.edit_has_assembly").to_owned());
            return;
        }
        let [solid_id] = solids.as_slice() else {
            let key = if solids.is_empty() {
                "err.parts.edit_no_solid"
            } else {
                "err.parts.edit_multi_solid"
            };
            self.set_err(self.tr(key).to_owned());
            return;
        };
        let solid_id = solid_id.clone();
        let Some(SceneNode::Solid(sol)) = self.doc().find(&solid_id) else {
            self.set_err(self.tr("err.parts.edit_no_solid").to_owned());
            return;
        };
        let geom = sol.geom.clone();
        let matrix = self.doc()
            .world_of(&solid_id)
            .map(|m| m.to_cols_array())
            .unwrap_or([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let request_id = *self.next_req_id;
        *self.next_req_id += 1;
        self.parts.pending_edit_save = Some(PendingPartEditSave {
            request_id,
            doc_rev: self.core.doc_rev,
        });
        self.worker.submit(WorkerTask::SolidPartStep { request_id, geom, matrix });
        self.set_ok(self.tr("msg.parts.edit_saving").to_owned());
    }

    /// 取消編輯：丟掉編輯場景，原文件原樣還原。
    fn cancel_part_edit(&mut self) {
        if self.part_editing().is_none()
            || self.shared_hole_editing().is_some()
            || self.parts.pending_edit_save.is_some()
        {
            return;
        }
        if self.core.pending_bools || self.core.pending_verify {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        let rev = self.core.doc_rev;
        self.exec_then(Command::CancelPartEdit, PartsAfter::CancelEditDone(rev));
    }
}
