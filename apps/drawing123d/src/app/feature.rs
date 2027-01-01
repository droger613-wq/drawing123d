//! 布林、草圖與參數化特徵 session 的啟動與提交。

use doc::{SceneNode, mat_to_t};
use drawing123d_engine::direct::WorkerTask;
use crate::feature_ctrl::{FeatureKind, FeatureSession};
use geom::import2d::in_face;
use geom::{BoolOp, Geom, Transform, geom_key};
use glam::{DMat4, DVec3, Vec3};
use session::Command;
use crate::sketch_ctrl::SketchSession;
use viewport::subpick::{frame_from_face, selection_anchor};
use viewport::GRID_SIZE;
use crate::input;
use crate::platform;
#[cfg(target_arch = "wasm32")]
use crate::web;
use super::state::{App, SubSelection};
use super::settings::{bool_op_label};

impl App {
    pub(crate) fn start_boolean(&mut self, op: BoolOp) {
        let ids = self.session.selection.clone();
        let ready = self.session.refuse_locked(&ids);
        match ready.and_then(|()| self.session.doc.make_boolean(op, &ids)) {
            Ok((geom, t, color, _mat)) => {
                let req_id = self.next_req_id;
                self.next_req_id += 1;
                if geom.has_mesh() {
                    if let Geom::Bool { groups, .. } = geom {
                        let wire_groups: Vec<Vec<([f64; 16], Geom)>> = groups
                            .into_iter()
                            .map(|g| g.into_iter().map(|o| (o.m, o.geom)).collect())
                            .collect();
                        self.pending_bools.insert(req_id, (t, color));
                        self.worker.submit(WorkerTask::MeshBoolean {
                            request_id: req_id,
                            op,
                            groups: wire_groups,
                            ids,
                        });
                        self.set_ok(
                            self.tr_args("msg.mesh.running", &[("op", self.tr(bool_op_label(op)))]),
                        );
                    }
                } else {
                    self.worker.submit(WorkerTask::OcctBoolean {
                        request_id: req_id,
                        op,
                        ids,
                        geom,
                        t,
                        color,
                    });
                    self.set_ok(
                        self.tr_args("msg.op.running", &[("op", self.tr(bool_op_label(op)))]),
                    );
                }
            }
            Err(e) => self.set_err(e),
        }
    }


    pub(crate) fn enter_sketch_by_id(&mut self, sketch_id: &str, now_sec: f64) {
        if self.anim.recording() {
            self.set_err(self.tr("err.anim.rec_blocked").to_owned());
            return;
        }
        let Some(world) = self.session.doc.world_of(sketch_id) else {
            return;
        };
        self.feature_session = None;
        self.feature_preview = None;
        self.gizmo.cancel();
        self.sub_sel = None;
        self.session.selection = vec![sketch_id.to_owned()];
        // 已有圖元：預設選取工具（拖端點／拖邊、選線段輸入邊長），
        // 進入訊息也直接講修改方式；空草圖預設矩形工具。
        let has_entities = matches!(
            self.session.doc.find(sketch_id),
            Some(SceneNode::Sketch(sk)) if !sk.entities.is_empty()
        );
        let mut ss = SketchSession::enter(
            sketch_id.to_owned(),
            self.snap.cfg.grid_step_mm,
            has_entities,
        );
        ss.sync_unit(self.unit());
        self.sketch_session = Some(ss);
        let origin = world.transform_point3(DVec3::ZERO).as_vec3();
        let normal = world
            .transform_vector3(DVec3::Z)
            .as_vec3()
            .normalize_or(Vec3::Z);
        self.camera.animate_to_plane(origin, normal, 110.0, now_sec);
        let key = if has_entities {
            "msg.sketch.entered_edit"
        } else {
            "msg.sketch.entered"
        };
        self.set_ok(self.tr(key).to_owned());
    }

    /// 沒有選面時的預設草圖平面：水平面（Z = 0）。
    pub(crate) fn default_sketch_transform() -> Transform {
        Transform {
            p: [GRID_SIZE as f64 * 0.5, GRID_SIZE as f64 * 0.5, 0.0],
            q: [0.0, 0.0, 0.0, 1.0],
            s: [1.0, 1.0, 1.0],
        }
    }

    /// 預設平面的草圖矩陣：水平面（XY）、正面（XZ，法向朝前）、側面（YZ，法向朝右）。
    /// 起點位置和水平面一致，落在網格範圍內。
    pub(crate) fn default_sketch_transform_for(choice: input::SketchPlaneChoice) -> Transform {
        let half = GRID_SIZE as f32 * 0.5;
        let (origin, normal) = match choice {
            input::SketchPlaneChoice::Ground => return Self::default_sketch_transform(),
            input::SketchPlaneChoice::Front => (Vec3::new(half, 0.0, 0.0), Vec3::NEG_Y),
            input::SketchPlaneChoice::Side => (Vec3::new(0.0, half, 0.0), Vec3::X),
        };
        mat_to_t(DMat4::from_cols_array(&frame_from_face(origin, normal)))
    }

