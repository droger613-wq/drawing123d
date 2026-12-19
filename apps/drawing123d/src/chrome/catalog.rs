//! 工具分類目錄：上方工具列各分類與子工具的定義（圖示、名稱、可用/啟用狀態）。
//!
//! Tool/Category 是目錄的資料形狀，與 categories() 同檔；
//! toolbar 只讀欄位畫入口，不判斷可用性。

use super::Act;
use crate::App;
use crate::arrange_ctrl::Arrange;
use crate::feature_ctrl::FeatureKind;
use crate::input::Armed;
use crate::measure_ctrl::MeasureMode;
use crate::nurbs_ctrl::NurbsKind;
use crate::panels::PlaceKind;
use crate::pattern_ctrl::PatKind;
use crate::sketch_ctrl::SketchTool;
use egui::Rect;
use geom::face_prim::FacePrimKind;
use geom::BoolOp;
use geom::PrimKind;
use viewport::gizmo::GizmoMode;

#[derive(Clone)]
pub(super) struct Tool {
    pub(super) icon: &'static str,
    pub(super) label: &'static str,
    pub(super) tip: &'static str,
    pub(super) act: Act,
    pub(super) enabled: bool,
    pub(super) active: bool,
    pub(super) sep_before: bool,
}

pub(super) fn tool(icon: &'static str, label: &'static str, tip: &'static str, act: Act) -> Tool {
    Tool {
        icon,
        label,
        tip,
        act,
        enabled: true,
        active: false,
        sep_before: false,
    }
}

impl Tool {
    fn when(mut self, ok: bool) -> Self {
        self.enabled &= ok;
        self
    }
    fn active(mut self, on: bool) -> Self {
        self.active = on;
        self
    }
    fn sep(mut self) -> Self {
        self.sep_before = true;
        self
    }
}

pub(super) struct Category {
    pub(super) id: &'static str,
    pub(super) icon: &'static str,
    pub(super) label: &'static str,
    pub(super) tip: &'static str,
    pub(super) tools: Vec<Tool>,
}

/// 基本形體的工具列文字 key。名稱原本取自 `PrimKind::display_name`（geom 內寫死中文），這裡改由翻譯檔提供。
pub(crate) fn prim_key(k: PrimKind) -> &'static str {
    match k {
        PrimKind::Box => "tool.prim_box.label",
        PrimKind::Sphere => "tool.prim_sphere.label",
        PrimKind::Cylinder => "tool.prim_cylinder.label",
        PrimKind::Cone => "tool.prim_cone.label",
        PrimKind::Torus => "tool.prim_torus.label",
        PrimKind::Wedge => "tool.prim_wedge.label",
        PrimKind::Prism => "tool.prim_prism.label",
        PrimKind::Pyramid => "tool.prim_pyramid.label",
        PrimKind::Hemisphere => "tool.prim_hemisphere.label",
        PrimKind::Thread => "tool.prim_thread.label",
    }
}

/// 基本平面的工具列文字 key（同上，名稱原本取自 `FacePrimKind::display_name`）。
pub(crate) fn face_key(k: FacePrimKind) -> &'static str {
    match k {
        FacePrimKind::Rect => "tool.face_rect.label",
        FacePrimKind::Circle => "tool.face_circle.label",
        FacePrimKind::Ellipse => "tool.face_ellipse.label",
        FacePrimKind::Polygon => "tool.face_polygon.label",
    }
}


impl App {
    // 工具目錄的唯一來源：分類、順序、圖示、可用/啟用狀態都在這裡定，
    // toolbar 只負責畫；未移植工具以停用保留位置，入口不消失。
    // 按分類一函式（cat_*），vec 順序即工具列順序，不可調換。
    pub(super) fn categories(&self) -> Vec<Category> {
        vec![
            self.cat_transform(),
            self.cat_prim(),
            self.cat_sketch(),
            self.cat_construct(),
            self.cat_modify(),
            self.cat_pattern(),
            self.cat_group(),
            self.cat_combine(),
            self.cat_text(),
            self.cat_measure(),
            self.cat_snap(),
            self.cat_edit(),
            self.cat_tree(),
        ]
    }

