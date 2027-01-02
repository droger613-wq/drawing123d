//! 建築CAD模式的入口編排：選單列與左側工具列各放哪些工具。
//!
//! 工具的名稱、圖示、可用狀態都來自 `catalog` 的同一份目錄，這裡只排位置；
//! 工業CAD模式的每個工具在選單列都要找得到，由本檔測試守住。

use super::catalog::{Tool, tool};
use super::menus::FILE_ITEMS;
use super::{Act, ChromeCtx};
use crate::app::build_stand_ui::StandKind;
use crate::app::build_ui::DrawKind;
use crate::input::{Armed, with_shortcut};
use crate::measure_ctrl::MeasureMode;
use crate::nurbs_ctrl::NurbsKind;
use crate::pattern_ctrl::PatKind;
use crate::sketch_ctrl::SketchTool;
use geom::build::OpeningKind;
use geom::face_prim::FacePrimKind;
use geom::{BoolOp, PrimKind};
use viewport::gizmo::GizmoMode;
use viewport_egui::NavMode;

/// 選單或工具列上的一項。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Item {
    Act(Act),
    Sep,
    /// 子選單：圖示、名稱 key、內容。
    Sub(&'static str, &'static str, &'static [Item]),
    // 以下不是工具，是顯示設定或沒有對應 Act 的動作
    DisplayModes,
    RenderSettings,
    Grid,
    SnapOn,
    GeomSnap,
    PickFilter,
    /// 顏色快選（工業CAD模式的 `Act::ColorMenu`）。
    Palette,
    FitAll,
    Screenshot,
    Explode,
    Tray,
    UpdateCheck,
    AllTools,
}

use Item::{Act as A, Sep, Sub};

/// 選單列：名稱 key 與內容，由左到右。
pub(super) const MENUS: [(&str, &[Item]); 8] = [
    ("menu.bar.file", &[
        A(Act::NewDoc), A(Act::Open), A(Act::Save), A(Act::SaveAs), Sep,
        A(Act::Import), A(Act::Export), Item::Screenshot,
    ]),
    ("menu.bar.edit", &[
        A(Act::Undo), A(Act::Redo), Sep,
        A(Act::Copy), A(Act::Paste), A(Act::Duplicate), A(Act::Delete), A(Act::SelectAll), Sep,
        A(Act::Group), A(Act::Ungroup), Sep,
        A(Act::Hide), A(Act::ShowAll),
    ]),
    ("menu.bar.view", &[
        Item::DisplayModes, Item::RenderSettings, Sep,
        Item::Grid, Item::SnapOn, Item::GeomSnap, Item::PickFilter,
    ]),
    ("menu.bar.camera", &[
        A(Act::Nav(NavMode::Orbit)), A(Act::Nav(NavMode::Pan)), A(Act::Nav(NavMode::Zoom)), Item::FitAll,
    ]),
    ("menu.bar.draw", &[
        A(Act::Sketch(SketchTool::Polyline)), A(Act::Sketch(SketchTool::Rect)), A(Act::Sketch(SketchTool::Circle)),
        A(Act::Sketch(SketchTool::ArcCenter)), A(Act::Sketch(SketchTool::Arc3)), A(Act::Sketch(SketchTool::Ellipse)),
        A(Act::Sketch(SketchTool::Polygon)), A(Act::Sketch(SketchTool::Spline)), Sep,
        A(Act::Sketch(SketchTool::Offset)), A(Act::Sketch(SketchTool::Fillet)), A(Act::Sketch(SketchTool::Trim)),
        A(Act::Sketch(SketchTool::Extend)), A(Act::Sketch(SketchTool::Project)), Sep,
        A(Act::Text),
        Sub("wall", "tool.cat.build.label", &[
            A(Act::Build(DrawKind::Wall)), A(Act::Build(DrawKind::Slab)),
            A(Act::Opening(OpeningKind::Door)), A(Act::Opening(OpeningKind::Window)),
            A(Act::Stand(StandKind::Stairs)), A(Act::Stand(StandKind::Roof)),
            A(Act::Components),
        ]),
        Sub("face-rect", "menu.bar.sub_faces", &[
            A(Act::Face(FacePrimKind::Rect)), A(Act::Face(FacePrimKind::Circle)),
            A(Act::Face(FacePrimKind::Ellipse)), A(Act::Face(FacePrimKind::Polygon)),
        ]),
        Sub("box", "tool.cat.prim.label", &[
            A(Act::Prim(PrimKind::Box)), A(Act::Prim(PrimKind::Sphere)), A(Act::Prim(PrimKind::Cylinder)),
            A(Act::Prim(PrimKind::Cone)), A(Act::Prim(PrimKind::Torus)), A(Act::Prim(PrimKind::Wedge)),
            A(Act::Prim(PrimKind::Prism)), A(Act::Prim(PrimKind::Pyramid)), A(Act::Prim(PrimKind::Hemisphere)),
            A(Act::Prim(PrimKind::Thread)),
        ]),
    ]),
    ("menu.bar.tools", &[
        A(Act::SelectTool), A(Act::Erase), A(Act::Paint), Item::Palette, Sep,
        A(Act::PushPull), A(Act::Extrude), A(Act::Revolve),
        Sub("cat-construct", "menu.bar.sub_surfaces", &[
            A(Act::Nurbs(NurbsKind::Loft)), A(Act::Nurbs(NurbsKind::Revolve)), A(Act::Nurbs(NurbsKind::Sweep)),
        ]),
        Sub("cat-modify", "tool.cat.modify.label", &[
            A(Act::Fillet), A(Act::Chamfer), A(Act::Shell), A(Act::EdgeTweak), A(Act::Nurbs(NurbsKind::Edit)), Sep,
            A(Act::MeshToSolid), A(Act::MeshModeling),
        ]),
        Sep,
        A(Act::MoveGizmo), A(Act::RotateGizmo), A(Act::ToggleGizmo), A(Act::ScaleGizmo), A(Act::SmartScale),
        A(Act::Align), A(Act::Snap), Sep,
        Sub("cat-pattern", "tool.cat.pattern.label", &[
            A(Act::Pattern(PatKind::Rect)), A(Act::Pattern(PatKind::Circ)),
            A(Act::Pattern(PatKind::Path)), A(Act::Pattern(PatKind::Mirror)),
        ]),
        Sub("combine", "tool.cat.combine.label", &[
            A(Act::Boolean(BoolOp::Union)), A(Act::Boolean(BoolOp::Cut)), A(Act::Boolean(BoolOp::Common)),
        ]),
        Sub("measure", "tool.cat.measure.label", &[
            A(Act::Measure(MeasureMode::Measure)), A(Act::Measure(MeasureMode::Dim)),
            A(Act::Measure(MeasureMode::Radius)), A(Act::Measure(MeasureMode::Angle)),
            A(Act::Measure(MeasureMode::Note)), Sep,
            A(Act::Measure(MeasureMode::Construct)), A(Act::Measure(MeasureMode::ConstructAngle)),
        ]),
        Sub("section", "menu.bar.sub_inspect", &[
            A(Act::SectionQuery), A(Act::SheetEditor), A(Act::ContactCheck), A(Act::Deviation),
        ]),
    ]),
    ("menu.bar.window", &[
        Item::Tray, Sep,
        A(Act::Material), A(Act::ObjectTree), A(Act::Components), A(Act::PartsLibrary), A(Act::SharedHoles), A(Act::ThreadHoles), Sep,
        Item::Explode, A(Act::Animation),
        Sub("interact", "tool.cat.interact.label", &[A(Act::InteractNodes), A(Act::InteractTrack), A(Act::InteractBlocks), A(Act::InteractCamera), A(Act::InteractScenes), A(Act::InteractPlaces), A(Act::InteractGuide), A(Act::InteractFigures)]), A(Act::AiPanel),
    ]),
    ("menu.bar.help", &[A(Act::Help), Item::UpdateCheck]),
];

