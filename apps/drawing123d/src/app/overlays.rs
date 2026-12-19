//! 視口覆蓋層組裝、物件樹、點選與材質貼圖套用。

use doc::{Doc, SceneNode, mat_to_t, t_to_mat};
use eframe::egui;
use crate::feature_ctrl::{FeatureKind, FeaturePanelAction, FeatureSession, RevolveAxisMode};
use geom::import2d::in_face;
use geom::sketch::{sample_entity, sorted_unique_u32, tangent_edge_chain, tangent_face_chain};
use geom::{
    BBox, BoolOp, DisplayMesh, ExportItem, Geom, LengthUnit, MaterialSpec, SketchEntity,
    SketchRegion, Transform, WeldedMesh, encode_mesh_b64, export_pairs, geom_key, hash_bytes,
    hash_text, sketch_entities_sig,
};
use glam::{DMat4, DVec3, Vec3};
use session::{Command, Session};
use crate::sketch_ctrl::{
    SketchClickAction, SketchSession, SketchTool, SketchUiAction, constraint_badges,
};
use viewport::subpick::{
    SketchPickKind, SketchPickTarget, SolidPickTarget, edge_world_ends, edge_world_segments,
    face_triangle_positions, frame_from_face, pick_edge, pick_scene_solid, pick_sketch,
    pick_vertex, selection_anchor,
};
use viewport_egui::{
    DimOverlay, FaceHighlight, PointMarker, SketchFillOverlay, ThickLineSegment, ViewportEvent,
    ViewportParams, init_gpu_viewport, show_viewport,
};
use crate::panels;
use crate::sketch_dim;
use super::state::{App, PickFilter, SubSelection, HoverSub};

impl App {
    /// 覆蓋層只組裝繪製資料、不改狀態；選取/懸停的視覺回饋集中在這裡，
    /// 入口可達性由情境列與工具列負責，不要在這裡藏功能。
    pub(crate) fn build_overlays(
        &self,
        vp_h: f32,
    ) -> (
        Vec<FaceHighlight>,
        Vec<SketchFillOverlay>,
        Vec<ThickLineSegment>,
        Vec<PointMarker>,
        Vec<DimOverlay>,
    ) {
        let mut face_highlights = Vec::new();
        let mut sketch_fills = Vec::new();
        let mut thick_lines = Vec::new();
        let mut point_markers = Vec::new();
        let mut dim_overlays = Vec::new();
        self.overlay_face_highlights(&mut face_highlights);
        self.overlay_edge_vertex(&mut thick_lines, &mut point_markers);
        self.overlay_sketches(&mut sketch_fills, &mut thick_lines, &mut point_markers);
        self.overlay_sketch_preview(&mut thick_lines, &mut point_markers, &mut dim_overlays);
        self.overlay_feature_axis(vp_h, &mut thick_lines, &mut dim_overlays);

        self.section_overlay(&mut sketch_fills, &mut thick_lines);
        self.place_face_overlays(&mut sketch_fills, &mut thick_lines, &mut point_markers);
        self.annotation_overlays(&mut thick_lines, &mut point_markers);
        self.arrange_overlays(
            vp_h,
            &mut face_highlights,
            &mut sketch_fills,
            &mut thick_lines,
            &mut point_markers,
        );

        (
            face_highlights,
            sketch_fills,
            thick_lines,
            point_markers,
            dim_overlays,
        )
    }

    fn overlay_face_highlights(&self, face_highlights: &mut Vec<FaceHighlight>) {
        // 1. 選中／懸停面的高亮三角面
        let mut push_face_hi = |solid_id: &str, faces: &[u32], color: [f32; 4]| {
            if let Some(SceneNode::Solid(sol)) = self.session.doc.find(solid_id)
                && let Some(dm) = self.meshes.get(&geom_key(&sol.geom))
                && let Some(world) = self.session.doc.world_of(solid_id)
            {
                let tris = face_triangle_positions(dm, faces, world.as_mat4());
                if !tris.is_empty() {
                    face_highlights.push(FaceHighlight { tris, color });
                }
            }
        };
        if let Some(HoverSub::Face { solid_id, face }) = &self.hover_sub {
            push_face_hi(solid_id, &[*face], [0.22, 0.65, 1.0, 0.24]);
        }
        if let Some(SubSelection::Faces {
            solid_id, faces, ..
        }) = &self.sub_sel
        {
            push_face_hi(solid_id, faces, [0.10, 0.50, 0.98, 0.36]);
        }
    }