    fn cat_transform(&self) -> Category {
        let sel = self.session.selection.len();
        let gz = |m: GizmoMode| self.gizmo.enabled && self.gizmo.mode == m;
    Category {
        id: "transform",
        icon: "transform",
        label: "tool.cat.transform.label",
        tip: "tool.cat.transform.tip",
        tools: vec![
            tool("move", "tool.move.label", "tool.move.tip", Act::ToggleGizmo)
                .active(self.gizmo.enabled && self.gizmo.mode != GizmoMode::Scale),
            tool("align", "tool.align.label", "tool.align.tip", Act::Align)
                .active(matches!(self.arrange, Some(Arrange::Align { .. })))
                .when(sel >= 2),
            tool(
                "smartscale",
                "tool.smartscale.label",
                "tool.smartscale.tip",
                Act::SmartScale,
            )
            .active(matches!(self.arrange, Some(Arrange::Resize(_))))
            .when(sel == 1),
            tool(
                "scale",
                "tool.scale.label",
                "tool.scale.tip",
                Act::ScaleGizmo,
            )
            .active(gz(GizmoMode::Scale)),
        ],
    }
    }

    fn cat_prim(&self) -> Category {
        let placing = self.panels.place.as_ref().map(|p| p.kind);
        let prim = |icon, k: PrimKind| {
            tool(icon, prim_key(k), "tool.prim.tip", Act::Prim(k))
                .active(placing == Some(PlaceKind::Prim(k)))
        };
        let face = |icon, k: FacePrimKind| {
            tool(icon, face_key(k), "tool.face.tip", Act::Face(k))
                .active(placing == Some(PlaceKind::Face(k)))
        };
    Category {
        id: "prim",
        icon: "box",
        label: "tool.cat.prim.label",
        tip: "tool.cat.prim.tip",
        tools: vec![
            prim("box", PrimKind::Box),
            prim("sphere", PrimKind::Sphere),
            prim("cylinder", PrimKind::Cylinder),
            prim("cone", PrimKind::Cone),
            prim("torus", PrimKind::Torus),
            prim("wedge", PrimKind::Wedge),
            prim("prism", PrimKind::Prism),
            prim("pyramid", PrimKind::Pyramid),
            prim("hemisphere", PrimKind::Hemisphere),
            prim("thread", PrimKind::Thread),
            face("face-rect", FacePrimKind::Rect).sep(),
            face("face-circle", FacePrimKind::Circle),
            face("face-ellipse", FacePrimKind::Ellipse),
            face("face-polygon", FacePrimKind::Polygon),
        ],
    }
    }

    fn cat_sketch(&self) -> Category {
    Category {
        id: "sketch",
        icon: "cat-sketch",
        label: "tool.cat.sketch.label",
        tip: "tool.cat.sketch.tip",
            tools: {
                let mut tools = self.sketch_tools_draw();
                tools.extend(self.sketch_tools_edit());
                tools
            },
        }
    }

    // 草圖工具分繪圖/編輯兩段清單，順序與分隔線位置與原 categories 一致。
    fn sketch_tools_draw(&self) -> Vec<Tool> {
        let sk = self.sketch_session.as_ref().map(|s| s.tool);
        let skt = |icon, label, tip, t: SketchTool| {
            tool(icon, label, tip, Act::Sketch(t)).active(sk == Some(t))
        };
        vec![
            skt(
                "sk-rect",
                "tool.sk_rect.label",
                "tool.sk_rect.tip",
                SketchTool::Rect,
            ),
            skt(
                "sk-circle",
                "tool.sk_circle.label",
                "tool.sk_circle.tip",
                SketchTool::Circle,
            ),
            skt(
                "sk-ellipse",
                "tool.sk_ellipse.label",
                "tool.sk_ellipse.tip",
                SketchTool::Ellipse,
            ),
            skt(
                "sk-polygon",
                "tool.sk_polygon.label",
                "tool.sk_polygon.tip",
                SketchTool::Polygon,
            ),
            skt(
                "sk-polyline",
                "tool.sk_polyline.label",
                "tool.sk_polyline.tip",
                SketchTool::Polyline,
            )
            .sep(),
            skt(
                "sk-spline",
                "tool.sk_spline.label",
                "tool.sk_spline.tip",
                SketchTool::Spline,
            ),
            skt(
                "sk-arcc",
                "tool.sk_arcc.label",
                "tool.sk_arcc.tip",
                SketchTool::ArcCenter,
            ),
        ]
    }

