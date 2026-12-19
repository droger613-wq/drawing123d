//! 網格/區域確保、worker 結果回收與選取幾何輔助。

use doc::{Doc, SceneNode, mat_to_t, t_to_mat};
use drawing123d_engine::direct::{KernelWorker, WorkerDone, WorkerTask};
use eframe::egui;
use geom::{
    BBox, BoolOp, DisplayMesh, ExportItem, Geom, LengthUnit, MaterialSpec, SketchEntity,
    SketchRegion, Transform, WeldedMesh, encode_mesh_b64, export_pairs, geom_key, hash_bytes,
    hash_text, sketch_entities_sig,
};
use glam::{DMat4, DVec3, Vec3};
use session::{Command, Session};
use std::collections::{HashMap, HashSet};
use crate::core_msg;
#[cfg(target_arch = "wasm32")]
use crate::web;
use super::state::{App};
use super::settings::{bool_op_label};

impl App {
    pub(crate) fn ensure_sketch_regions(&mut self) {
        let missing: Vec<(String, Vec<SketchEntity>)> = self
            .session
            .doc
            .sketches(false)
            .into_iter()
            .filter(|sk| !sk.node.entities.is_empty())
            .filter_map(|sk| {
                let sig = sketch_entities_sig(&sk.node.entities);
                if !self.sketch_regions.contains_key(&sig)
                    && self.requested_regions.insert(sig.clone())
                {
                    Some((sig, sk.node.entities.clone()))
                } else {
                    None
                }
            })
            .collect();
        for (sig, entities) in missing {
            self.worker
                .submit(WorkerTask::SketchRegions { sig, entities });
        }
    }

    pub(crate) fn sync_feature_preview(&mut self) {
        let Some(fs) = self.feature_session.as_mut() else {
            self.feature_preview = None;
            return;
        };
        let sig = fs.preview_signature();
        if fs.preview_sig == sig {
            return;
        }
        // 上一個預覽還在 worker 算：先不送新的（拖拉每幀送一支布林
        // 預覽會在佇列裡堆積、永遠追不上最新距離）。sig 不更新，
        // 結果回來後下一幀自然送出最新參數。
        if fs.preview_req_id.is_some() {
            return;
        }
        fs.preview_sig = sig;
        fs.err_msg = None;
        match fs.preview_request_geom(&self.session, &self.i18n) {
            Ok((geom, world)) => {
                let req_id = self.next_req_id;
                self.next_req_id += 1;
                fs.preview_req_id = Some(req_id);
                self.pending_preview_world = world;
                self.worker.submit(WorkerTask::FeaturePreview {
                    request_id: req_id,
                    geom,
                });
            }
            Err(e) => {
                fs.err_msg = Some(e);
                self.feature_preview = None;
            }
        }
    }

    /// 顯示／拾取用的網格 key：目前幾何的網格還沒算好時退回該實體
    /// 上一次的網格（見 `last_mesh_key`），都沒有才回目前 key。
    pub(crate) fn display_mesh_key(&self, flat_id: &str, geom: &Geom) -> String {
        let k = geom_key(geom);
        if self.meshes.contains_key(&k) {
            return k;
        }
        match self.last_mesh_key.get(flat_id) {
            Some(prev) if self.meshes.contains_key(prev) => prev.clone(),
            _ => k,
        }
    }

    pub(crate) fn ensure_meshes(&mut self) {
        let mut missing: Vec<(String, Geom)> = Vec::new();
        for flat in self.session.doc.flatten(false) {
            let k = geom_key(&flat.geom);
            if self.meshes.contains_key(&k) {
                self.last_mesh_key.insert(flat.id.to_owned(), k);
            } else if self.requested_meshes.insert(k.clone()) {
                missing.push((k, flat.geom.clone().into_owned()));
            }
        }
        for (key, geom) in missing {
            self.worker.submit(WorkerTask::Mesh { key, geom });
        }
    }