    fn overlay_edge_vertex(
        &self,
        thick_lines: &mut Vec<ThickLineSegment>,
        point_markers: &mut Vec<PointMarker>,
    ) {
        // 2. 選中／懸停邊線與端點
        let mut push_edge_hi =
            |solid_id: &str, edges: &[u32], color: [f32; 4], width_px: f32, depth_test: bool| {
                if let Some(SceneNode::Solid(sol)) = self.session.doc.find(solid_id)
                    && let Some(dm) = self.meshes.get(&geom_key(&sol.geom))
                    && let Some(world) = self.session.doc.world_of(solid_id)
                {
                    let m = world.as_mat4();
                    for &ei in edges {
                        for (a, b) in edge_world_segments(dm, ei, m) {
                            thick_lines.push(ThickLineSegment {
                                a,
                                b,
                                color,
                                width_px,
                                depth_test,
                            });
                        }
                    }
                }
            };
        if let Some(HoverSub::Edge { solid_id, edge }) = &self.hover_sub {
            push_edge_hi(solid_id, &[*edge], [1.0, 0.56, 0.08, 0.95], 3.4, true);
        }
        if let Some(SubSelection::Edges {
            solid_id, edges, ..
        }) = &self.sub_sel
        {
            push_edge_hi(solid_id, edges, [0.05, 0.45, 0.98, 0.98], 4.0, false);
        }
        point_markers.extend(self.face_snap_marker());
        if let Some(HoverSub::Vertex { point }) = &self.hover_sub {
            point_markers.push(PointMarker {
                pos: *point,
                color: [1.0, 0.56, 0.08, 1.0],
                size_px: 10.0,
                depth_test: false,
            });
        }
        if let Some(SubSelection::Vertex { point, .. }) = &self.sub_sel {
            point_markers.push(PointMarker {
                pos: *point,
                color: [0.08, 0.72, 0.34, 1.0],
                size_px: 11.0,
                depth_test: false,
            });
        }
    }

    // 覆蓋層組裝順序即繪製疊放順序（面→邊→草圖→預覽→特徵軸），
    // 拆 helper 時不可調換 section 次序。
    fn overlay_sketches(
        &self,
        sketch_fills: &mut Vec<SketchFillOverlay>,
        thick_lines: &mut Vec<ThickLineSegment>,
        point_markers: &mut Vec<PointMarker>,
    ) {
        // 3. 場景中所有可見草圖的封閉填色區與線條繪製
        let align_preview = self.arrange_preview();
        for mut sk in crate::anim_ctrl::display_sketches(&self.session.doc, &self.anim, self.explode_percent())
        {
            self.overlay_one_sketch(sk, &align_preview, sketch_fills, thick_lines, point_markers);
        }
    }

    // 單張草圖先套拖曳/對齊/縮放預覽位移，再組填色與圖元；
    // 預覽只改顯示位置，不寫回 doc。
    fn overlay_one_sketch(
        &self,
        mut sk: doc::FlatSketch<'_>,
        align_preview: &[(String, DVec3)],
        sketch_fills: &mut Vec<SketchFillOverlay>,
        thick_lines: &mut Vec<ThickLineSegment>,
        point_markers: &mut Vec<PointMarker>,
    ) {
        if let Some(d) = self.input.drag_delta(sk.top_id) {
            sk.world = DMat4::from_translation(d) * sk.world;
        }
        // 對齊預覽：草圖與 2D 面也跟著懸停的對齊方式移動
        if let Some((_, d)) = align_preview.iter().find(|(id, _)| id == sk.top_id) {
            sk.world = DMat4::from_translation(*d) * sk.world;
        }
        if let Some((id, m)) = self.resize_preview()
            && id == sk.top_id
        {
            sk.world = m * sk.world;
        }
        let editing = self
            .sketch_session
            .as_ref()
            .is_some_and(|s| s.sketch_id == sk.node.id);
        let selected_sk = self
            .session
            .selection
            .iter()
            .any(|s| s == sk.top_id || s == &sk.node.id);
        self.overlay_sketch_fills(&sk, sketch_fills);
        self.overlay_sketch_entities(&sk, editing, selected_sk, thick_lines, point_markers);
    }