    fn sketch_tools_edit(&self) -> Vec<Tool> {
        let sk = self.sketch_session.as_ref().map(|s| s.tool);
        let skt = |icon, label, tip, t: SketchTool| {
            tool(icon, label, tip, Act::Sketch(t)).active(sk == Some(t))
        };
        vec![
            skt(
                "sk-arc3",
                "tool.sk_arc3.label",
                "tool.sk_arc3.label",
                SketchTool::Arc3,
            ),
            skt(
                "sk-sfillet",
                "tool.sk_fillet.label",
                "tool.sk_fillet.label",
                SketchTool::Fillet,
            )
            .sep(),
            skt(
                "sk-trim",
                "tool.sk_trim.label",
                "tool.sk_trim.tip",
                SketchTool::Trim,
            ),
            skt(
                "sk-extend",
                "tool.sk_extend.label",
                "tool.sk_extend.tip",
                SketchTool::Extend,
            ),
            skt(
                "sk-offset",
                "tool.sk_offset.label",
                "tool.sk_offset.tip",
                SketchTool::Offset,
            ),
            skt(
                "sk-project",
                "tool.sk_project.label",
                "tool.sk_project.tip",
                SketchTool::Project,
            ),
        ]
    }

    fn cat_construct(&self) -> Category {
        let kind = self.feature_session.as_ref().map(|f| &f.kind);
        let nurbs_is =
            |k: NurbsKind| matches!(&self.arrange, Some(Arrange::Nurbs(t)) if t.kind == k);
    Category {
        id: "construct",
        icon: "cat-construct",
        label: "tool.cat.construct.label",
        tip: "tool.cat.construct.tip",
        tools: vec![
            tool(
                "extrude",
                "tool.extrude.label",
                "tool.extrude.tip",
                Act::Extrude,
            )
            .active(matches!(kind, Some(FeatureKind::ExtrudeSketch { .. }))),
            tool(
                "revolve",
                "tool.revolve.label",
                "tool.revolve.tip",
                Act::Revolve,
            )
            .active(matches!(kind, Some(FeatureKind::RevolveSketch { .. })))
            .sep(),
            tool(
                "extrude",
                "tool.nurbs_loft.label",
                "tool.nurbs_loft.tip",
                Act::Nurbs(NurbsKind::Loft),
            )
            .active(nurbs_is(NurbsKind::Loft)),
            tool(
                "revolve",
                "tool.nurbs_revolve.label",
                "tool.nurbs_revolve.tip",
                Act::Nurbs(NurbsKind::Revolve),
            )
            .active(nurbs_is(NurbsKind::Revolve)),
            tool(
                "pat-path",
                "tool.nurbs_sweep.label",
                "tool.nurbs_sweep.tip",
                Act::Nurbs(NurbsKind::Sweep),
            )
            .active(nurbs_is(NurbsKind::Sweep)),
        ],
    }
    }

    fn cat_modify(&self) -> Category {
        let kind = self.feature_session.as_ref().map(|f| &f.kind);
        let nurbs_is =
            |k: NurbsKind| matches!(&self.arrange, Some(Arrange::Nurbs(t)) if t.kind == k);
        let sel = self.session.selection.len();
    Category {
        id: "modify",
        icon: "cat-modify",
        label: "tool.cat.modify.label",
        tip: "tool.cat.modify.tip",
        tools: vec![
            tool(
                "pushpull",
                "tool.pushpull.label",
                "tool.pushpull.tip",
                Act::PushPull,
            )
            .active(matches!(kind, Some(FeatureKind::FaceExtrude { .. }))),
            tool(
                "edgetweak",
                "tool.edgetweak.label",
                "tool.edgetweak.tip",
                Act::EdgeTweak,
            )
            .active(matches!(kind, Some(FeatureKind::EdgeTweak { .. }))),
            tool(
                "fillet",
                "tool.fillet.label",
                "tool.fillet.tip",
                Act::Fillet,
            )
            .active(matches!(kind, Some(FeatureKind::Fillet { .. })))
            .sep(),
            tool(
                "chamfer",
                "tool.chamfer.label",
                "tool.chamfer.tip",
                Act::Chamfer,
            )
            .active(matches!(kind, Some(FeatureKind::Chamfer { .. }))),
            tool(
                "import",
                "tool.import.label",
                "tool.import.tip",
                Act::MeshToSolid,
            )
            .active(matches!(self.arrange, Some(Arrange::Mesh(_)))),
            tool(
                "edgetweak",
                "tool.nurbs_edit.label",
                "tool.nurbs_edit.tip",
                Act::Nurbs(NurbsKind::Edit),
            )
            .active(nurbs_is(NurbsKind::Edit))
            .when(sel == 1),
            tool("shell", "tool.shell.label", "tool.shell.tip", Act::Shell)
                .active(matches!(kind, Some(FeatureKind::Shell { .. }))),
            tool(
                "mesh",
                "tool.mesh_modeling.label",
                "tool.mesh_modeling.tip",
                Act::MeshModeling,
            )
            .sep(),
            tool(
                "section",
                "tool.section.label",
                "tool.section.tip",
                Act::SectionQuery,
            )
            .active(self.analysis.section_open),
        ],
    }
    }

