//! P3-A 2D 草圖模式狀態機（圖形繪製、智慧吸附、編修、投影面邊緣與草圖工具條）。//!
//! 邊界：本模組只管編輯中的暫態（工具、草稿點、選取、拖曳預覽），
//! 不直接寫 Doc；點擊與工具列都回傳 action enum，由呼叫端（main/input）
//! 轉成 Command 執行，Undo 邊界因此集中在呼叫端。子檔分工：
//! sketch_session 點擊狀態機、preview 預覽、toolbar 工具列 UI、
//! drag 拖曳求解、constraints 手動約束 UI helper。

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

use geom::sketch::{entity_id};
use geom::sketch_constraints::{EndPoint, PointRef, SketchConstraint};
use geom::{LengthUnit, SketchEntity};
use i18n::I18n;
use glam::{DMat4, Vec3};
use viewport::subpick::{SketchSnapHit};

/// 2D 草圖模式可用繪製／編修工具。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchTool {
    Select,
    /// 智慧尺寸（v0.24，快速鍵 D）：點到什麼就量什麼，見 `sketch_dim.rs`。
    Dimension,
    Rect,
    Circle,
    Polyline,
    Arc3,
    ArcCenter,
    Polygon,
    Ellipse,
    Spline,
    Trim,
    Extend,
    Fillet,
    Offset,
    Project,
}

impl SketchTool {
    pub fn display_name(self, i18n: &I18n) -> &str {
        match self {
            Self::Select => i18n.t("panel.sketch.tool_select"),
            Self::Dimension => i18n.t("panel.sketch.tool_dimension"),
            Self::Rect => i18n.t("panel.sketch.tool_rect"),
            Self::Circle => i18n.t("panel.sketch.tool_circle"),
            Self::Polyline => i18n.t("panel.sketch.tool_polyline"),
            Self::Arc3 => i18n.t("panel.sketch.tool_arc3"),
            Self::ArcCenter => i18n.t("panel.sketch.tool_arc_center"),
            Self::Polygon => i18n.t("panel.sketch.tool_polygon"),
            Self::Ellipse => i18n.t("panel.sketch.tool_ellipse"),
            Self::Spline => i18n.t("panel.sketch.tool_spline"),
            Self::Trim => i18n.t("panel.sketch.tool_trim"),
            Self::Extend => i18n.t("panel.sketch.tool_extend"),
            Self::Fillet => i18n.t("panel.sketch.tool_fillet"),
            Self::Offset => i18n.t("panel.sketch.offset"),
            Self::Project => i18n.t("panel.sketch.tool_project"),
        }
    }

    pub fn hint(self, step: usize, i18n: &I18n) -> &str {
        match self {
            Self::Select => i18n.t("panel.sketch.hint_select"),
            Self::Dimension => {
                if step == 0 { i18n.t("panel.sketch.hint_dimension") } else { i18n.t("panel.sketch.hint_dimension_second") }
            }
            Self::Rect => {
                if step == 0 { i18n.t("panel.sketch.hint_rect_first") } else { i18n.t("panel.sketch.hint_rect_second") }
            }
            Self::Circle => {
                if step == 0 { i18n.t("panel.sketch.hint_circle_center") } else { i18n.t("panel.sketch.hint_circle_radius") }
            }
            Self::Polyline => {
                if step == 0 { i18n.t("panel.sketch.hint_polyline_start") } else { i18n.t("panel.sketch.hint_polyline_next") }
            }
            Self::Arc3 => match step {
                0 => i18n.t("panel.sketch.hint_arc3_start"),
                1 => i18n.t("panel.sketch.hint_arc3_mid"),
                _ => i18n.t("panel.sketch.hint_arc3_end"),
            },
            Self::ArcCenter => match step {
                0 => i18n.t("panel.sketch.hint_arcc_center"),
                1 => i18n.t("panel.sketch.hint_arcc_start"),
                _ => i18n.t("panel.sketch.hint_arcc_end"),
            },
            Self::Polygon => {
                if step == 0 { i18n.t("panel.sketch.hint_polygon_center") } else { i18n.t("panel.sketch.hint_polygon_vertex") }
            }
            Self::Ellipse => match step {
                0 => i18n.t("panel.sketch.hint_ellipse_center"),
                1 => i18n.t("panel.sketch.hint_ellipse_axis"),
                _ => i18n.t("panel.sketch.hint_ellipse_minor"),
            },
            Self::Spline => {
                if step == 0 { i18n.t("panel.sketch.hint_spline_start") } else { i18n.t("panel.sketch.hint_spline_next") }
            }
            Self::Trim => i18n.t("panel.sketch.hint_trim"),
            Self::Extend => i18n.t("panel.sketch.hint_extend"),
            Self::Fillet => i18n.t("panel.sketch.hint_fillet"),
            Self::Offset => {
                if step == 0 { i18n.t("panel.sketch.hint_offset_pick") } else { i18n.t("panel.sketch.hint_offset_side") }
            }
            Self::Project => i18n.t("panel.sketch.hint_project"),
        }
    }
}