    /// 預設平面移到目前樓層的地面。
    pub(crate) fn sketch_plane_on_floor(&self, choice: input::SketchPlaneChoice) -> Transform {
        let mut t = Self::default_sketch_transform_for(choice);
        t.p[2] += f64::from(self.work_z());
        t
    }

    pub(crate) fn start_new_sketch(&mut self, now_sec: f64) {
        let (t, host_id) = match &self.sub_sel {
            Some(SubSelection::Faces {
                solid_id,
                last_planar: true,
                last_point,
                last_normal,
                ..
            }) => {
                let m = DMat4::from_cols_array(&frame_from_face(*last_point, *last_normal));
                (mat_to_t(m), Some(solid_id.clone()))
            }
            _ => (self.sketch_plane_on_floor(input::SketchPlaneChoice::Ground), None),
        };
        self.start_sketch_at(t, host_id, now_sec);
    }

    /// 在指定平面新增草圖並進入。
    pub(crate) fn start_sketch_at(&mut self, t: Transform, host_id: Option<String>, now_sec: f64) {
        self.start_sketch_with(t, host_id, Vec::new(), now_sec);
    }

    /// 同上，但草圖一開始就有圖元（剖面重建）；新增與圖元是同一筆 Undo。
    pub(crate) fn start_sketch_with(
        &mut self,
        t: Transform,
        host_id: Option<String>,
        entities: Vec<geom::SketchEntity>,
        now_sec: f64,
    ) {
        self.exec(Command::AddSketch {
            t,
            host_id,
            name: None,
            entities,
        });
        self.enter_new_sketch(now_sec);
    }

    /// 剛建立並選取的草圖直接進入編輯；建立失敗時不動作。
    pub(crate) fn enter_new_sketch(&mut self, now_sec: f64) {
        if !self.status_err
            && let Some(id) = self.session.selection.first().cloned()
            && matches!(self.session.doc.find(&id), Some(SceneNode::Sketch(_)))
        {
            self.enter_sketch_by_id(&id, now_sec);
        }
    }

    pub(crate) fn start_extrude_action(&mut self) {
        if self.start_extrude_lines() {
            return;
        }
        if let Some(SubSelection::SketchRegion { sketch_id, point }) = self.sub_sel.clone() {
            if let Some(world) = self.session.doc.world_of(&sketch_id) {
                let anchor = world
                    .transform_point3(DVec3::new(point[0], point[1], 0.0))
                    .as_vec3();
                let normal = world
                    .transform_vector3(DVec3::Z)
                    .as_vec3()
                    .normalize_or(Vec3::Z);
                self.sketch_session = None;
                self.feature_session = Some(FeatureSession::new(FeatureKind::ExtrudeSketch {
                    sketch_id,
                    point,
                    anchor_world: anchor,
                    normal_world: normal,
                }));
                self.feature_preview = None;
                return;
            }
        }
        if let Some(SubSelection::Faces {
            solid_id,
            faces,
            last_planar,
            last_point,
            last_normal,
            ..
        }) = &self.sub_sel
        {
            if let Some(&f) = faces.first() {
                if !*last_planar {
                    self.set_err(self.tr("err.pushpull.plane_only").to_owned());
                    return;
                }
                self.sketch_session = None;
                self.feature_session = Some(FeatureSession::new(FeatureKind::FaceExtrude {
                    solid_id: solid_id.clone(),
                    face: f,
                    anchor_world: *last_point,
                    normal_world: *last_normal,
                }));
                self.feature_preview = None;
                return;
            }
        }
        // 若目前選中的是草圖，自動抓取第一個封閉區域
        let sel_sketch = self
            .session
            .selection
            .first()
            .cloned()
            .filter(|id| matches!(self.session.doc.find(id), Some(SceneNode::Sketch(_))));
        if let Some(sk_id) = sel_sketch
            && let Some(SceneNode::Sketch(sk)) = self.session.doc.find(&sk_id)
            && let Some(point) = self
                .sketch_regions
                .get(&sk.region_sig())
                .and_then(|regs| {
                    regs.iter().find(|r| {
                        sk.face_contours
                            .as_ref()
                            .is_none_or(|c| in_face(c, r.point))
                    })
                })
                .map(|r| r.point)
                // 「2D 面」整組拉伸，不需要挑區域
                .or_else(|| {
                    sk.face_contours
                        .as_ref()
                        .and_then(|c| c.first()?.first().copied())
                })
            && let Some(world) = self.session.doc.world_of(&sk_id)
        {
            let anchor = world
                .transform_point3(DVec3::new(point[0], point[1], 0.0))
                .as_vec3();
            let normal = world
                .transform_vector3(DVec3::Z)
                .as_vec3()
                .normalize_or(Vec3::Z);
            self.sketch_session = None;
            self.feature_session = Some(FeatureSession::new(FeatureKind::ExtrudeSketch {
                sketch_id: sk_id,
                point,
                anchor_world: anchor,
                normal_world: normal,
            }));
            self.feature_preview = None;
            return;
        }
        self.set_err(self.tr("err.extrude.need_target").to_owned());
    }