    fn cat_pattern(&self) -> Category {
        let pattern_is = |k| matches!(&self.arrange, Some(Arrange::Pattern(t)) if t.kind == k);
    Category {
        id: "pattern",
        icon: "cat-pattern",
        label: "tool.cat.pattern.label",
        tip: "tool.cat.pattern.tip",
        tools: vec![
            tool(
                "pat-rect",
                "tool.pat_rect.label",
                "tool.pat_rect.tip",
                Act::Pattern(PatKind::Rect),
            )
            .active(pattern_is(PatKind::Rect)),
            tool(
                "pat-circ",
                "tool.pat_circ.label",
                "tool.pat_circ.tip",
                Act::Pattern(PatKind::Circ),
            )
            .active(pattern_is(PatKind::Circ)),
            tool(
                "pat-path",
                "tool.pat_path.label",
                "tool.pat_path.tip",
                Act::Pattern(PatKind::Path),
            )
            .active(pattern_is(PatKind::Path)),
            tool(
                "pat-mirror",
                "tool.mirror.label",
                "tool.mirror.tip",
                Act::Pattern(PatKind::Mirror),
            )
            .active(pattern_is(PatKind::Mirror)),
        ],
    }
    }

    fn cat_group(&self) -> Category {
        let sel = self.session.selection.len();
        let can_ungroup = sel == 1
            && matches!(
                self.session.doc.get(&self.session.selection[0]),
                Some(doc::SceneNode::Group(_))
            );
        let has_hidden = self.session.doc.nodes.iter().any(|n| n.hidden());
    Category {
        id: "group",
        icon: "group",
        label: "tool.group.label",
        tip: "tool.cat.group.tip",
        tools: vec![
            tool("group", "tool.group.label", "tool.group.tip", Act::Group).when(sel >= 2),
            tool(
                "ungroup",
                "tool.ungroup.label",
                "tool.ungroup.tip",
                Act::Ungroup,
            )
            .when(can_ungroup),
        ],
    }
    }

    fn cat_combine(&self) -> Category {
        let sel = self.session.selection.len();
    Category {
        id: "combine",
        icon: "combine",
        label: "tool.cat.combine.label",
        tip: "tool.cat.combine.tip",
        tools: vec![
            tool(
                "union",
                "tool.union.label",
                "tool.union.tip",
                Act::Boolean(BoolOp::Union),
            )
            .when(sel >= 2),
            tool(
                "cut",
                "tool.cut.label",
                "tool.cut.tip",
                Act::Boolean(BoolOp::Cut),
            )
            .when(sel >= 2),
            tool(
                "common",
                "tool.common.label",
                "tool.common.tip",
                Act::Boolean(BoolOp::Common),
            )
            .when(sel >= 2),
        ],
    }
    }

    fn cat_text(&self) -> Category {
        let kind = self.feature_session.as_ref().map(|f| &f.kind);
    Category {
        id: "text",
        icon: "text",
        label: "tool.text.label",
        tip: "tool.text.tip",
        tools: vec![
            tool("text", "tool.text.label", "tool.text.tip", Act::Text).active(
                matches!(kind, Some(FeatureKind::TextExtrude { .. }))
                    || self.input.armed == Some(Armed::Text),
            ),
        ],
    }
    }

    fn cat_measure(&self) -> Category {
        let measure_is = |m| matches!(&self.arrange, Some(Arrange::Measure(t)) if t.mode == m);
    Category {
        id: "measure",
        icon: "measure",
        label: "tool.cat.measure.label",
        tip: "tool.cat.measure.tip",
        tools: vec![
            tool(
                "measure",
                "tool.measure.label",
                "tool.measure.tip",
                Act::Measure(MeasureMode::Measure),
            )
            .active(measure_is(MeasureMode::Measure)),
            tool(
                "measure",
                "tool.dim.label",
                "tool.dim.tip",
                Act::Measure(MeasureMode::Dim),
            )
            .active(measure_is(MeasureMode::Dim)),
            tool(
                "measure",
                "tool.radius.label",
                "tool.radius.tip",
                Act::Measure(MeasureMode::Radius),
            )
            .active(measure_is(MeasureMode::Radius)),
            tool(
                "measure",
                "tool.angle.label",
                "tool.angle.tip",
                Act::Measure(MeasureMode::Angle),
            )
            .active(measure_is(MeasureMode::Angle)),
            tool(
                "annotate",
                "tool.note.label",
                "tool.note.tip",
                Act::Measure(MeasureMode::Note),
            )
            .active(measure_is(MeasureMode::Note)),
            tool(
                "measure",
                "tool.contact.label",
                "tool.contact.tip",
                Act::ContactCheck,
            ),
        ],
    }
    }