/// 左側工具列：每組之間一條分隔線，兩欄由左到右、由上到下。
pub(super) const TOOLBAR: [&[Item]; 8] = [
    &[A(Act::Undo), A(Act::Redo)],
    &[A(Act::SelectTool), A(Act::Erase)],
    &[
        A(Act::Sketch(SketchTool::Polyline)), A(Act::Sketch(SketchTool::Rect)),
        A(Act::Sketch(SketchTool::Circle)), A(Act::Sketch(SketchTool::ArcCenter)),
    ],
    &[
        A(Act::PushPull), A(Act::Sketch(SketchTool::Offset)),
        A(Act::MoveGizmo), A(Act::RotateGizmo), A(Act::ScaleGizmo),
    ],
    &[
        A(Act::Measure(MeasureMode::Measure)), A(Act::Paint),
        A(Act::Measure(MeasureMode::Construct)), A(Act::Measure(MeasureMode::ConstructAngle)),
    ],
    &[A(Act::Nav(NavMode::Orbit)), A(Act::Nav(NavMode::Pan)), A(Act::Nav(NavMode::Zoom)), Item::FitAll],
    &[
        A(Act::Build(DrawKind::Wall)), A(Act::Build(DrawKind::Slab)),
        A(Act::Opening(OpeningKind::Door)), A(Act::Opening(OpeningKind::Window)),
        A(Act::Stand(StandKind::Stairs)), A(Act::Stand(StandKind::Roof)),
        A(Act::Components),
    ],
    &[Item::AllTools, A(Act::AiPanel), A(Act::Animation), A(Act::InteractNodes)],
];