/// 滑鼠點擊草圖後的動作結果。
pub enum SketchClickAction {
    None,
    UpdateEntities(Vec<SketchEntity>, String),
    /// 圖元已更新，並附上自動產生的約束（v0.18 Stage 3）：呼叫端先寫圖元，
    /// 再逐條發 `Command::AddConstraint`（失敗的那條 toast 後跳過）。
    UpdateEntitiesWithConstraints(Vec<SketchEntity>, Vec<SketchConstraint>, String),
    RequestProjectFace,
    Msg(String),
    Err(String),
}

/// 草圖浮動工具列回傳動作。
pub enum SketchUiAction {
    None,
    AlignView,
    Finish,
    StartExtrude,
    StartRevolve,
    /// 手動加一條約束（工具列依選取組合產生，見 `SketchConstraint::applicable`）。
    AddConstraint(SketchConstraint),
    /// 刪除一條約束（點約束清單旁的 ✕）。
    RemoveConstraint(String),
    /// 改驅動尺寸的值（工具列的尺寸欄位；Angle 傳弧度，UI 顯示度）。
    UpdateDimension { constraint_id: String, value: f64 },
    /// 啟用／停用單一約束（約束清單每列的 checkbox）。
    SetConstraintEnabled { constraint_id: String, enabled: bool },
    /// 草圖智慧縮放（v0.21.1）：結束編輯、選取這張草圖、開智慧縮放。
    SmartScale,
    /// 邊長輸入（選取線段後工具列的邊長欄位）：起點固定、終點沿邊移動。
    StretchEdge { entity_id: String, length: f64 },
    /// 尺寸在驅動／參考之間切換（v0.24）。
    SetReference { constraint_id: String, reference: bool },
    /// 過度約束時「改用它」：停用 `disable`，再加 `constraint`（v0.24，單筆 Undo）。
    AddConstraintReplacing { constraint: SketchConstraint, disable: Vec<String> },
}

/// 單次進入 2D 草圖編輯的狀態。
pub struct SketchSession {
    pub sketch_id: String,
    pub tool: SketchTool,
    pub draft_pts: Vec<[f64; 2]>,
    pub hovered_entity_id: Option<String>,
    pub selected_entity_id: Option<String>,
    /// 多選的圖元 id（v0.18 Stage 4 手動約束用；單選時只有一個元素）。
    /// `selected_entity_id` 保留為最後一次選到的圖元（渲染著色沿用它）。
    pub selected_entity_ids: Vec<String>,
    /// 各尺寸約束的輸入框文字（key 是約束 id；Angle 存度，寫入時再轉弧度）。
    pub dim_bufs: std::collections::HashMap<String, String>,
    pub hover_snap: Option<SketchSnapHit>,
    pub polygon_sides: usize,
    pub poly_buf: String,
    pub fillet_radius: f64,
    pub fillet_buf: String,
    pub offset_dist: f64,
    pub offset_buf: String,
    pub offset_pending_id: Option<String>,
    pub snap_enabled: bool,
    pub grid_step_mm: f64,
    /// 目前顯示單位（0.26.0）：長度 buffer 為此單位字串，數值永遠是 mm。
    pub unit: LengthUnit,
    /// v0.18 Stage 5：進行中的草圖拖曳（端點／本體）。拖曳中間態只存在這裡
    /// （`last_good` 當預覽），不寫 doc、不進 Session，undo 歷史不受影響。
    pub drag: Option<SketchDrag>,
    /// 點草圖上的約束符號後開啟的小窗對應的約束 id（停用／啟用／刪除／改尺寸）。
    pub constraint_popup: Option<String>,
    /// 邊長輸入框文字與它對應的線段 id（選取換線段或邊長被拖曳改掉時，
    /// 未聚焦就同步成目前邊長，見工具列邊長列）。
    pub edge_len_buf: String,
    pub edge_len_id: Option<String>,
    /// 智慧尺寸（v0.24）：點了第一個點、等第二個點。
    pub dim_first: Option<PointRef>,
    /// 智慧尺寸（v0.24）：已決定量什麼、等輸入值的尺寸（圖上的輸入框）。
    pub pending_dim: Option<crate::sketch_dim::PendingDim>,
    /// 約束符號顯示模式（v0.24：只看選取／全部／隱藏）。
    pub symbol_mode: crate::sketch_dim::SymbolMode,
    /// 「進階約束」展開區（全部約束種類＋約束清單）。
    pub show_advanced: bool,
    /// 「推斷的關係 N 條」展開。
    pub show_inferred: bool,
    /// 約束診斷快取（key 是圖元＋約束的雜湊），每幀由 `refresh_diag` 更新。
    pub diag: Option<(u64, geom::sketch_diagnosis::SketchDiagnosis)>,
    id_seq: u64,
}