    fn overlay_sketch_fills(
        &self,
        sk: &doc::FlatSketch<'_>,
        sketch_fills: &mut Vec<SketchFillOverlay>,
    ) {
        let sig = sketch_entities_sig(&sk.node.entities);
        if let Some(regs) = self.sketch_regions.get(&sig) {
            let face = sk.node.face_contours.as_ref();
            // 「2D 面」的內孔不填色
            for reg in regs
                .iter()
                .filter(|r| face.is_none_or(|c| in_face(c, r.point)))
            {
                let is_sel = matches!(
                    &self.sub_sel,
                    Some(SubSelection::SketchRegion { sketch_id, point })
                        if sketch_id == &sk.node.id
                            && (point[0] - reg.point[0]).abs() < 1e-4
                            && (point[1] - reg.point[1]).abs() < 1e-4
                );
                let is_hov = matches!(
                    &self.hover_sub,
                    Some(HoverSub::SketchRegion { sketch_id, point })
                        if sketch_id == &sk.node.id
                            && (point[0] - reg.point[0]).abs() < 1e-4
                            && (point[1] - reg.point[1]).abs() < 1e-4
                );
                let color = if is_sel {
                    [0.08, 0.48, 0.98, 0.38]
                } else if is_hov {
                    [0.18, 0.62, 0.98, 0.30]
                } else if face.is_some() {
                    [0.14, 0.54, 0.92, 0.38]
                } else {
                    [0.14, 0.54, 0.92, 0.16]
                };
                let mut tris = Vec::with_capacity(reg.tris.len() / 2);
                for xy in reg.tris.chunks_exact(2) {
                    let wp = sk
                        .world
                        .transform_point3(DVec3::new(xy[0] as f64, xy[1] as f64, 0.0))
                        .as_vec3();
                    tris.push([wp.x, wp.y, wp.z]);
                }
                if !tris.is_empty() {
                    sketch_fills.push(SketchFillOverlay { tris, color });
                }
            }
        }
    }

    fn overlay_sketch_entities(
        &self,
        sk: &doc::FlatSketch<'_>,
        editing: bool,
        selected_sk: bool,
        thick_lines: &mut Vec<ThickLineSegment>,
        point_markers: &mut Vec<PointMarker>,
    ) {
        let to_w = |p: [f64; 2]| -> Vec3 {
            sk.world
                .transform_point3(DVec3::new(p[0], p[1], 0.0))
                .as_vec3()
        };
        // v0.18 Stage 5：拖曳預覽中的圖元（只存在 SketchSession.drag 裡，
        // 不進 doc、不進 undo），在這裡取代 doc 圖元顯示；封閉填色仍用
        // doc 的區域（拖曳中不重算，填色落後一步是可接受的）。
        let preview = self
            .sketch_session
            .as_ref()
            .filter(|s| s.sketch_id == sk.node.id)
            .and_then(|s| s.drag_preview());
        let shown = preview.unwrap_or(&sk.node.entities);
        // v0.24：編輯中依約束診斷著色（黑＝已固定、藍＝還能動、紅＝衝突、橘＝選取）。
        let states = self
            .sketch_session
            .as_ref()
            .filter(|s| editing && s.sketch_id == sk.node.id)
            .map(|s| s.entity_states(&sk.node.constraints))
            .unwrap_or_default();
        for ent in shown {
            let eid = geom::sketch::entity_id(ent);
            let ent_sel = self
                .sketch_session
                .as_ref()
                .is_some_and(|s| s.selected_entity_ids.iter().any(|id| id == eid));
            let ent_hov = self
                .sketch_session
                .as_ref()
                .is_some_and(|s| s.hovered_entity_id.as_deref() == Some(eid));
            let sk_hov = matches!(&self.hover_sub, Some(HoverSub::Sketch { sketch_id }) if sketch_id == &sk.node.id);
            let state = states.get(eid).copied();
            let (col, wpx) = overlay_entity_color(
                ent_sel, ent_hov, sk_hov, state, editing, selected_sk,
            );
            let pts = sample_entity(ent, 64);
            for w in pts.windows(2) {
                thick_lines.push(ThickLineSegment {
                    a: to_w(w[0]),
                    b: to_w(w[1]),
                    color: col,
                    width_px: wpx,
                    depth_test: !editing,
                });
            }
        }
        if editing {
            self.overlay_sketch_axis(sk, thick_lines, point_markers);
        }
    }