/// 待選工具對應的入口，讓按下的工具在等待點選時就亮著。
fn armed_act(armed: Armed) -> Option<Act> {
    Some(match armed {
        Armed::Extrude => Act::Extrude,
        Armed::PushPull => Act::PushPull,
        Armed::Revolve => Act::Revolve,
        Armed::EdgeTweak => Act::EdgeTweak,
        Armed::Fillet => Act::Fillet,
        Armed::Chamfer => Act::Chamfer,
        Armed::Shell => Act::Shell,
        Armed::Text => Act::Text,
        Armed::SketchPlane(t) => Act::Sketch(t),
        Armed::Erase => Act::Erase,
        Armed::Paint => Act::Paint,
        Armed::Opening(kind) => Act::Opening(kind),
        Armed::Stand(kind) => Act::Stand(kind),
        Armed::Component(_) => Act::Components,
    })
}

impl ChromeCtx<'_> {
    /// 所有工具：分類目錄加上建築CAD模式才有單獨入口的。
    pub(super) fn arch_tools(&self) -> Vec<Tool> {
        let mut tools: Vec<Tool> = self.categories().into_iter().flat_map(|c| c.tools).collect();
        let c = &self.core;
        let gizmo = |m| c.gizmo_enabled && c.gizmo_mode == m;
        let nav = |m| self.state.nav == Some(m);
        let idle = c.armed.is_none()
            && self.state.nav.is_none()
            && !c.arrange_open
            && !c.feature_active
            && !c.gizmo_enabled
            && c.placing.is_none()
            && c.sketch_tool.is_none_or(|t| t == SketchTool::Select);
        let mut extra: Vec<Tool> = FILE_ITEMS.iter().map(|&(icon, label, act)| tool(icon, label, label, act)).collect();
        extra.extend([
            tool("undo", "menu.edit.undo", "tool.undo.tip", Act::Undo).when(c.can_undo),
            tool("redo", "menu.edit.redo", "tool.redo.tip", Act::Redo).when(c.can_redo),
            tool("select", "tool.pointer.label", "tool.pointer.tip", Act::SelectTool).active(idle),
            tool("eraser", "tool.eraser.label", "tool.eraser.tip", Act::Erase),
            tool("material", "tool.paint.label", "tool.paint.tip", Act::Paint),
            tool("move", "tool.move_only.label", "tool.move_only.tip", Act::MoveGizmo).active(gizmo(GizmoMode::Move)),
            tool("rotate", "tool.rotate_only.label", "tool.rotate_only.tip", Act::RotateGizmo)
                .active(gizmo(GizmoMode::Rotate)),
            tool("orbit", "tool.nav_orbit.label", "tool.nav_orbit.tip", Act::Nav(NavMode::Orbit))
                .active(nav(NavMode::Orbit)),
            tool("pan", "tool.nav_pan.label", "tool.nav_pan.tip", Act::Nav(NavMode::Pan)).active(nav(NavMode::Pan)),
            tool("zoom", "tool.nav_zoom.label", "tool.nav_zoom.tip", Act::Nav(NavMode::Zoom)).active(nav(NavMode::Zoom)),
            tool("help", "tool.help.label", "tool.help.tip", Act::Help).active(self.state.help_open),
            tool("ai-draw", "tool.ai.label", "tool.ai.tip", Act::AiPanel).active(c.ai_open),
        ]);
        if c.anim_locked {
            for t in &mut extra {
                t.enabled &= t.act.allowed_in_anim();
            }
        }
        extra.push(
            tool("motion", "tool.animation.label", "tool.animation.tip", Act::Animation)
                .active(c.anim_mode)
                .when(!c.part_editing && !c.shared_hole_editing),
        );
        tools.extend(extra);
        let waiting = c.armed.and_then(armed_act);
        for t in &mut tools {
            t.active |= waiting == Some(t.act);
            // 單獨的移動或旋轉亮著時，合併的那個不跟著亮
            if t.act == Act::ToggleGizmo {
                t.active = c.gizmo_enabled && c.gizmo_mode == GizmoMode::Combined;
            }
        }
        tools
    }

    /// 滑鼠提示：名稱與快速鍵一行，說明一行；灰顯時改說明原因。
    pub(super) fn arch_tip(&self, t: &Tool) -> String {
        let label = with_shortcut(self.core.profile, t.act, self.i18n().t(t.label), self.i18n());
        let tip = if self.core.anim_locked && !t.enabled { "tool.animation.blocked_tip" } else { t.tip };
        if tip == t.label { label } else { format!("{label}\n{}", self.i18n().t(tip)) }
    }
}

#[cfg(test)]
pub(super) fn menu_acts() -> Vec<Act> {
    fn walk(items: &[Item], out: &mut Vec<Act>) {
        for item in items {
            match item {
                Item::Act(act) => out.push(*act),
                Item::Palette => out.push(Act::ColorMenu),
                Item::Sub(_, _, items) => walk(items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    MENUS.iter().for_each(|(_, items)| walk(items, &mut out));
    out
}