// ---------------------------------------------------------------------------
// Stage 5 拖動求解（v0.18）：拖端點即時求解（選 2）＋拖本體放開時求解（選 3）
// ---------------------------------------------------------------------------

/// 拖曳的三種手勢：抓端點（即時求解）、抓線段邊拉伸、抓其他圖元本體平移。
#[derive(Clone, Debug)]
pub enum SketchDragKind {
    /// 拖某個可參照點（Line 端點、Circle／Arc 圓心、Arc 端點）。
    Endpoint(PointRef),
    /// 拖線段本體沿邊方向拉伸：抓取點較近的那端移動、另一端固定，
    /// 邊長隨拖曳的沿邊位移增減（垂直位移不移動線段）。
    Edge { entity_id: String, moving: EndPoint },
    /// 拖某個圖元本體（非端點、非線段），整顆平移。
    Body { entity_id: String },
}

/// 一次草圖拖曳的狀態。`backup` 是拖動前的圖元（undo 一次回到這裡）；
/// `last_good` 是目前預覽／上一個求解收斂的狀態（端點拖曳每步都解過，
/// 本體拖曳放開前只是平移後的預覽、還沒解過）。
#[derive(Clone, Debug)]
pub struct SketchDrag {
    pub kind: SketchDragKind,
    pub backup: Vec<SketchEntity>,
    pub last_good: Vec<SketchEntity>,
    pub start_local: [f64; 2],
    /// 本體拖曳的吸附錨點（拖動起點對應的參考點）：抓到被拖圖元的端點／
    /// 圓心／中點就用那個點，否則就是抓取點本身（`start_local`）。拖曳中錨點
    /// 的當前位置（`body_anchor + 總位移`）過吸附，位移量以吸附後的差值為準。
    /// 端點拖曳不用這個欄位（填 `start_local` 佔位）。
    pub body_anchor: [f64; 2],
    /// 同一次拖曳內求解失敗的 toast 只跳一次（成功一步後重置，可再跳）。
    pub failed_toast_shown: bool,
}

/// 拖曳放開時的結果：只有 `Commit` 需要寫一個 Command。
#[derive(Clone, Debug)]
pub enum SketchDragEnd {
    /// 沒動（或拖回原位），什麼都不寫。
    NoChange,
    /// 寫這一組圖元（一個 `Command::SetSketchEntities`，undo 一次回到拖動前）。
    Commit(Vec<SketchEntity>),
    /// 邊拉伸放開：寫一個 `Command::StretchSketchEdge`（圖元＋尺寸約束
    /// 同步一起寫、undo 一次回到拖動前），邊長以預覽的最終長度為準。
    CommitEdge { entity_id: String, length: f64, moving: EndPoint },
    /// 放開時求解失敗：已還原拖動前狀態，附 toast 文字。
    Failed(String),
}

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
