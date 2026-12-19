//! P3-A 2D 草圖模式狀態機（圖形繪製、智慧吸附、編修、投影面邊緣與草圖工具條）。//!
//! 邊界：本模組只管編輯中的暫態（工具、草稿點、選取、拖曳預覽），
//! 不直接寫 Doc；點擊與工具列都回傳 action enum，由呼叫端（main/input）
//! 轉成 Command 執行，Undo 邊界因此集中在呼叫端。子檔分工：
//! sketch_session 點擊狀態機、preview 預覽、toolbar 工具列 UI、
//! drag 拖曳求解、constraints 手動約束 UI helper。
//! 型別歸位（解耦第一批）：SketchTool/SketchSession/action enum 在
//! sketch_session，拖曳型別在 drag；本檔只留宣告、重新匯出與測試。

mod constraints;
mod drag;
mod preview;
mod sketch_session;
mod toolbar;

pub(crate) use constraints::{
    applicable_for, build_manual_constraint, constraint_badges, constraint_glyph, constraint_kind,
    constraint_label, constraint_summary, dim_display, dim_field_ui, entity_anchor, entity_by_id,
    mid2, point_ref_pos, ConstraintBadge, CONSTRAINT_KINDS,
};
pub(crate) use drag::{entity_points, point_str};
pub use drag::{SketchDrag, SketchDragEnd, SketchDragKind};
pub use sketch_session::{SketchClickAction, SketchSession, SketchTool, SketchUiAction};

#[cfg(test)]
use geom::sketch_constraints::{EndPoint, PointRef, SketchConstraint};
#[cfg(test)]
use geom::{LengthUnit, SketchEntity};
#[cfg(test)]
use glam::{DMat4, Vec3};
#[cfg(test)]
use i18n::I18n;

#[cfg(test)]
mod constraint_ui_tests {
    use super::*;

    fn line(id: &str, a: [f64; 2], b: [f64; 2]) -> SketchEntity {
        SketchEntity::Line { id: id.into(), a, b }
    }

    fn i18n() -> I18n {
        I18n::with_external_dir("zh-TW", None)
    }

    #[test]
    fn badges_anchor_and_stack_at_shared_corner() {
        // 矩形一角：兩條重合＋一條水平，符號錨點與 stack 序號要錯得開。
        let ents = vec![
            line("e_1", [0.0, 0.0], [20.0, 0.0]),
            line("e_2", [20.0, 0.0], [20.0, 10.0]),
            line("e_3", [20.0, 10.0], [0.0, 10.0]),
        ];
        let cons = vec![
            SketchConstraint::Coincident {
                id: "c1".into(),
                a: PointRef { entity: "e_1".into(), point: EndPoint::End },
                b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
                enabled: true,
            },
            SketchConstraint::Coincident {
                id: "c2".into(),
                a: PointRef { entity: "e_2".into(), point: EndPoint::End },
                b: PointRef { entity: "e_3".into(), point: EndPoint::Start },
                enabled: true,
            },
            SketchConstraint::Horizontal { id: "c3".into(), line: "e_1".into(), enabled: false },
        ];
        let badges = constraint_badges(&ents, &cons, &i18n(), LengthUnit::Mm);
        assert_eq!(badges.len(), 3);
        assert_eq!(badges[0].local, [20.0, 0.0]);
        assert_eq!(badges[0].text, "⊙");
        assert_eq!(badges[0].stack, 0);
        assert_eq!(badges[1].local, [20.0, 10.0]);
        // 水平符號在線中點，停用狀態要帶出來給畫面灰掉。
        assert_eq!(badges[2].local, [10.0, 0.0]);
        assert!(!badges[2].enabled);
    }

