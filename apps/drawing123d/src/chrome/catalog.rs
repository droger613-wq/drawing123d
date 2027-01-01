//! 工具分類目錄：上方工具列各分類與子工具的定義（圖示、名稱、可用/啟用狀態）。
//!
//! Tool/Category 是目錄的資料形狀，與 categories() 同檔；
//! toolbar 只讀欄位畫入口，不判斷可用性。
//! 可用/啟用狀態來自 ChromeCore 快照（adapter distilled），
//! catalog 不再直接讀各領域狀態，灰顯條件集中可查。

use super::{Act, ChromeCtx};
use crate::measure_ctrl::MeasureMode;
use crate::nurbs_ctrl::NurbsKind;
use crate::panels::PlaceKind;
use crate::pattern_ctrl::PatKind;
use crate::sketch_ctrl::SketchTool;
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
    pub(super) fn when(mut self, ok: bool) -> Self {
        self.enabled &= ok;
        self
    }
    pub(super) fn active(mut self, on: bool) -> Self {
        self.active = on;
        self
    }
    fn sep(mut self) -> Self {
        self.sep_before = true;
        self
    }
}

/// 「互動」分類的 id：不和其他分類排在一起。
pub(super) const INTERACT_CAT: &str = "interact";

pub(super) struct Category {
    pub(super) id: &'static str,
    pub(super) icon: &'static str,
    pub(super) label: &'static str,
    pub(super) tip: &'static str,
    /// 底下有工具作用中時，分類磚是否一起亮起。
    pub(super) shows_active: bool,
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


impl ChromeCtx<'_> {
    // 工具目錄的唯一來源：分類、順序、圖示、可用/啟用狀態都在這裡定，
    // toolbar 只負責畫；未移植工具以停用保留位置，入口不消失。
    // 按分類一函式（cat_*），vec 順序即工具列順序，不可調換。
    pub(super) fn categories(&self) -> Vec<Category> {
        let mut cats = vec![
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
            self.cat_interact(),
        ];
        if self.core.anim_locked {
            for t in cats.iter_mut().flat_map(|c| c.tools.iter_mut()) {
                t.enabled &= t.act.allowed_in_anim();
            }
        }
        cats
    }

    /// 互動：畫在工具列右段「動畫」旁邊（見 toolbar.rs）。
    fn cat_interact(&self) -> Category {
        let c = &self.core;
        Category {
            id: INTERACT_CAT,
            icon: "interact",
            label: "tool.cat.interact.label",
            tip: "tool.cat.interact.tip",
            shows_active: true,
            tools: vec![
                tool("node", "tool.interact_nodes.label", "tool.interact_nodes.tip", Act::InteractNodes)
                    .active(c.interact_open)
                    .when(!c.part_editing && !c.shared_hole_editing),
                tool("track", "tool.interact_track.label", "tool.interact_track.tip", Act::InteractTrack)
                    .active(c.interact_track)
                    .when(!c.part_editing && !c.shared_hole_editing),
                tool("blocks", "tool.interact_blocks.label", "tool.interact_blocks.tip", Act::InteractBlocks)
                    .active(c.interact_blocks)
                    .when(!c.part_editing && !c.shared_hole_editing),
                tool("camera", "tool.interact_camera.label", "tool.interact_camera.tip", Act::InteractCamera)
                    .active(c.interact_camera)
                    .when(!c.part_editing && !c.shared_hole_editing),
                tool("scenes", "tool.interact_scenes.label", "tool.interact_scenes.tip", Act::InteractScenes)
                    .active(c.interact_scenes),
                tool("places", "tool.interact_places.label", "tool.interact_places.tip", Act::InteractPlaces)
                    .active(c.interact_places)
                    .when(!c.part_editing && !c.shared_hole_editing),
                tool("guide", "tool.interact_guide.label", "tool.interact_guide.tip", Act::InteractGuide)
                    .active(c.interact_guide)
                    .when(!c.part_editing && !c.shared_hole_editing),
                tool("figure", "tool.interact_figures.label", "tool.interact_figures.tip", Act::InteractFigures)
                    .active(c.interact_figures)
                    .when(!c.part_editing && !c.shared_hole_editing),
            ],
        }
    }