    fn overlay_sketch_axis(
        &self,
        sk: &doc::FlatSketch<'_>,
        thick_lines: &mut Vec<ThickLineSegment>,
        point_markers: &mut Vec<PointMarker>,
    ) {
        let to_w = |p: [f64; 2]| -> Vec3 {
            sk.world
                .transform_point3(DVec3::new(p[0], p[1], 0.0))
                .as_vec3()
        };
            // 繪製草圖局部座標軸提示線（紅 X / 綠 Y）
            let o = to_w([0.0, 0.0]);
            thick_lines.push(ThickLineSegment {
                a: o,
                b: to_w([22.0, 0.0]),
                color: [0.90, 0.24, 0.18, 0.9],
                width_px: 2.0,
                depth_test: false,
            });
            thick_lines.push(ThickLineSegment {
                a: o,
                b: to_w([0.0, 22.0]),
                color: [0.18, 0.68, 0.25, 0.9],
                width_px: 2.0,
                depth_test: false,
            });
            point_markers.push(PointMarker {
                pos: o,
                color: [0.15, 0.25, 0.40, 0.9],
                size_px: 6.5,
                depth_test: false,
            });
    }

    fn overlay_sketch_preview(
        &self,
        thick_lines: &mut Vec<ThickLineSegment>,
        point_markers: &mut Vec<PointMarker>,
        dim_overlays: &mut Vec<DimOverlay>,
    ) {
        // 4. 草圖工具預覽橡皮筋 + 尺寸標籤
        if let Some(ss) = &self.sketch_session
            && let Some(world) = self.session.doc.world_of(&ss.sketch_id)
        {
            let empty: &[SketchEntity] = &[];
            let doc_ents: &[SketchEntity] = match self.session.doc.find(&ss.sketch_id) {
                Some(SceneNode::Sketch(sk)) => &sk.entities,
                _ => empty,
            };
            let shown = ss.drag_preview().unwrap_or(doc_ents);
            ss.build_preview(
                world,
                shown,
                &mut thick_lines,
                &mut point_markers,
                &mut dim_overlays,
                &self.i18n,
            );
        }
    }

    fn overlay_feature_axis(
        &self,
        vp_h: f32,
        thick_lines: &mut Vec<ThickLineSegment>,
        dim_overlays: &mut Vec<DimOverlay>,
    ) {
        // 5. 參數特徵操作箭頭尺寸標籤與旋轉軸提示
        if let Some(fs) = &self.feature_session {
            dim_overlays.extend(fs.arrow_dim_overlays(&self.camera, vp_h, &self.i18n));
            if let FeatureKind::RevolveSketch { sketch_world, .. } = &fs.kind {
                let (p, d) = match (fs.axis_mode, &fs.kind) {
                    (
                        RevolveAxisMode::CustomEdge,
                        FeatureKind::RevolveSketch {
                            custom_axis: Some(ax),
                            ..
                        },
                    ) => (DVec3::from_array(ax.p), DVec3::from_array(ax.d)),
                    (RevolveAxisMode::SketchX, _) => (DVec3::ZERO, DVec3::X),
                    _ => (DVec3::ZERO, DVec3::Y),
                };
                // 自訂軸以所選線段中點為中心延伸
                let mid = if fs.axis_mode == RevolveAxisMode::CustomEdge {
                    p + d * 0.5
                } else {
                    p
                };
                let half = d.normalize_or(DVec3::Y) * 60.0_f64.max(d.length() * 0.75);
                let a = sketch_world.transform_point3(mid - half).as_vec3();
                let b = sketch_world.transform_point3(mid + half).as_vec3();
                if let Some((a, b)) = fs.axis_hover {
                    thick_lines.push(ThickLineSegment {
                        a,
                        b,
                        color: [1.0, 0.56, 0.08, 0.95],
                        width_px: 4.0,
                        depth_test: false,
                    });
                }
                thick_lines.push(ThickLineSegment {
                    a,
                    b,
                    color: [0.85, 0.22, 0.22, 0.92],
                    width_px: 2.4,
                    depth_test: false,
                });
            }
        }
    }