    #[test]
    fn badges_stack_same_anchor_and_skip_missing_entity() {
        let ents = vec![line("e_1", [0.0, 0.0], [10.0, 0.0]), line("e_2", [0.0, 5.0], [10.0, 5.0])];
        let cons = vec![
            SketchConstraint::Parallel { id: "p1".into(), a: "e_1".into(), b: "e_2".into(), enabled: true },
            SketchConstraint::Equal { id: "q1".into(), a: "e_1".into(), b: "e_2".into(), enabled: true },
            SketchConstraint::Horizontal { id: "gone".into(), line: "e_99".into(), enabled: true },
        ];
        let badges = constraint_badges(&ents, &cons, &i18n(), LengthUnit::Mm);
        // 成對約束兩個圖元旁各一個；參照遺失的不放。
        assert_eq!(badges.len(), 4);
        assert_eq!(badges.iter().filter(|b| b.constraint_id == "p1").count(), 2);
        // 同錨點（e_1 中點）的第二個符號 stack=1，畫面才錯得開。
        let at_mid: Vec<usize> = badges.iter().filter(|b| b.local == [5.0, 0.0]).map(|b| b.stack).collect();
        assert_eq!(at_mid, vec![0, 1]);
    }

    #[test]
    fn dimension_badges_show_value() {
        let ents = vec![
            line("e_1", [0.0, 0.0], [20.0, 0.0]),
            SketchEntity::Circle { id: "e_2".into(), c: [30.0, 0.0], r: 5.0 },
        ];
        let cons = vec![
            SketchConstraint::Distance {
                id: "d1".into(),
                a: PointRef { entity: "e_1".into(), point: EndPoint::Start },
                b: PointRef { entity: "e_1".into(), point: EndPoint::End },
                value: 20.0,
                enabled: true,
                reference: false,
                axis: geom::DimAxis::Aligned,
            },
            SketchConstraint::Radius { id: "r1".into(), circle: "e_2".into(), value: 5.0, enabled: true, reference: false },
        ];
        let badges = constraint_badges(&ents, &cons, &i18n(), LengthUnit::Mm);
        assert_eq!(badges[0].text, "↔20");
        assert_eq!(badges[0].local, [10.0, 0.0]);
        // v0.24：圓顯示直徑。
        assert_eq!(badges[1].text, "Ø10");
        assert!(badges.iter().all(|b| b.dimension && !b.reference));
        // 參考尺寸顯示目前量到的值、加括號。
        let mut cons = cons;
        cons[0].set_reference(true);
        if let SketchConstraint::Distance { value, .. } = &mut cons[0] {
            *value = 99.0;
        }
        let badges = constraint_badges(&ents, &cons, &i18n(), LengthUnit::Mm);
        assert_eq!(badges[0].text, "(20)");
        assert!(badges[0].reference);
        assert!(constraint_summary(&cons[0], &i18n(), LengthUnit::Mm).ends_with(i18n().t("panel.sketch.reference_suffix")));
    }