    pub(crate) fn start_revolve_action(&mut self) {
        let mut target: Option<(String, [f64; 2])> = None;
        if let Some(SubSelection::SketchRegion { sketch_id, point }) = &self.sub_sel {
            target = Some((sketch_id.clone(), *point));
        } else if let Some(sk_id) = self.session.selection.first().cloned()
            && let Some(SceneNode::Sketch(sk)) = self.session.doc.find(&sk_id)
            && let Some(regs) = self.sketch_regions.get(&sk.region_sig())
            && let Some(r0) = regs.first()
        {
            target = Some((sk_id, r0.point));
        }
        let Some((sketch_id, point)) = target else {
            self.set_err(self.tr("err.revolve.need_region").to_owned());
            return;
        };
        let Some(sketch_world) = self.session.doc.world_of(&sketch_id) else {
            return;
        };
        // 預設草圖 Y 軸；之後可在場景中點直線改用自訂軸
        self.sketch_session = None;
        self.feature_session = Some(FeatureSession::new(FeatureKind::RevolveSketch {
            sketch_id,
            point,
            sketch_world,
            custom_axis: None,
        }));
        self.feature_preview = None;
    }

    pub(crate) fn start_edge_feature(&mut self, is_chamfer: bool) {
        let Some(SubSelection::Edges {
            solid_id, edges, ..
        }) = self.sub_sel.clone()
        else {
            self.set_err(
                self.tr(if is_chamfer {
                    "err.chamfer.need_edges"
                } else {
                    "err.fillet.need_edges"
                })
                .to_owned(),
            );
            return;
        };
        if edges.is_empty() {
            self.set_err(self.tr("err.edge_feature.need_solid_edges").to_owned());
            return;
        }
        if !self.check_feature_target(&solid_id) {
            return;
        }
        let anchor_world = self.sub_anchor_world(&solid_id, &[], &edges);
        self.sketch_session = None;
        self.feature_session = Some(FeatureSession::new(if is_chamfer {
            FeatureKind::Chamfer {
                solid_id,
                edges,
                anchor_world,
            }
        } else {
            FeatureKind::Fillet {
                solid_id,
                edges,
                anchor_world,
            }
        }));
        self.feature_preview = None;
    }

    /// 目標是否為可直接套用 B-rep 特徵的一般實體；組裝／零件庫 Instance
    /// 的幾何是共用定義，不能在單一 Instance 上直接改，明確提示走零件庫編輯。
    pub(crate) fn check_feature_target(&mut self, solid_id: &str) -> bool {
        if matches!(self.session.doc.find(solid_id), Some(SceneNode::Solid(_))) {
            return true;
        }
        self.set_err(self.tr("err.edgetweak.instance").to_owned());
        false
    }

    pub(crate) fn start_edge_tweak(&mut self) {
        // 邊選取：只傳邊編號，核心會移動這些邊的全部端點；
        // 端點選取：傳該頂點（換算回實體局部座標，核心以局部座標比對頂點）。
        // ΔX/ΔY/ΔZ 是世界座標位移，FeatureKind 帶 world 矩陣供換算回局部。
        let sub_sel = self.sub_sel.clone();
        let (solid_id, edges, points, anchor_world) = match &sub_sel {
            Some(SubSelection::Edges {
                solid_id, edges, ..
            }) if !edges.is_empty() => {
                let anchor_world = self.sub_anchor_world(solid_id, &[], edges);
                (solid_id.clone(), edges.clone(), Vec::new(), anchor_world)
            }
            Some(SubSelection::Vertex {
                solid_id, point, ..
            }) => {
                let Some(world) = self.session.doc.world_of(solid_id) else {
                    self.set_err(self.tr("err.edgetweak.need_edges").to_owned());
                    return;
                };
                let local = world.inverse().transform_point3(DVec3::new(
                    point.x as f64,
                    point.y as f64,
                    point.z as f64,
                ));
                (solid_id.clone(), Vec::new(), vec![local.to_array()], *point)
            }
            _ => {
                self.set_err(self.tr("err.edgetweak.need_edges").to_owned());
                return;
            }
        };
        if !self.check_feature_target(&solid_id) {
            return;
        }
        let world = self
            .session
            .doc
            .world_of(&solid_id)
            .unwrap_or(DMat4::IDENTITY);
        self.sketch_session = None;
        self.feature_session = Some(FeatureSession::new(FeatureKind::EdgeTweak {
            solid_id,
            edges,
            points,
            anchor_world,
            world,
        }));
        self.feature_preview = None;
    }