    fn cat_snap(&self) -> Category {
    Category {
        id: "snap",
        icon: "snap",
        label: "tool.snap.label",
        tip: "tool.cat.snap.tip",
        tools: vec![
            tool("snap", "tool.snap.label", "tool.snap.tip", Act::Snap)
                .active(matches!(self.arrange, Some(Arrange::Snap { .. }))),
        ],
    }
    }

    fn cat_edit(&self) -> Category {
        let sel = self.session.selection.len();
        let has_hidden = self.session.doc.nodes.iter().any(|n| n.hidden());
    Category {
        id: "edit",
        icon: "edit",
        label: "tool.cat.edit.label",
        tip: "tool.cat.edit.tip",
        tools: vec![
            tool("copy", "tool.copy.label", "tool.copy.tip", Act::Copy).when(sel > 0),
            tool("paste", "tool.paste.label", "tool.paste.tip", Act::Paste)
                .when(!self.session.clipboard.is_empty()),
            tool(
                "copy",
                "tool.duplicate.label",
                "tool.duplicate.tip",
                Act::Duplicate,
            )
            .when(
                sel > 0 && self.sketch_session.is_none() && self.feature_session.is_none(),
            ),
            tool(
                "select",
                "tool.select_all.label",
                "tool.select_all.tip",
                Act::SelectAll,
            )
            .when(self.sketch_session.is_none() && self.feature_session.is_none()),
            tool(
                "delete",
                "tool.delete.label",
                "tool.delete.tip",
                Act::Delete,
            )
            .when(sel > 0),
            tool("hide", "tool.hide.label", "tool.hide.tip", Act::Hide).when(sel > 0),
            tool(
                "show",
                "menu.visibility.show_all",
                "tool.show.tip",
                Act::ShowAll,
            )
            .when(has_hidden),
            tool(
                "material",
                "tool.material.label",
                "tool.material.tip",
                Act::Material,
            )
            .active(self.mat_picker.open),
            tool(
                "color",
                "tool.color.label",
                "tool.color.tip",
                Act::ColorMenu,
            )
            .when(sel > 0),
        ],
    }
    }

    fn cat_tree(&self) -> Category {
    // 物件樹：比照基本形體的下拉分類，四個功能各自獨立視窗
    // （零件庫／共用孔／螺紋孔／爆炸圖）。不再有物件樹共用視窗
    // 與其底部三按鈕；節點樹＋屬性併入爆炸圖視窗（見 panels.rs）。
    // 編輯零件期間零件庫停用（原文件收起來了），共用孔／
    // 螺紋孔照常可用（0.23.1，孔存回零件定義）；共用孔草圖
    // 編輯期間前三個都停用。
    Category {
        id: "tree",
        icon: "select",
        label: "tool.select.label",
        tip: "tool.select.tip",
        tools: vec![
            tool(
                "box",
                "tool.parts_library.label",
                "tool.parts_library.tip",
                Act::PartsLibrary,
            )
            .active(self.parts.open)
            .when(
                self.session.part_editing().is_none()
                    && self.session.shared_hole_editing().is_none(),
            ),
            tool(
                "face-circle",
                "tool.shared_holes.label",
                "tool.shared_holes.tip",
                Act::SharedHoles,
            )
            .active(self.shared.open)
            .when(self.session.shared_hole_editing().is_none()),
            tool(
                "thread",
                "tool.thread_holes.label",
                "tool.thread_holes.tip",
                Act::ThreadHoles,
            )
            .active(self.holes.open)
            .when(self.session.shared_hole_editing().is_none()),
            // 0.24.1：第二層不再放「爆炸圖」按鈕，爆炸滑桿仍在物件樹視窗內。
            tool(
                "select",
                "tool.object_tree.label",
                "tool.object_tree.tip",
                Act::ObjectTree,
            )
            .active(self.show_exploded),
            tool(
                "transform",
                "tool.animation.label",
                "tool.animation.tip",
                Act::Animation,
            )
            .active(self.anim.open)
            .when(
                self.session.part_editing().is_none()
                    && self.session.shared_hole_editing().is_none(),
            ),
        ],
    }
    }

}