    #[test]
    fn drag_edge_stretches_nearer_end_and_drag_endpoint_moves_it() {
        // 兩條相連線段（重合角落）：拖第一條邊的右半段往右 6mm，
        // 終點（較近端）移動、起點固定，邊長 10 -> 16，相鄰邊起點跟著。
        let ents = vec![
            line("e_1", [0.0, 0.0], [10.0, 0.0]),
            line("e_2", [10.0, 0.0], [10.0, 5.0]),
        ];
        let cons = vec![SketchConstraint::Coincident {
            id: "c_1".into(),
            a: PointRef { entity: "e_1".into(), point: EndPoint::End },
            b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
            enabled: true,
        }];
        let mut ss = SketchSession::enter("sk1".into(), 1.0, true);
        ss.snap_enabled = false;
        assert!(ss.drag_start(&ents, [8.0, 0.0], 1.0));
        assert!(matches!(
            ss.drag.as_ref().map(|d| &d.kind),
            Some(SketchDragKind::Edge { moving: EndPoint::End, .. })
        ));
        let toast = ss.drag_move(&cons, [14.0, 3.0], DMat4::IDENTITY, 0.1, false, &i18n());
        assert!(toast.is_none(), "{toast:?}");
        // 預覽：垂直位移不移動線段，邊長只看沿邊分量。
        let preview = ss.drag_preview().unwrap();
        assert!(matches!(&preview[0], SketchEntity::Line { a, b, .. }
            if *a == [0.0, 0.0] && (b[0] - 16.0).abs() < 1e-6 && b[1].abs() < 1e-6));
        assert!(matches!(&preview[1], SketchEntity::Line { a, .. }
            if (a[0] - 16.0).abs() < 1e-6 && a[1].abs() < 1e-6));
        match ss.drag_end(&cons, &i18n()) {
            SketchDragEnd::CommitEdge { entity_id, length, moving } => {
                assert_eq!(entity_id, "e_1");
                assert!((length - 16.0).abs() < 1e-6, "{length}");
                assert_eq!(moving, EndPoint::End);
            }
            other => panic!("應是 CommitEdge，實際 {other:?}"),
        }

        // 拖端點本身：端點到目標、重合夥伴跟著（既有行為回歸）。
        let mut ss = SketchSession::enter("sk1".into(), 1.0, true);
        ss.snap_enabled = false;
        assert!(ss.drag_start(&ents, [10.0, 0.0], 1.0));
        assert!(matches!(
            ss.drag.as_ref().map(|d| &d.kind),
            Some(SketchDragKind::Endpoint(_))
        ));
        assert!(ss.drag_move(&cons, [13.0, 2.0], DMat4::IDENTITY, 0.1, false, &i18n()).is_none());
        match ss.drag_end(&cons, &i18n()) {
            SketchDragEnd::Commit(out) => {
                assert!(matches!(&out[0], SketchEntity::Line { b, .. }
                    if (b[0] - 13.0).abs() < 1e-6 && (b[1] - 2.0).abs() < 1e-6));
                assert!(matches!(&out[1], SketchEntity::Line { a, .. }
                    if (a[0] - 13.0).abs() < 1e-6 && (a[1] - 2.0).abs() < 1e-6));
            }
            other => panic!("應是 Commit，實際 {other:?}"),
        }
    }

    #[test]
    fn enter_existing_sketch_defaults_to_select_with_endpoint_markers() {
        // 回歸：以前進編輯一律矩形工具，端點拖曳／邊長欄位（只在選取
        // 工具）使用者找不到；既有草圖現在預設選取、端點有標記，
        // 空草圖仍預設矩形直接畫。
        assert_eq!(SketchSession::enter("sk1".into(), 1.0, true).tool, SketchTool::Select);
        assert_eq!(SketchSession::enter("sk1".into(), 1.0, false).tool, SketchTool::Rect);
        let ents = vec![
            line("e_1", [0.0, 0.0], [77.0, 0.0]),
            line("e_2", [77.0, 0.0], [77.0, 35.0]),
            SketchEntity::Circle { id: "e_3".into(), c: [10.0, 10.0], r: 5.0 },
        ];
        let ss = SketchSession::enter("sk1".into(), 1.0, true);
        let (mut lines, mut pts, mut dims) = (Vec::new(), Vec::new(), Vec::new());
        ss.build_preview(DMat4::IDENTITY, &ents, &mut lines, &mut pts, &mut dims, &i18n());
        // 兩條線各 2 端點＋圓心 1 點；沒有 hover 也要顯示。
        assert_eq!(pts.len(), 5);
        assert!(pts.iter().any(|m| m.pos == Vec3::new(77.0, 35.0, 0.0)));
        // 畫圖工具不標端點（免得干擾下一個放置點）。
        let mut ss = SketchSession::enter("sk1".into(), 1.0, true);
        ss.set_tool(SketchTool::Rect);
        let (mut lines, mut pts, mut dims) = (Vec::new(), Vec::new(), Vec::new());
        ss.build_preview(DMat4::IDENTITY, &ents, &mut lines, &mut pts, &mut dims, &i18n());
        assert!(pts.is_empty());
    }

    #[test]
    fn constraint_list_defaults_collapsed_and_glyphs_cover_kinds() {
        let ss = SketchSession::enter("sk1".into(), 5.0, false);
        assert!(!ss.show_advanced && !ss.show_inferred);
        assert_eq!(ss.symbol_mode, crate::sketch_dim::SymbolMode::Selected);
        assert!(ss.constraint_popup.is_none());
        for kind in CONSTRAINT_KINDS {
            assert_ne!(constraint_glyph(kind), "？", "kind {kind} 缺符號");
        }
    }
}