    pub(crate) fn draw_tree_node(&mut self, ui: &mut egui::Ui, node: &SceneNode, top_id: &str, is_top: bool) {
        let selected = self
            .session
            .selection
            .iter()
            .any(|s| s == node.id() || s == top_id);
        let (icon, hidden) = match node {
            SceneNode::Solid(s) => ("◆", s.hidden),
            SceneNode::Group(g) => ("▣", g.hidden),
            SceneNode::Sketch(sk) => (
                if sk.face_contours.is_some() {
                    "■"
                } else {
                    "✎"
                },
                sk.hidden,
            ),
            SceneNode::Assembly(a) => ("▦", a.hidden),
            SceneNode::Instance(i) => ("◇", i.hidden),
        };
        let mut label = panels::node_label(node, &self.i18n);
        if let SceneNode::Instance(i) = node
            && !i.holes.is_empty()
        {
            label.push_str(&self.tr_args(
                "panel.holes.count",
                &[("count", &i.holes.len().to_string())],
            ));
        }
        let shared_count = match node {
            SceneNode::Solid(sol) => sol.shared_holes.len(),
            SceneNode::Instance(i) => i.shared_holes.len(),
            _ => 0,
        };
        if shared_count > 0 {
            label.push_str(&self.tr_args(
                "panel.shared.count",
                &[("count", &shared_count.to_string())],
            ));
        }
        let text = if hidden {
            self.tr_args(
                "panel.tree.item_hidden",
                &[("icon", icon), ("label", label.as_str())],
            )
        } else {
            format!("{icon} {label}")
        };
        ui.horizontal_wrapped(|ui| {
            if let SceneNode::Assembly(a) = node {
                let expanded = self.assembly_is_expanded(&a.id);
                if ui
                    .small_button(if expanded { "▾" } else { "▸" })
                    .on_hover_text(if expanded {
                        self.tr("panel.assembly.collapse")
                    } else {
                        self.tr("panel.assembly.expand")
                    })
                    .clicked()
                {
                    self.toggle_assembly_expanded(&a.id);
                }
            }
            if is_top {
                let eye = if hidden { "◌" } else { "👁" };
                if ui
                    .small_button(eye)
                    .on_hover_text(if hidden {
                        self.tr("panel.tree.show_item")
                    } else {
                        self.tr("panel.tree.hide_item")
                    })
                    .clicked()
                {
                    self.exec(Command::SetHidden {
                        ids: vec![node.id().to_owned()],
                        hidden: !hidden,
                    });
                }
            }
            if ui.selectable_label(selected, text).clicked() {
                let shift = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                if matches!(node, SceneNode::Sketch(_))
                    && !shift
                    && self.session.selection.first().map(String::as_str) == Some(node.id())
                {
                    // 再次點擊已選中草圖也可保留選取；雙擊進入編輯見下
                }
                self.sub_sel = None;
                // 點節點列是整組選取，清掉實例選取（實例列點擊才設實例選取）
                self.clear_selected_instance();
                self.toggle_select(top_id, shift);
            }
            if let SceneNode::Sketch(sk) = node
                && ui
                    .small_button(self.tr("panel.tree.edit"))
                    .on_hover_text(self.tr("panel.tree.edit_sketch_hover"))
                    .clicked()
            {
                let sid = sk.id.clone();
                let now = ui.input(|i| i.time);
                self.enter_sketch_by_id(&sid, now);
            }
            if let SceneNode::Assembly(a) = node
                && ui
                    .small_button(self.tr("panel.assembly.reimport"))
                    .on_hover_text(self.tr("panel.assembly.reimport_hover"))
                    .clicked()
            {
                let aid = a.id.clone();
                self.reimport_assembly(aid);
            }
            // 一般實體「變零件」不在樹列放按鈕：0.20.5 起選取實體後在
            // 下方情境工具列按「變零件」（panels::context_items）。
            // 組裝 proto 列的「納入零件庫」仍在組裝樹（assembly_ctrl），
            // proto 不是可選取節點、情境列無法指明哪一個 proto。
        });
        // 實體與零件節點底下列出各自的螺紋孔與共用孔（0.24.1 停靠面板的完整物件樹）
        let (own_holes, own_shared) = match node {
            SceneNode::Solid(s) => (Some(&s.holes), Some(&s.shared_holes)),
            SceneNode::Instance(i) => (Some(&i.holes), Some(&i.shared_holes)),
            _ => (None, None),
        };
        let mut hole_rows: Vec<String> = Vec::new();
        if let Some(holes) = own_holes {
            let prefix = self.tr("panel.dock.holes_prefix").to_owned();
            for (n, h) in holes.iter().enumerate() {
                let spec = self
                    .session
                    .doc
                    .hole_specs
                    .iter()
                    .find(|s| s.id == h.spec_id)
                    .map(|s| s.name.as_str())
                    .unwrap_or("?");
                hole_rows.push(format!("◦ {prefix} {}（{spec}）", n + 1));
            }
        }
        if let Some(shared) = own_shared {
            let prefix = self.tr("panel.dock.shared_prefix").to_owned();
            for (n, h) in shared.iter().enumerate() {
                let def = self
                    .session
                    .doc
                    .part_library
                    .shared_holes
                    .iter()
                    .find(|s| s.id == h.shared_id)
                    .map(|s| s.name.as_str())
                    .unwrap_or("?");
                hole_rows.push(format!("◦ {prefix} {}（{def}）", n + 1));
            }
        }
        if !hole_rows.is_empty() {
            ui.indent(format!("holes_{}", node.id()), |ui| {
                for row in &hole_rows {
                    ui.label(
                        egui::RichText::new(row)
                            .size(12.0)
                            .color(ui_kit::LIGHT_CAD.muted),
                    );
                }
            });
        }
        if let SceneNode::Assembly(a) = node
            && self.assembly_is_expanded(&a.id)
        {
            self.draw_assembly_tree(ui, a);
        }
        if let SceneNode::Group(g) = node {
            ui.indent(g.id.clone(), |ui| {
                for ch in &g.children {
                    self.draw_tree_node(ui, ch, top_id, false);
                }
            });
        }
    }

