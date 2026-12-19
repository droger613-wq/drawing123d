//! 物體名稱與圖示的顯示對應：自動名稱走翻譯、改過的名稱照原樣。

use doc::SceneNode;
use geom::{Geom, PrimKind};
use i18n::I18n;

/// 物體名稱的顯示文字：自動產生的名稱依目前語系查翻譯，匯入或改過的名稱照原樣顯示。
/// （零件庫／共用孔／孔規格名稱是建立當下語言的純文字，不走這裡。）
pub(crate) fn node_label(node: &SceneNode, i18n: &I18n) -> String {
    match node.auto() {
        Some(a) => format!("{} {}", i18n.t(&a.key), a.index),
        None => node.name().to_owned(),
    }
}

// 圖示與種類文字的對應集中一處，情境列與物件樹共用，
// 新增幾何種類時只改這裡。
pub(super) fn node_icon<'a>(node: &SceneNode, i18n: &'a I18n) -> (&'static str, &'a str) {
    match node {
        SceneNode::Group(_) => ("group", i18n.t("panel.node.group")),
        SceneNode::Assembly(_) => ("import", i18n.t("panel.assembly.kind")),
        SceneNode::Instance(_) => ("import", i18n.t("panel.kind.instance")),
        SceneNode::Sketch(sk) if sk.face_contours.is_some() => {
            ("face-rect", i18n.t("panel.node.face2d"))
        }
        SceneNode::Sketch(_) => ("sk-rect", i18n.t("panel.node.sketch")),
        SceneNode::Solid(s) => match &s.geom {
            // 基本形體名稱改由翻譯檔提供（與工具列同一組 key），不用 geom 寫死的中文
            Geom::Prim { kind, .. } => (prim_icon(*kind), i18n.t(crate::chrome::prim_key(*kind))),
            Geom::Bool { op, .. } => (
                match op {
                    geom::BoolOp::Union => "union",
                    geom::BoolOp::Cut => "cut",
                    geom::BoolOp::Common => "common",
                },
                i18n.t("panel.node.solid"),
            ),
            Geom::Extrude { .. } => ("extrude", i18n.t("panel.node.extrude")),
            Geom::Revolve { .. } => ("revolve", i18n.t("panel.node.revolve")),
            Geom::FaceExtrude { .. } => ("pushpull", i18n.t("panel.node.pushpull")),
            Geom::Fillet { .. } => ("fillet", i18n.t("panel.node.fillet")),
            Geom::Chamfer { .. } => ("chamfer", i18n.t("panel.node.chamfer")),
            Geom::Shell { .. } => ("shell", i18n.t("panel.node.shell")),
            Geom::EdgeTweak { .. } => ("edgetweak", i18n.t("panel.node.edgetweak")),
            Geom::TextExtrude { .. } => ("extrude", i18n.t("panel.node.text_extrude")),
            Geom::Nurbs { .. } => ("extrude", i18n.t("panel.node.nurbs")),
            Geom::Imported { .. } => ("import", i18n.t("panel.node.imported")),
            Geom::Mesh { .. } => ("stl", i18n.t("panel.node.mesh")),
        },
    }
}

pub(super) fn prim_icon(kind: PrimKind) -> &'static str {
    match kind {
        PrimKind::Box => "box",
        PrimKind::Sphere => "sphere",
        PrimKind::Cylinder => "cylinder",
        PrimKind::Cone => "cone",
        PrimKind::Torus => "torus",
        PrimKind::Wedge => "wedge",
        PrimKind::Prism => "prism",
        PrimKind::Pyramid => "pyramid",
        PrimKind::Hemisphere => "hemisphere",
        PrimKind::Thread => "thread",
    }
}