    /// worker 結果回收的單一入口：幾何計算在背景執行緒，
    /// 結果依請求 id 配對套用，過期結果丟棄，避免舊網格蓋掉新狀態。
    pub(crate) fn poll_worker(&mut self, ctx: &egui::Context) {
        while let Some(done) = self.worker.try_recv() {
            match done {
                WorkerDone::Mesh { .. } | WorkerDone::OcctBoolean { .. } => {
                    self.worker_done_mesh(done)
                }
                WorkerDone::MeshBoolean { .. } => self.worker_done_mesh_boolean(done),
                WorkerDone::ImportStep { .. } => self.worker_done_import_step(done),
                WorkerDone::Import123dx { .. } => self.worker_done_import_123dx(done),
                WorkerDone::ExportFinished { .. } => self.worker_done_export(ctx, done),
                #[cfg(target_arch = "wasm32")]
                WorkerDone::ExportBytes { .. } => self.worker_done_export(ctx, done),
                WorkerDone::SolidPartStep { .. } => self.worker_done_export(ctx, done),
                WorkerDone::SketchRegions { .. } | WorkerDone::FeaturePreview { .. } => {
                    self.worker_done_preview(done)
                }
                WorkerDone::VerifiedGeoms { .. } => self.worker_done_verified(done),
                WorkerDone::ProjectFace { .. } => self.worker_done_project(done),
            }
        }

        if self.pending_fit {
            let solids = self.session.doc.flatten(false);
            let all_ready = !solids.is_empty()
                && solids
                    .iter()
                    .all(|s| self.meshes.contains_key(&geom_key(&s.geom)));
            if all_ready {
                self.pending_fit = false;
                self.fit_all(ctx.input(|i| i.time));
            }
        }

        if self.worker.is_busy() {
            ctx.request_repaint();
        }
    }

    // worker 結果依類別分組回收；每組只收自己那幾種 variant，
    // 分派順序與原本 match arm 順序相同，過期結果仍在各 arm 內丟棄。
    fn worker_done_mesh(&mut self, done: WorkerDone) {
        match done {
            WorkerDone::Mesh { key, result } => {
                self.requested_meshes.remove(&key);
                match result {
                    Ok(out) => {
                        self.meshes.insert(key, out.mesh);
                    }
                    Err(e) => {
                        self.set_err(self.tr_args("err.mesh.failed", &[("e", &e.to_string())]))
                    }
                }
            }
            WorkerDone::OcctBoolean {
                request_id: _,
                op,
                ids,
                geom,
                t,
                color,
                result,
            } => match result {
                // 嚴格布林（0.37.0）：結果非實體／有壞面／空體積就回滾不提交。
                Ok(out) if out.solids == 0 || out.bad_faces > 0 || out.mesh.volume.abs() <= 1e-9 => {
                    self.set_err(self.tr("err.boolean.strict_rollback").to_owned());
                }
                Ok(out) => {
                    let k = geom_key(&geom);
                    self.meshes.insert(k, out.mesh);
                    self.exec(Command::CommitBooleanMesh {
                        op,
                        ids,
                        t,
                        geom,
                        color,
                    });
                }
                Err(e) => self.set_err(self.tr_args(
                    "err.op.failed",
                    &[("op", self.tr(bool_op_label(op))), ("e", &e.to_string())],
                )),
            },
            _ => unreachable!("worker_done_mesh 只收對應 worker 結果"),
        }
    }

    fn worker_done_mesh_boolean(&mut self, done: WorkerDone) {
        match done {
            WorkerDone::MeshBoolean {
                request_id,
                op,
                ids,
                result,
            } => {
                let meta = self.pending_bools.remove(&request_id);
                match result {
                    Ok(res) if !res.volume.is_finite() || res.volume <= 1e-9 => {
                        self.set_err(self.tr("err.boolean.strict_rollback").to_owned());
                    }
                    Ok(res) => {
                        let (t, color) =
                            meta.unwrap_or((Transform::default(), "#5897d6".into()));
                        let data = encode_mesh_b64(&WeldedMesh {
                            positions: res.positions,
                            indices: res.indices,
                        });
                        let hash = hash_text(&data);
                        let geom = Geom::Mesh {
                            data,
                            hash,
                            name: Some(op.display_name().into()),
                            uv: None,
                        };
                        self.exec(Command::CommitBooleanMesh {
                            op,
                            ids,
                            t,
                            geom,
                            color,
                        });
                    }
                    Err(e) => self.set_err(self.tr_args(
                        "err.mesh.op_failed",
                        &[("op", self.tr(bool_op_label(op))), ("e", &e.to_string())],
                    )),
                }
            }
            _ => unreachable!("worker_done_mesh_boolean 只收對應 worker 結果"),
        }
    }

    fn worker_done_import_step(&mut self, done: WorkerDone) {
        match done {
            WorkerDone::ImportStep {
                name,
                text,
                hash,
                result,
            } => {
                self.step_parsing = false;
                // 組裝匯入（pending 有值）先預覽/比對，不直接 exec；一般匯入維持舊行為
                if self.assembly.pending.is_some() {
                    self.assembly_import_done(name, text, hash, result);
                    return;
                }
                match result {
                    Ok(asm) => {
                        if asm.instances.len() > 1 {
                            self.exec(Command::ImportStepAssembly {
                                data: text,
                                hash,
                                name,
                                asm,
                            });
                        } else {
                            let color = asm.instances.first().and_then(|i| i.color.clone());
                            self.exec(Command::ImportStepSingle {
                                data: text,
                                hash,
                                name,
                                color,
                            });
                        }
                        self.pending_fit = true;
                    }
                    Err(e) => self.set_err(e),
                }
            }
            _ => unreachable!("worker_done_import_step 只收對應 worker 結果"),
        }
    }