    pub(crate) fn toggle_select(&mut self, top_id: &str, multi: bool) {
        self.gizmo.prompt = None;
        self.mat_live_preview = None;
        if multi {
            if let Some(pos) = self.session.selection.iter().position(|s| s == top_id) {
                self.session.selection.remove(pos);
            } else {
                self.session.selection.push(top_id.to_owned());
            }
        } else {
            self.session.selection = vec![top_id.to_owned()];
        }
    }

    /// 點到實體（網格也算）時的選取。Shift 或 Ctrl 是加選／取消另一個物體，才能和方塊一起做布林；
    /// 只有 Shift 點在「同一個實體已有的面選取」上時，才是加減面。
    pub(crate) fn click_solid_hit(
        &mut self,
        so: viewport::PickHit,
        pick_filter: PickFilter,
        shift: bool,
        ctrl: bool,
    ) {
        // 組裝實例的 solid_id 就是 instance id（flat.id），top_id 是組裝 id
        let instance_id = self.assembly_instance_for_pick(&so.top_id, &so.solid_id);
        if pick_filter == PickFilter::Solid {
            self.sub_sel = None;
            if let Some(iid) = instance_id.filter(|_| !shift && !ctrl) {
                self.select_assembly_instance(so.top_id.clone(), iid);
            } else {
                self.clear_selected_instance();
                self.toggle_select(&so.top_id, shift || ctrl);
            }
        } else if shift
            && let Some(SubSelection::Faces {
                solid_id,
                faces,
                last_planar,
                last_point,
                last_normal,
                ..
            }) = &mut self.sub_sel
            && *solid_id == so.solid_id
        {
            if let Some(pos) = faces.iter().position(|f| *f == so.face_index) {
                faces.remove(pos);
            } else {
                faces.push(so.face_index);
                *last_planar = so.planar;
                *last_point = so.face_center;
                *last_normal = so.normal;
            }
            self.assembly.selected_instance = instance_id.map(|iid| (so.top_id.clone(), iid));
            let msg = self
                .i18n
                .t_args("msg.select.faces", &[("count", &faces.len().to_string())]);
            self.set_ok(msg);
        } else if shift || ctrl {
            // 面選取只在單選時有意義，加選物體時清掉；多選也不保留單一實例選取
            self.sub_sel = None;
            self.clear_selected_instance();
            self.toggle_select(&so.top_id, true);
            let n = self.session.selection.len();
            if n > 0 {
                self.set_ok(self.tr_args("msg.select.count", &[("count", &n.to_string())]));
            }
        } else {
            self.toggle_select(&so.top_id, false);
            // 點中組裝實例：記下實例選取並確保組裝樹展開；一般實體則清除
            let instance_label = instance_id
                .as_ref()
                .and_then(|iid| self.assembly_instance_label(&so.top_id, iid));
            match instance_id {
                Some(iid) => {
                    self.expand_assembly(&so.top_id);
                    self.assembly.selected_instance = Some((so.top_id.clone(), iid));
                }
                None => self.clear_selected_instance(),
            }
            self.sub_sel = Some(SubSelection::Faces {
                solid_id: so.solid_id,
                faces: vec![so.face_index],
                last_planar: so.planar,
                last_point: so.face_center,
                last_normal: so.normal,
            });
            if let Some(label) = instance_label {
                self.set_ok(self.tr_args("msg.assembly.instance_selected", &[("name", &label)]));
            } else {
                self.set_ok(if so.planar {
                    self.tr_args("msg.select.plane", &[("index", &so.face_index.to_string())])
                } else {
                    self.tr_args(
                        "msg.select.surface",
                        &[("index", &so.face_index.to_string())],
                    )
                });
            }
        }
    }