    fn cat_transform(&self) -> Category {
        let sel = self.selection().len();
        let gz = |m: GizmoMode| self.core.gizmo_enabled && self.core.gizmo_mode == m;
    Category {
        id: "transform",
        icon: "transform",
        label: "tool.cat.transform.label",
        tip: "tool.cat.transform.tip",
        shows_active: false,
        tools: vec![
            tool("move", "tool.move.label", "tool.move.tip", Act::ToggleGizmo)
                .active(self.core.gizmo_enabled && self.core.gizmo_mode != GizmoMode::Scale),
            tool("align", "tool.align.label", "tool.align.tip", Act::Align)
                .active(self.core.arrange_align)
                .when(sel >= 2),
            tool(
                "smartscale",
                "tool.smartscale.label",
                "tool.smartscale.tip",
                Act::SmartScale,
            )
            .active(self.core.arrange_resize)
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
        let placing = self.core.placing;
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
        shows_active: false,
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
        shows_active: true,
            tools: {
                let mut tools = self.sketch_tools_draw();
                tools.extend(self.sketch_tools_edit());
                tools
            },
        }
    }

    // 草圖工具分繪圖/編輯兩段清單，順序與分隔線位置與原 categories 一致。
    fn sketch_tools_draw(&self) -> Vec<Tool> {
        let sk = self.core.sketch_tool;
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
        let sk = self.core.sketch_tool;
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
        let nurbs_is = |k: NurbsKind| self.core.arrange_nurbs == Some(k);
    Category {
        id: "construct",
        icon: "cat-construct",
        label: "tool.cat.construct.label",
        tip: "tool.cat.construct.tip",
        shows_active: true,
        tools: vec![
            tool(
                "extrude",
                "tool.extrude.label",
                "tool.extrude.tip",
                Act::Extrude,
            )
            .active(self.core.feat_extrude),
            tool(
                "revolve",
                "tool.revolve.label",
                "tool.revolve.tip",
                Act::Revolve,
            )
            .active(self.core.feat_revolve)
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
            tool(
                "extrude",
                "tool.nurbs_pull.label",
                "tool.nurbs_pull.tip",
                Act::Nurbs(NurbsKind::Pull),
            )
            .active(nurbs_is(NurbsKind::Pull)),
        ],
    }
    }

    fn cat_modify(&self) -> Category {
        let nurbs_is = |k: NurbsKind| self.core.arrange_nurbs == Some(k);
        let sel = self.selection().len();
    Category {
        id: "modify",
        icon: "cat-modify",
        label: "tool.cat.modify.label",
        tip: "tool.cat.modify.tip",
        shows_active: true,
        tools: vec![
            tool(
                "pushpull",
                "tool.pushpull.label",
                "tool.pushpull.tip",
                Act::PushPull,
            )
            .active(self.core.feat_face_extrude),
            tool(
                "edgetweak",
                "tool.edgetweak.label",
                "tool.edgetweak.tip",
                Act::EdgeTweak,
            )
            .active(self.core.feat_edge_tweak),
            tool(
                "fillet",
                "tool.fillet.label",
                "tool.fillet.tip",
                Act::Fillet,
            )
            .active(self.core.feat_fillet)
            .sep(),
            tool(
                "chamfer",
                "tool.chamfer.label",
                "tool.chamfer.tip",
                Act::Chamfer,
            )
            .active(self.core.feat_chamfer),
            tool(
                "import",
                "tool.import.label",
                "tool.import.tip",
                Act::MeshToSolid,
            )
            .active(self.core.arrange_mesh),
            tool(
                "edgetweak",
                "tool.nurbs_edit.label",
                "tool.nurbs_edit.tip",
                Act::Nurbs(NurbsKind::Edit),
            )
            .active(nurbs_is(NurbsKind::Edit))
            .when(sel == 1),
            tool("shell", "tool.shell.label", "tool.shell.tip", Act::Shell)
                .active(self.core.feat_shell),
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
            .active(self.core.analysis_section_open),
        ],
    }
    }

    fn cat_pattern(&self) -> Category {
        let pattern_is = |k| self.core.arrange_pattern == Some(k);
    Category {
        id: "pattern",
        icon: "cat-pattern",
        label: "tool.cat.pattern.label",
        tip: "tool.cat.pattern.tip",
        shows_active: false,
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
        let sel = self.selection().len();
        let can_ungroup = sel == 1
            && matches!(
                self.doc().get(&self.selection()[0]),
                Some(doc::SceneNode::Group(_))
            );
        let has_hidden = self.doc().nodes.iter().any(|n| n.hidden());
    Category {
        id: "group",
        icon: "group",
        label: "tool.group.label",
        tip: "tool.cat.group.tip",
        shows_active: false,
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
        let sel = self.selection().len();
    Category {
        id: "combine",
        icon: "combine",
        label: "tool.cat.combine.label",
        tip: "tool.cat.combine.tip",
        shows_active: false,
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
        
    Category {
        id: "text",
        icon: "text",
        label: "tool.text.label",
        tip: "tool.text.tip",
        shows_active: true,
        tools: vec![
            tool("text", "tool.text.label", "tool.text.tip", Act::Text)
                .active(self.core.feat_text || self.core.armed == Some(crate::input::Armed::Text)),
        ],
    }
    }

    fn cat_measure(&self) -> Category {
        let measure_is = |m| self.core.arrange_measure == Some(m);
    Category {
        id: "measure",
        icon: "measure",
        label: "tool.cat.measure.label",
        tip: "tool.cat.measure.tip",
        shows_active: false,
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
                "construct",
                "tool.construct.label",
                "tool.construct.tip",
                Act::Measure(MeasureMode::Construct),
            )
            .active(measure_is(MeasureMode::Construct)),
            tool(
                "construct-angle",
                "tool.construct_angle.label",
                "tool.construct_angle.tip",
                Act::Measure(MeasureMode::ConstructAngle),
            )
            .active(measure_is(MeasureMode::ConstructAngle)),
            tool(
                "measure",
                "tool.contact.label",
                "tool.contact.tip",
                Act::ContactCheck,
            ),
            tool("measure", "tool.deviation.label", "tool.deviation.tip", Act::Deviation)
                .active(self.core.analysis_deviation_open),
        ],
    }
    }

    fn cat_snap(&self) -> Category {
    Category {
        id: "snap",
        icon: "snap",
        label: "tool.snap.label",
        tip: "tool.cat.snap.tip",
        shows_active: false,
        tools: vec![
            tool("snap", "tool.snap.label", "tool.snap.tip", Act::Snap)
                .active(self.core.arrange_snap),
        ],
    }
    }

    fn cat_edit(&self) -> Category {
        let sel = self.selection().len();
        let has_hidden = self.doc().nodes.iter().any(|n| n.hidden());
    Category {
        id: "edit",
        icon: "edit",
        label: "tool.cat.edit.label",
        tip: "tool.cat.edit.tip",
        shows_active: false,
        tools: vec![
            tool("copy", "tool.copy.label", "tool.copy.tip", Act::Copy).when(sel > 0),
            tool("paste", "tool.paste.label", "tool.paste.tip", Act::Paste)
                .when(!self.core.clipboard_empty),
            tool(
                "copy",
                "tool.duplicate.label",
                "tool.duplicate.tip",
                Act::Duplicate,
            )
            .when(
                sel > 0 && !self.core.sketch_active && !self.core.feature_active,
            ),
            tool(
                "select",
                "tool.select_all.label",
                "tool.select_all.tip",
                Act::SelectAll,
            )
            .when(!self.core.sketch_active && !self.core.feature_active),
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
            .active(self.core.mat_picker_open),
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
        shows_active: true,
        tools: vec![
            tool(
                "box",
                "tool.parts_library.label",
                "tool.parts_library.tip",
                Act::PartsLibrary,
            )
            .active(self.core.parts_open)
            .when(!self.core.part_editing && !self.core.shared_hole_editing),
            tool(
                "face-circle",
                "tool.shared_holes.label",
                "tool.shared_holes.tip",
                Act::SharedHoles,
            )
            .active(self.core.shared_open)
            .when(!self.core.shared_hole_editing),
            tool(
                "thread",
                "tool.thread_holes.label",
                "tool.thread_holes.tip",
                Act::ThreadHoles,
            )
            .active(self.core.holes_open)
            .when(!self.core.shared_hole_editing),
            // 0.24.1：第二層不再放「爆炸圖」按鈕，爆炸滑桿仍在物件樹視窗內。
            tool(
                "select",
                "tool.object_tree.label",
                "tool.object_tree.tip",
                Act::ObjectTree,
            )
            .active(self.core.show_exploded),
        ],
    }
    }

}