    fn worker_done_import_123dx(&mut self, done: WorkerDone) {
        match done {
            WorkerDone::Import123dx { file, result } => match result {
                Ok(imp) => {
                    for (k, dm) in imp.meshes {
                        self.meshes.insert(k, dm);
                    }
                    match self.session.execute(Command::Import123dx {
                        file,
                        parts: imp.parts,
                    }) {
                        Ok(msg) => {
                            // 先翻譯再接後面的提示：接完才翻的話整句對不到表
                            let mut msg = core_msg::localize_all(&self.i18n, &msg);
                            self.doc_rev = self.doc_rev.wrapping_add(1);
                            self.gizmo.prompt = None;
                            self.pending_fit = true;
                            if imp.bad_faces > 0 {
                                msg.push_str(&self.tr_args(
                                    "msg.mesh.holes_warning",
                                    &[("count", &imp.bad_faces.to_string())],
                                ));
                            }
                            if !imp.skipped.is_empty() {
                                let sep = self.tr("msg.list_sep");
                                let skipped: Vec<String> = imp
                                    .skipped
                                    .iter()
                                    .map(|s| core_msg::localize_all(&self.i18n, s))
                                    .collect();
                                msg.push_str(&self.tr_args(
                                    "msg.import.skipped",
                                    &[("items", &skipped.join(sep))],
                                ));
                            }
                            if imp.bad_faces > 0 || !imp.skipped.is_empty() {
                                self.set_err(msg);
                            } else {
                                self.set_ok(msg);
                            }
                        }
                        Err(e) => {
                            self.inspector.force_resync();
                            self.set_err(
                                self.tr_args("err.import.failed", &[("e", &e.to_string())]),
                            );
                        }
                    }
                }
                Err(e) => {
                    self.set_err(self.tr_args("err.import.failed", &[("e", &e.to_string())]))
                }
            },
            _ => unreachable!("worker_done_import_123dx 只收對應 worker 結果"),
        }
    }

    fn worker_done_export(&mut self, ctx: &egui::Context, done: WorkerDone) {
        match done {
            WorkerDone::ExportFinished { message } => match message {
                Ok(m) => self.set_ok(m),
                Err(e) => self.set_err(e),
            },
            #[cfg(target_arch = "wasm32")]
            WorkerDone::ExportBytes {
                filename,
                bytes,
                message,
            } => {
                // 先開儲存視窗命名（不支援的瀏覽器跳命名對話框），
                // 完成後經 WebAction::SaveFinished 顯示訊息
                web::save_bytes(ctx.clone(), filename, bytes, false, Some(message));
            }
            WorkerDone::SolidPartStep { request_id, result } => {
                self.solid_part_step_done(request_id, result);
            }
            _ => unreachable!("worker_done_export 只收對應 worker 結果"),
        }
    }

    fn worker_done_preview(&mut self, done: WorkerDone) {
        match done {
            WorkerDone::SketchRegions { sig, result } => {
                self.requested_regions.remove(&sig);
                match result {
                    Ok(regs) => {
                        self.sketch_regions.insert(sig, regs);
                    }
                    Err(e) => {
                        self.sketch_regions.insert(sig, Vec::new());
                        self.set_err(
                            self.tr_args("err.sketch.region_failed", &[("e", &e.to_string())]),
                        );
                    }
                }
            }
            WorkerDone::FeaturePreview {
                request_id,
                geom: _,
                result,
            } => {
                if let Some(fs) = &mut self.feature_session
                    && fs.preview_req_id == Some(request_id)
                {
                    fs.preview_req_id = None;
                    let world = self.pending_preview_world;
                    match result {
                        Ok(out) => {
                            let pkey = format!("__preview_{request_id}");
                            self.meshes.insert(pkey.clone(), out.mesh.clone());
                            self.feature_preview = Some((pkey, out.mesh, world));
                            fs.err_msg = None;
                        }
                        Err(e) => {
                            fs.err_msg = Some(e);
                            self.feature_preview = None;
                        }
                    }
                }
            }
            _ => unreachable!("worker_done_preview 只收對應 worker 結果"),
        }
    }