    /// 套用內建程序貼圖（0.3 階段 C）：建/更新自訂材質定義並套用到選取。
    pub(crate) fn apply_builtin_texture(&mut self, builtin_id: &str) {
        let Some(def) = geom::texture::builtin_texture(builtin_id) else {
            return;
        };
        if self.session.selection.is_empty() {
            return;
        }
        let id = format!("cm_builtin_{builtin_id}");
        let existing = self.session.doc.custom_material(&id).cloned();
        let material = geom::CustomMaterial {
            id,
            name: self
                .i18n
                .t(&format!("panel.material.builtin.{builtin_id}"))
                .to_owned(),
            base_color: existing.as_ref().map_or(def.base_color, |m| m.base_color),
            metallic: existing.as_ref().map_or(def.metallic, |m| m.metallic),
            roughness: existing.as_ref().map_or(def.roughness, |m| m.roughness),
            clearcoat: existing.as_ref().map_or(0.0, |m| m.clearcoat),
            builtin_texture: Some(builtin_id.to_owned()),
            texture_scale_mm: existing
                .as_ref()
                .map_or(def.scale_mm, |m| m.texture_scale_mm),
            ..Default::default()
        };
        let ids = self.session.selection.clone();
        self.exec(Command::UpsertCustomMaterial {
            material,
            textures: Vec::new(),
            apply_ids: ids,
        });
    }