    pub(crate) fn start_shell(&mut self) {
        if let Some(SubSelection::Faces {
            solid_id,
            faces,
            last_point,
            last_normal,
            ..
        }) = &self.sub_sel
        {
            self.sketch_session = None;
            self.feature_session = Some(FeatureSession::new(FeatureKind::Shell {
                solid_id: solid_id.clone(),
                faces: faces.clone(),
                anchor_world: *last_point,
                normal_world: *last_normal,
            }));
            self.feature_preview = None;
            return;
        }
        if self.session.selection.len() == 1
            && let Some(SceneNode::Solid(sol)) = self.session.doc.get(&self.session.selection[0])
        {
            let center = self.selection_center();
            self.sketch_session = None;
            self.feature_session = Some(FeatureSession::new(FeatureKind::Shell {
                solid_id: sol.id.clone(),
                faces: Vec::new(),
                anchor_world: center,
                normal_world: Vec3::Z,
            }));
            self.feature_preview = None;
            return;
        }
        self.set_err(self.tr("err.shell.need_target").to_owned());
    }

    /// 載入使用者字型檔（.ttf／.otf／.ttc）：桌面 rfd 選檔、WASM web picker，
    /// 內容只存記憶體加入字型清單，不寫入 .d123。
    pub(crate) fn load_text_font(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    self.tr("dialog.filter.font").to_owned(),
                    &["ttf", "otf", "ttc"],
                )
                .pick_file()
            else {
                return;
            };
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("font.ttf")
                .to_owned();
            match std::fs::read(&path) {
                Ok(bytes) => self.apply_loaded_font(name, bytes),
                Err(e) => {
                    let msg =
                        self.tr_args("err.feature.font_load_failed", &[("e", &e.to_string())]);
                    self.set_err(msg);
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.last_ctx.clone() {
            let filter = self.tr("dialog.filter.font").to_owned();
            web::pick_file(ctx, filter, vec!["ttf", "otf", "ttc"], |name, bytes| {
                web::WebAction::LoadFont { name, bytes }
            });
        }
    }

    /// 驗證並加入載入的字型，選為目前文字字型並強制重算預覽
    /// （同檔名更新時索引不變，簽名相同也要重算）。
    pub(crate) fn apply_loaded_font(&mut self, name: String, bytes: Vec<u8>) {
        if !geom::text::font_parseable(&bytes) {
            self.set_err(self.tr("err.feature.font_invalid").to_owned());
            return;
        }
        let idx = platform::add_uploaded_font(name.clone(), bytes);
        if let Some(fs) = &mut self.feature_session
            && matches!(fs.kind, FeatureKind::TextExtrude { .. })
        {
            fs.text_font = idx;
            fs.preview_sig = String::new();
        }
        self.set_ok(self.tr_args("msg.feature.font_loaded", &[("name", &name)]));
    }

    pub(crate) fn sub_anchor_world(&self, solid_id: &str, faces: &[u32], edges: &[u32]) -> Vec3 {
        if let Some(SceneNode::Solid(sol)) = self.session.doc.find(solid_id)
            && let Some(dm) = self.meshes.get(&geom_key(&sol.geom))
            && let Some(world) = self.session.doc.world_of(solid_id)
            && let Some((p, _)) = selection_anchor(dm, world.as_mat4(), faces, edges)
        {
            return p;
        }
        self.selection_center()
    }

    /// 特徵 session 提交：預覽期間不改文件，確認才送一筆 Command，
    /// 這樣 Undo 一次就能整段退回。
    pub(crate) fn commit_feature_session(&mut self) {
        self.find_cut_through();
        let Some(fs) = self.feature_session.as_mut() else {
            return;
        };
        let cmd = match fs.build_command(&self.i18n) {
            Ok(c) => c,
            Err(e) => {
                fs.err_msg = Some(e);
                return;
            }
        };
        let geoms = match self.session.preview_geoms_for(&cmd) {
            Ok(g) => g,
            Err(e) => {
                fs.err_msg = Some(e);
                return;
            }
        };
        let req_id = self.next_req_id;
        self.next_req_id += 1;
        fs.verify_req_id = Some(req_id);
        fs.err_msg = None;
        self.pending_verify = Some((req_id, cmd));
        self.worker.submit(WorkerTask::VerifyGeoms {
            request_id: req_id,
            geoms,
        });
        self.set_ok(self.tr("msg.feature.applying").to_owned());
    }

}