    fn worker_done_verified(&mut self, done: WorkerDone) {
        match done {
            WorkerDone::VerifiedGeoms { request_id, result } => {
                if let Some((pid, cmd)) = self.pending_verify.take() {
                    if pid == request_id {
                        if let Some(fs) = &mut self.feature_session {
                            fs.verify_req_id = None;
                        }
                        match result {
                            Ok(pairs) => {
                                for (k, dm) in pairs {
                                    self.meshes.insert(k, dm);
                                }
                                self.feature_session = None;
                                self.feature_preview = None;
                                self.sub_sel = None;
                                self.exec(cmd);
                                // 編輯控制點若套用失敗，畫面要回到文件裡的曲面
                                if self.status_err {
                                    self.nurbs_edit_reload();
                                }
                            }
                            Err(e) => {
                                if let Some(fs) = &mut self.feature_session {
                                    fs.err_msg = Some(e.clone());
                                }
                                self.set_err(self.tr_args(
                                    "err.feature.verify_failed",
                                    &[("e", &e.to_string())],
                                ));
                                // 驗證失敗時，編輯中的曲面要回到文件裡的版本
                                self.nurbs_edit_reload();
                            }
                        }
                    } else {
                        self.pending_verify = Some((pid, cmd));
                    }
                }
            }
            _ => unreachable!("worker_done_verified 只收對應 worker 結果"),
        }
    }

    fn worker_done_project(&mut self, done: WorkerDone) {
        match done {
            WorkerDone::ProjectFace { sketch_id, result } => match result {
                Ok(proj_ents) => {
                    if proj_ents.is_empty() {
                        self.set_err(self.tr("err.project.no_edges").to_owned());
                    } else if let Some(SceneNode::Sketch(sk)) =
                        self.session.doc.find(&sketch_id)
                    {
                        let mut next = sk.entities.clone();
                        let existing: HashSet<String> = next
                            .iter()
                            .map(|e| geom::sketch::entity_id(e).to_owned())
                            .collect();
                        let mut seq = next.len() as u64 + 100;
                        let mut added = 0usize;
                        for mut pe in proj_ents {
                            while existing.contains(geom::sketch::entity_id(&pe)) {
                                seq += 1;
                                let nid = format!("proj_{seq}");
                                match &mut pe {
                                    SketchEntity::Line { id, .. }
                                    | SketchEntity::Circle { id, .. }
                                    | SketchEntity::Arc { id, .. }
                                    | SketchEntity::Ellipse { id, .. }
                                    | SketchEntity::Spline { id, .. } => *id = nid,
                                }
                            }
                            next.push(pe);
                            added += 1;
                        }
                        self.exec(Command::SetSketchEntities {
                            id: sketch_id,
                            entities: next,
                        });
                        self.set_ok(
                            self.tr_args("msg.project.done", &[("count", &added.to_string())]),
                        );
                    }
                }
                Err(e) => {
                    self.set_err(self.tr_args("err.project.failed", &[("e", &e.to_string())]))
                }
            },
            _ => unreachable!("worker_done_project 只收對應 worker 結果"),
        }
    }