    /// 自訂材質的貼圖槽位組（0.3 階段 C）：內建程序生成＋保留貼圖解碼，
    /// 快取避免每幀解碼。無貼圖回 None。
    pub(crate) fn texture_set_for(
        &self,
        custom: Option<&geom::CustomMaterial>,
    ) -> Option<std::sync::Arc<(String, geom::texture::TextureSlots)>> {
        let c = custom?;
        let slot_ids = [
            c.textures.base_color.as_ref().map(|r| r.texture.as_str()),
            c.textures
                .metallic_roughness
                .as_ref()
                .map(|r| r.texture.as_str()),
            c.textures.normal.as_ref().map(|r| r.texture.as_str()),
            c.textures.emissive.as_ref().map(|r| r.texture.as_str()),
            c.textures.occlusion.as_ref().map(|r| r.texture.as_str()),
        ];
        if c.builtin_texture.is_none() && slot_ids.iter().all(|i| i.is_none()) {
            return None;
        }
        let mut key = format!("{}|{:?}", c.id, c.builtin_texture);
        for id in slot_ids.iter().flatten() {
            key.push('|');
            key.push_str(id);
            if let Some(t) = self.session.doc.textures.iter().find(|t| &t.id == id) {
                key.push_str(&geom::hash_text(&t.data));
            }
        }
        if let Some(hit) = self.mat_tex_cache.borrow().get(&key) {
            return Some(hit.clone());
        }
        let mut slots = c
            .builtin_texture
            .as_deref()
            .map(geom::texture::builtin_texture_slots)
            .unwrap_or_default();
        let decode = |r: Option<&geom::TextureRef>| {
            let r = r?;
            let stored = self
                .session
                .doc
                .textures
                .iter()
                .find(|t| t.id == r.texture)?;
            let bytes = geom::b64::decode(&stored.data).ok()?;
            geom::texture::decode_image_bytes(&bytes).ok()
        };
        if let Some(t) = decode(c.textures.base_color.as_ref()) {
            slots.base_color = Some(t);
        }
        if let Some(t) = decode(c.textures.metallic_roughness.as_ref()) {
            slots.metallic_roughness = Some(t);
        }
        if let Some(t) = decode(c.textures.normal.as_ref()) {
            slots.normal = Some(t);
        }
        if let Some(t) = decode(c.textures.emissive.as_ref()) {
            slots.emissive = Some(t);
        }
        if let Some(t) = decode(c.textures.occlusion.as_ref()) {
            slots.occlusion = Some(t);
        }
        if slots.is_empty() {
            return None;
        }
        let arc = std::sync::Arc::new((key.clone(), slots));
        self.mat_tex_cache.borrow_mut().insert(key, arc.clone());
        Some(arc)
    }

}

fn overlay_entity_color(
    ent_sel: bool,
    ent_hov: bool,
    sk_hov: bool,
    state: Option<sketch_dim::EntityState>,
    editing: bool,
    selected_sk: bool,
) -> ([f32; 4], f32) {
    let rgba = |c: egui::Color32, a: f32| {
        [
            c.r() as f32 / 255.0,
            c.g() as f32 / 255.0,
            c.b() as f32 / 255.0,
            a,
        ]
    };
        if ent_sel && editing {
            (rgba(sketch_dim::COLOR_SELECTED, 1.0), 3.4)
        } else if ent_sel {
            ([0.05, 0.52, 0.98, 1.0], 3.4)
        } else if ent_hov || (sk_hov && !editing) {
            ([0.96, 0.62, 0.20, 0.96], 3.0)
        } else if let Some(st) = state {
            let c = match st {
                sketch_dim::EntityState::Fixed => sketch_dim::COLOR_FIXED,
                sketch_dim::EntityState::Free => sketch_dim::COLOR_FREE,
                sketch_dim::EntityState::Conflict => sketch_dim::COLOR_CONFLICT,
            };
            (
                rgba(c, 0.96),
                if st == sketch_dim::EntityState::Conflict {
                    3.0
                } else {
                    2.4
                },
            )
        } else if editing || selected_sk {
            ([0.08, 0.38, 0.86, 0.96], 2.4)
        } else {
            ([0.16, 0.44, 0.78, 0.88], 1.8)
        };
}
