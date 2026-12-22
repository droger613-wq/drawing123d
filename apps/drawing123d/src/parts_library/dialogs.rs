//! 零件庫的納入、編輯與重新匯入對話框。

use super::*;

impl<'a> PartsCtx<'a> {
    pub(super) fn add_part_dialog_ui(&mut self, ctx: &Context) {
        let Some(mut d) = self.parts.add_dialog.take() else {
            return;
        };
        // 先算好顯示文字，對話框 closure 只用區域變數與 d 的欄位
        let title = self.tr("dialog.parts.add_title").to_owned();
        let body = match &d.kind {
            AddPartKind::Assembly { source_name, link_count, .. } => self.tr_args(
                "dialog.parts.add_body",
                &[
                    ("source", source_name.as_str()),
                    ("count", &link_count.to_string()),
                ],
            ),
            AddPartKind::Solid { solid_name, .. } => self.tr_args(
                "dialog.parts.add_solid_body",
                &[("name", solid_name.as_str())],
            ),
        };
        let name_label = self.tr("dialog.parts.name_label").to_owned();
        let ok_label = self.tr("dialog.confirm.ok").to_owned();
        let cancel_label = self.tr("dialog.confirm.cancel").to_owned();
        // 不用 Enter 確認：名稱欄打中文時 Enter 是選字，誤觸會直接納入
        let mut action = AddAction::None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = AddAction::Cancel;
        }
        egui::Modal::new(egui::Id::unique("parts_add_dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(title.as_str()).strong().size(15.0));
            ui.label(RichText::new(body.as_str()).size(12.0));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(name_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add_sized([240.0, 24.0], egui::TextEdit::singleline(&mut d.name));
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(ok_label.as_str()).clicked() {
                    action = AddAction::Confirm;
                }
                if ui.button(cancel_label.as_str()).clicked() {
                    action = AddAction::Cancel;
                }
            });
        });
        match action {
            AddAction::None => self.parts.add_dialog = Some(d),
            AddAction::Cancel => {
                // 取消不留殘留（不 exec、不建條目）
                self.set_ok(self.tr("msg.parts.add_cancelled").to_owned());
            }
            AddAction::Confirm => {
                // 先把 kind 裡要用的值複製出來，之後才能把 d 放回對話框
                let confirm = match &d.kind {
                    AddPartKind::Assembly { assembly_id, proto_id, .. } => {
                        (Some((assembly_id.clone(), *proto_id)), None)
                    }
                    AddPartKind::Solid { solid_id, .. } => (None, Some(solid_id.clone())),
                };
                match confirm {
                (Some((assembly_id, proto_id)), _) => {
                    // 成功就打開零件庫面板；失敗保留對話框（收尾見 parts_after）
                    let rev = self.core.doc_rev;
                    self.exec_then(
                        Command::AddPartToLibrary {
                            assembly_id,
                            proto_id,
                            name: d.name.clone(),
                        },
                        PartsAfter::AddPartDone(d, rev),
                    );
                }
                (_, Some(solid_id)) => {
                    if d.name.trim().is_empty() {
                        self.set_err(self.tr("err.parts.name_blank").to_owned());
                        self.parts.add_dialog = Some(d);
                    } else if self.parts.pending_solid.is_some() {
                        self.set_err(self.tr("err.parts.solid_busy").to_owned());
                        self.parts.add_dialog = Some(d);
                    } else {
                        // 幾何先送背景 worker 匯出 STEP＋解析驗證，
                        // 回來才 exec；失敗不留殘留、原實體不動
                        let geom = match self.doc().find(&solid_id) {
                            Some(SceneNode::Solid(s)) => s.geom.clone(),
                            _ => {
                                self.set_err(self.tr("err.parts.solid_missing").to_owned());
                                return;
                            }
                        };
                        let request_id = *self.next_req_id;
                        *self.next_req_id += 1;
                        self.parts.pending_solid = Some(PendingSolidPart {
                            request_id,
                            solid_id,
                            name: d.name.trim().to_owned(),
                            doc_rev: self.core.doc_rev,
                        });
                        self.worker.submit(WorkerTask::SolidPartStep {
                            request_id,
                            geom,
                            matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
                        });
                        self.set_ok(self.tr("msg.parts.solid_converting").to_owned());
                    }
                }
                (None, None) => {}
                }
            }
        }
    }

    /// 一般實體 STEP 匯出解析完成（main poll_worker 分流過來）：
    /// 文件沒被改過才 exec 轉換；失敗或文件已變都不留殘留。
    pub(crate) fn solid_part_step_done(
        &mut self,
        request_id: u64,
        result: Result<(String, String, StepAssembly), String>,
    ) {
        // 零件編輯存回的結果（與納入零件庫共用 worker 任務，以 request_id 分流）
        if let Some(pending) = self.parts.pending_edit_save.take_if(|p| p.request_id == request_id) {
            if pending.doc_rev != self.core.doc_rev {
                self.set_err(self.tr("err.parts.edit_changed").to_owned());
                return;
            }
            match result {
                Ok((data, hash, asm)) => {
                    // 存回成功清暫態並開面板；失敗留在編輯場景（收尾見 parts_after）
                    let rev = self.core.doc_rev;
                    self.exec_then(
                        Command::SavePartEdit { data, hash, asm },
                        PartsAfter::EditSaveDone(rev),
                    );
                }
                Err(e) => {
                    let detail = crate::core_msg::localize_all(self.i18n(), &e);
                    self.set_err(self.tr_args("err.parts.edit_failed", &[("e", detail.as_str())]));
                }
            }
            return;
        }
        let Some(pending) = self.parts.pending_solid.take_if(|p| p.request_id == request_id) else {
            return;
        };
        if pending.doc_rev != self.core.doc_rev {
            self.set_err(self.tr("err.parts.solid_changed").to_owned());
            return;
        }
        match result {
            Ok((data, hash, asm)) => {
                // 成功開面板並清失效面選取（收尾見 parts_after）
                let rev = self.core.doc_rev;
                self.exec_then(
                    Command::AddSolidToLibrary {
                        solid_id: pending.solid_id.clone(),
                        name: pending.name.clone(),
                        data,
                        hash,
                        source_name: format!("{}.step", pending.name),
                        asm,
                    },
                    PartsAfter::SolidDone(rev),
                );
            }
            Err(e) => {
                let detail = crate::core_msg::localize_all(self.i18n(), &e);
                self.set_err(self.tr_args("err.parts.solid_failed", &[("e", detail.as_str())]));
            }
        }
    }

    // ---------- 零件庫面板 ----------

    /// 刪除零件（面板與編輯對話框共用）：被引用時 session Err 訊息會顯示；
    /// 成功且編輯對話框正開著這個零件就一併關掉（收尾見 parts_after）。
    pub(super) fn delete_part(&mut self, part_id: String, dialog: Option<EditPartDialog>) {
        let rev = self.core.doc_rev;
        self.exec_then(
            Command::DeletePart { part_id: part_id.clone() },
            PartsAfter::DeletePartDone(part_id, dialog, rev),
        );
    }

    // ---------- 編輯零件 ----------

    pub(super) fn open_edit_part_dialog(&mut self, part_id: String) {
        let Some(part) = self.doc().part(&part_id) else {
            return;
        };
        self.parts.edit_dialog = Some(EditPartDialog {
            part_id,
            name: part.name.clone(),
            hex: part.color.clone().unwrap_or_default(),
        });
    }

    pub(super) fn edit_part_dialog_ui(&mut self, ctx: &Context) {
        // 零件已不存在（刪除／復原）就關掉對話框，不留失效狀態
        let stale = self
            .parts
            .edit_dialog
            .as_ref()
            .is_some_and(|d| self.doc().part(&d.part_id).is_none());
        if stale {
            self.parts.edit_dialog = None;
            return;
        }
        let Some(mut d) = self.parts.edit_dialog.take() else {
            return;
        };
        let part_name = self.doc()
            .part(&d.part_id)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let title = self.tr_args("dialog.parts.edit_title", &[("name", part_name.as_str())]);
        let name_label = self.tr("dialog.parts.name_label").to_owned();
        let rename_label = self.tr("dialog.parts.rename_apply").to_owned();
        let color_label = self.tr("dialog.parts.default_color").to_owned();
        let hex_label = self.tr("panel.inspector.hex").to_owned();
        let color_apply_label = self.tr("dialog.parts.color_apply").to_owned();
        let color_clear_label = self.tr("dialog.parts.color_clear").to_owned();
        let reimport_label = self.tr("dialog.parts.reimport_geometry").to_owned();
        let reimport_hover = self.tr("dialog.parts.reimport_hover").to_owned();
        let delete_label = self.tr("panel.parts.delete").to_owned();
        let delete_hover = self.tr("panel.parts.delete_hover").to_owned();
        let close_label = self.tr("dialog.confirm.cancel").to_owned();
        let no_color = self.tr("panel.parts.no_color").to_owned();
        let current_color = self.doc()
            .part(&d.part_id)
            .and_then(|p| p.color.clone());

        let mut action = EditAction::None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = EditAction::Close;
        }
        egui::Modal::new(egui::Id::unique("parts_edit_dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(title.as_str()).strong().size(15.0));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(name_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add_sized([220.0, 24.0], egui::TextEdit::singleline(&mut d.name));
                if ui.button(rename_label.as_str()).clicked() {
                    action = EditAction::Rename;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                crate::library_panel::color_swatch(
                    ui,
                    current_color.as_deref(),
                    current_color.as_deref().unwrap_or(no_color.as_str()),
                );
                ui.label(RichText::new(color_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
            });
            // 既有色票元件（inspector 同款）：點色票直接套用為預設顏色
            if let Some(hex) = palette_swatches(ui, current_color.as_deref().unwrap_or("")) {
                action = EditAction::SetColor(hex);
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(hex_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add_sized([90.0, 24.0], egui::TextEdit::singleline(&mut d.hex));
                if ui.button(color_apply_label.as_str()).clicked() {
                    action = EditAction::SetColor(d.hex.clone());
                }
                if ui.button(color_clear_label.as_str()).clicked() {
                    action = EditAction::ClearColor;
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(reimport_label.as_str())
                    .on_hover_text(reimport_hover.as_str())
                    .clicked()
                {
                    action = EditAction::Reimport;
                }
                if ui
                    .button(delete_label.as_str())
                    .on_hover_text(delete_hover.as_str())
                    .clicked()
                {
                    action = EditAction::Delete;
                }
                if ui.button(close_label.as_str()).clicked() {
                    action = EditAction::Close;
                }
            });
        });
        match action {
            EditAction::None => self.parts.edit_dialog = Some(d),
            EditAction::Close => {}
            EditAction::Rename => {
                self.exec_then(
                    Command::RenamePart {
                        part_id: d.part_id.clone(),
                        name: d.name.clone(),
                    },
                    PartsAfter::RestoreEdit(d),
                );
            }
            EditAction::SetColor(hex) => {
                let rev = self.core.doc_rev;
                self.exec_then(
                    Command::SetPartColor {
                        part_id: d.part_id.clone(),
                        color: Some(hex.clone()),
                    },
                    PartsAfter::EditColorDone(d, Some(hex), rev),
                );
            }
            EditAction::ClearColor => {
                let rev = self.core.doc_rev;
                self.exec_then(
                    Command::SetPartColor {
                        part_id: d.part_id.clone(),
                        color: None,
                    },
                    PartsAfter::EditColorDone(d, None, rev),
                );
            }
            EditAction::Reimport => {
                // 關掉編輯對話框再選檔，避免兩個對話框疊在一起；
                // 選檔取消時從零件庫面板再按「編輯」即可
                self.pick_part_reimport_file(d.part_id.clone());
            }
            EditAction::Delete => {
                // 刪不掉（被引用）時保留編輯對話框（收尾見 parts_after）
                let part_id = d.part_id.clone();
                self.delete_part(part_id, Some(d));
            }
        }
    }

    // ---------- 重新匯入零件幾何 ----------

    /// 選 STEP 檔重新匯入零件：沿用組裝匯入的選檔流程（桌面 rfd、
    /// WASM web::pick_file），target 以 `part:<id>` 編碼分流。
    fn pick_part_reimport_file(&mut self, part_id: String) {
        self.pick_assembly_file(Some(format!("part:{part_id}")));
    }

    /// 背景解析完成（由 assembly_import_done 分流過來）：開 proto 選擇
    /// 對話框，確認才 exec；解析失敗開錯誤對話框，舊零件不動。
    pub(crate) fn part_reimport_parsed(
        &mut self,
        part_id: String,
        file: String,
        path: Option<String>,
        text: String,
        hash: String,
        result: Result<StepAssembly, String>,
    ) {
        let current_proto = self.doc()
            .part(&part_id)
            .map(|p| p.proto_id)
            .unwrap_or(0);
        let (payload, selected_proto) = match result {
            Ok(asm) if asm.instances.is_empty() || asm.proto_count == 0 => {
                (ReimportPayload::NoInstances, 0)
            }
            Ok(asm) => {
                let selected = if current_proto < asm.proto_count { current_proto } else { 0 };
                (ReimportPayload::Parsed(asm), selected)
            }
            Err(e) => (ReimportPayload::ParseFailed(e), 0),
        };
        self.parts.open = true;
        self.parts.reimport_dialog = Some(ReimportPartDialog {
            part_id,
            file,
            path,
            text,
            hash,
            payload,
            selected_proto,
        });
    }

    pub(super) fn reimport_part_dialog_ui(&mut self, ctx: &Context) {
        let Some(mut d) = self.parts.reimport_dialog.take() else {
            return;
        };
        let part_name = self.doc()
            .part(&d.part_id)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let title = self.tr_args("dialog.parts.reimport_title", &[("name", part_name.as_str())]);
        let body = self.tr_args("dialog.parts.reimport_body", &[("file", d.file.as_str())]);
        // proto 列（標籤＋實例數）先算好 owned，closure 只處理 radio 選擇
        let proto_rows: Vec<(u32, String)> = match &d.payload {
            ReimportPayload::Parsed(asm) => (0..asm.proto_count)
                .map(|proto_id| {
                    let count = asm.instances.iter().filter(|i| i.proto_id == proto_id).count();
                    let label = self.tr_args(
                        "dialog.assembly_import.proto_line",
                        &[("n", &(proto_id + 1).to_string()), ("count", &count.to_string())],
                    );
                    (proto_id, label)
                })
                .collect(),
            _ => Vec::new(),
        };
        let error: Option<String> = match &d.payload {
            ReimportPayload::Parsed(_) => None,
            ReimportPayload::ParseFailed(e) => {
                let detail = crate::core_msg::localize_all(self.i18n(), e);
                Some(format!("{}\n{detail}", self.tr("err.assembly.parse_failed")))
            }
            ReimportPayload::NoInstances => Some(self.tr("err.parts.no_instances").to_owned()),
        };
        let can_confirm = error.is_none();
        let ok_label = self.tr("dialog.confirm.ok").to_owned();
        let cancel_label = self.tr("dialog.confirm.cancel").to_owned();
        let reselect_label = self.tr("dialog.assembly_import.reselect").to_owned();

        let mut action = ReimportAction::None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = ReimportAction::Cancel;
        } else if can_confirm && ctx.input(|i| i.key_pressed(Key::Enter)) {
            action = ReimportAction::Confirm;
        }
        egui::Modal::new(egui::Id::unique("parts_reimport_dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(title.as_str()).strong().size(15.0));
            ui.label(RichText::new(body.as_str()).size(12.0));
            if let Some(err) = &error {
                ui.label(
                    RichText::new(err.as_str())
                        .size(12.5)
                        .color(Color32::from_rgb(190, 40, 40)),
                );
            }
            if !proto_rows.is_empty() {
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("parts_reimport_proto_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (proto_id, label) in &proto_rows {
                            ui.radio_value(&mut d.selected_proto, *proto_id, label.as_str());
                        }
                    });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(can_confirm, egui::Button::new(ok_label.as_str()))
                    .clicked()
                {
                    action = ReimportAction::Confirm;
                }
                if error.is_some() && ui.button(reselect_label.as_str()).clicked() {
                    action = ReimportAction::Reselect;
                }
                if ui.button(cancel_label.as_str()).clicked() {
                    action = ReimportAction::Cancel;
                }
            });
        });
        match action {
            ReimportAction::None => self.parts.reimport_dialog = Some(d),
            ReimportAction::Cancel => {
                self.set_ok(self.tr("msg.parts.reimport_cancelled").to_owned());
            }
            ReimportAction::Reselect => {
                self.pick_part_reimport_file(d.part_id.clone());
            }
            ReimportAction::Confirm => {
                if let ReimportPayload::Parsed(asm) = d.payload {
                    // exec 失敗（例如零件已被刪）時錯誤訊息由 exec 顯示；
                    // asm 已被消耗不還原對話框，使用者可重新選檔再試
                    self.exec(Command::ReimportPart {
                        part_id: d.part_id.clone(),
                        data: d.text.clone(),
                        hash: d.hash.clone(),
                        name: d.file.clone(),
                        path: d.path.clone(),
                        proto_id: d.selected_proto,
                        asm,
                    });
                }
            }
        }
    }

    // ---------- 編輯零件幾何 ----------
}