    pub(crate) fn bbox_for_ids(&self, only_ids: Option<&[String]>) -> Option<BBox> {
        let mut has_any = false;
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for flat in crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, self.explode_percent())
        {
            if let Some(filter) = only_ids
                && !filter.iter().any(|id| id == flat.top_id || id == flat.id)
            {
                continue;
            }
            let k = geom_key(&flat.geom);
            if let Some(dm) = self.meshes.get(&k) {
                has_any = true;
                let cols = flat.world.to_cols_array_2d();
                let mut axis_aligned = true;
                for c in 0..3 {
                    let mut nz = 0;
                    for r in 0..3 {
                        if cols[c][r].abs() > 1e-7 {
                            nz += 1;
                        }
                    }
                    if nz != 1 {
                        axis_aligned = false;
                        break;
                    }
                }
                if axis_aligned {
                    let pts = [
                        glam::DVec3::new(dm.bbox.min[0], dm.bbox.min[1], dm.bbox.min[2]),
                        glam::DVec3::new(dm.bbox.max[0], dm.bbox.min[1], dm.bbox.min[2]),
                        glam::DVec3::new(dm.bbox.min[0], dm.bbox.max[1], dm.bbox.min[2]),
                        glam::DVec3::new(dm.bbox.max[0], dm.bbox.max[1], dm.bbox.min[2]),
                        glam::DVec3::new(dm.bbox.min[0], dm.bbox.min[1], dm.bbox.max[2]),
                        glam::DVec3::new(dm.bbox.max[0], dm.bbox.min[1], dm.bbox.max[2]),
                        glam::DVec3::new(dm.bbox.min[0], dm.bbox.max[1], dm.bbox.max[2]),
                        glam::DVec3::new(dm.bbox.max[0], dm.bbox.max[1], dm.bbox.max[2]),
                    ];
                    for p in pts {
                        let wp = flat.world.transform_point3(p);
                        min[0] = min[0].min(wp.x);
                        min[1] = min[1].min(wp.y);
                        min[2] = min[2].min(wp.z);
                        max[0] = max[0].max(wp.x);
                        max[1] = max[1].max(wp.y);
                        max[2] = max[2].max(wp.z);
                    }
                } else {
                    for p in dm.positions.chunks_exact(3) {
                        let wp = flat.world.transform_point3(DVec3::new(
                            p[0] as f64,
                            p[1] as f64,
                            p[2] as f64,
                        ));
                        min[0] = min[0].min(wp.x);
                        min[1] = min[1].min(wp.y);
                        min[2] = min[2].min(wp.z);
                        max[0] = max[0].max(wp.x);
                        max[1] = max[1].max(wp.y);
                        max[2] = max[2].max(wp.z);
                    }
                }
            }
        }
        has_any.then_some(BBox { min, max })
    }

    pub(crate) fn selection_volume(&self, ids: &[String]) -> Option<f64> {
        if ids.is_empty() {
            return None;
        }
        let mut vol = 0.0;
        let mut any = false;
        for flat in self.session.doc.flatten(false) {
            if !ids.iter().any(|id| id == flat.top_id || id == flat.id) {
                continue;
            }
            if let Some(dm) = self.meshes.get(&geom_key(&flat.geom)) {
                let det = flat.world.determinant().abs();
                vol += dm.volume * det;
                any = true;
            }
        }
        any.then_some(vol)
    }

    /// Gizmo 的中心：使用者拖中心球指定過就用那個點，否則是選取物體的外框中心。
    pub(crate) fn gizmo_base_center(&self) -> glam::Vec3 {
        match self
            .gizmo
            .custom_pivot_for(&self.session.selection, self.doc_rev)
        {
            Some(p) => p.as_vec3(),
            None => self.selection_center(),
        }
    }

    /// 選取物體的外框中心（和使用者指定的 Gizmo 中心無關）。
    pub(crate) fn selection_center(&self) -> glam::Vec3 {
        // 錄製動畫時在組裝裡選了單一零件：Gizmo 放在那個零件中心
        let inst = self.anim_rec_instance().map(|(_, iid)| vec![iid]);
        let ids = inst.as_deref().unwrap_or(&self.session.selection);
        if let Some(b) = self.bbox_for_ids(Some(ids)) {
            glam::Vec3::new(
                ((b.min[0] + b.max[0]) * 0.5) as f32,
                ((b.min[1] + b.max[1]) * 0.5) as f32,
                ((b.min[2] + b.max[2]) * 0.5) as f32,
            )
        } else if let Some(id) = self.session.selection.first()
            && let Some(n) = self.session.doc.get(id)
        {
            let p = n.transform().p;
            glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
        } else {
            glam::Vec3::ZERO
        }
    }

    pub(crate) fn fit_all(&mut self, now_sec: f64) {
        let target_box = if !self.session.selection.is_empty() {
            self.bbox_for_ids(Some(&self.session.selection))
        } else {
            None
        }
        .or_else(|| self.bbox_for_ids(None));

        if let Some(bbox) = target_box {
            self.camera
                .animate_fit_bbox(&bbox, self.last_vp_aspect, now_sec);
        } else {
            self.camera.animate_home(now_sec);
        }
    }

    /// 視角移向單一實體（管理樹點選定位用）：`flat_id` 是 flatten 的
    /// `FlatSolid::id`（一般實體／零件節點 id，或組裝實例 id），
    /// `bbox_for_ids` 以 flat.id 篩選，所以組裝實例也能只框住那一顆，
    /// 不必框住整個組裝。網格還沒算好（bbox 為 None）回 `false`，
    /// 呼叫端維持選取並以狀態列提示，不亂動視角。
    pub(crate) fn focus_on_flat(&mut self, flat_id: &str, now_sec: f64) -> bool {
        let ids = [flat_id.to_owned()];
        match self.bbox_for_ids(Some(&ids)) {
            Some(bbox) => {
                self.camera
                    .animate_fit_bbox(&bbox, self.last_vp_aspect, now_sec);
                true
            }
            None => false,
        }
    }

}
