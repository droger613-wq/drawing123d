//! V16 樣式的下方介面：情境工具列、實體邊浮動列、尺寸輸入面板（放置形體／縮放）、
//! 狀態列、訊息浮窗，以及爆炸圖浮動視窗（滑桿＋場景物件樹與屬性）。
//! 版面與文字對齊 V16 `appBase.ts`、`appTools.ts`、`appScale.ts`。

// 邊界：state 放型別、widgets/labels 放共用小件，其餘一檔一個下方介面；
// 對外路徑（crate::panels::*）由下方重新匯出維持，main.rs 不用改。
// context 模式（試點 scale／edge_bar）：面板函式只拿 &mut PanelState
// ＋ &PanelCore 唯讀快照，出口走回傳 action enum 由 App 執行；
// 其餘面板仍 impl App，逐批轉換時 core 欄位才擴充。
mod context_bar;
mod edge_bar;
mod labels;
pub(crate) mod movable;
mod place;
mod scale;
mod state;
mod status;
mod widgets;

pub use state::{PanelState, PlaceKind};
pub(crate) use state::PanelCore;
pub(crate) use labels::node_label;
pub(crate) use state::param_label_key;
pub(crate) use widgets::{bottom_area, hint_text, panel_title};

#[cfg(test)]
mod tests {
    use super::context_bar::{bar_metrics, est_tile_width, is_mesh_node, make_part_target};
    use super::place::placement_transform;
    use doc::SceneNode;
    use geom::{Geom, PrimKind, Transform};
    use glam::{DQuat, DVec3};

    #[test]
    fn bar_metrics_shrink_on_narrow_stage() {
        // 桌機維持原尺寸；窄寬逐級縮 tile／icon／字體
        let wide = bar_metrics(1280.0);
        assert_eq!(
            (wide.tile_min_width, wide.tile_icon, wide.font_size),
            (44.0, 24.0, 12.0)
        );
        let mid = bar_metrics(600.0);
        assert!(mid.tile_min_width < wide.tile_min_width && mid.font_size < wide.font_size);
        let phone = bar_metrics(390.0);
        assert!(phone.tile_min_width < mid.tile_min_width && phone.tile_icon < mid.tile_icon);
        // 手機寬：14 顆 tile 估寬超過可用寬（觸發換行），兩列塞得下
        let total = 14.0 * est_tile_width("匯出3MF", phone.tile_min_width, phone.font_size);
        assert!(
            total > 390.0 - 20.0 && total <= 2.0 * (390.0 - 20.0),
            "total={total}"
        );
        // 桌機寬：同樣顆數不需換行
        let total_wide = 14.0 * est_tile_width("匯出3MF", wide.tile_min_width, wide.font_size);
        assert!(total_wide <= 1280.0 - 20.0);
    }

    #[test]
    fn placement_aligns_up_axis_to_normal() {
        for n in [
            DVec3::Z,
            -DVec3::Z,
            DVec3::X,
            DVec3::new(1.0, 1.0, 0.5).normalize(),
        ] {
            let t = placement_transform(DVec3::new(1.2, 2.7, 3.0), n, 1.0);
            let up = DQuat::from_array(t.q) * DVec3::Z;
            assert!((up - n).length() < 1e-9, "{n:?} -> {up:?}");
        }
        assert_eq!(
            placement_transform(DVec3::new(1.2, 2.7, 0.0), DVec3::Z, 1.0).p,
            [1.0, 3.0, 0.0]
        );
    }

    #[test]
    fn make_part_only_for_single_solid_outside_part_edit() {
        let solid = SceneNode::Solid(doc::SolidNode {
            build: None,
            mark: Default::default(),
            id: "s1".into(),
            name: "方塊 1".into(),
            auto: None,
            t: Transform::default(),
            geom: Geom::Prim {
                kind: PrimKind::Box,
                params: Default::default(),
            },
            color: "#8aa4c2".into(),
            mat: None,
            paints: Vec::new(),
            hidden: false,
            holes: vec![],
            shared_holes: vec![],
            skin: None,
            props: Vec::new(),
        });
        assert_eq!(make_part_target(Some(&solid), false), Some("s1"));
        // 零件編輯中的實體不能再納入一次
        assert_eq!(make_part_target(Some(&solid), true), None);
        // 多選／未選（single 為 None）不顯示
        assert_eq!(make_part_target(None, false), None);
        let group = SceneNode::Group(doc::GroupNode {
            opening: None,
            mark: Default::default(),
            id: "g1".into(),
            name: "群組".into(),
            auto: None,
            t: Transform::default(),
            children: vec![],
            hidden: false,
            rig: None,
            props: Vec::new(),
        });
        assert_eq!(
            make_part_target(Some(&group), false),
            None,
            "群組不能整組變零件"
        );
        let instance = SceneNode::Instance(doc::InstanceNode {
            mark: Default::default(),
            id: "i1".into(),
            name: "零件".into(),
            auto: None,
            t: Transform::default(),
            part_id: "p1".into(),
            color: None,
            hidden: false,
            holes: vec![],
            shared_holes: vec![],
            explode_dir: None,
            explode_dist: None,
            props: Vec::new(),
        });
        assert_eq!(
            make_part_target(Some(&instance), false),
            None,
            "已是零件不能再變零件"
        );
    }

    #[test]
    fn mesh_node_detected_for_context_bar() {
        let mesh = SceneNode::Solid(doc::SolidNode {
            build: None,
            mark: Default::default(),
            id: "m1".into(),
            name: "Mad_Hellbender_baseless_0".into(),
            auto: None,
            t: Transform::default(),
            geom: Geom::Mesh {
                data: String::new(),
                hash: "h".into(),
                name: None,
                uv: None,
            },
            color: "#8aa4c2".into(),
            mat: None,
            paints: Vec::new(),
            hidden: false,
            holes: vec![],
            shared_holes: vec![],
            skin: None,
            props: Vec::new(),
        });
        assert!(is_mesh_node(Some(&mesh)), "STL 網格體要走下方情境功能表");
        assert!(!is_mesh_node(None));
        // 網格不能直接變零件：情境列「變零件」灰顯不可點，先網格轉實體
        assert_eq!(
            make_part_target(Some(&mesh), false),
            None,
            "網格變零件不可點"
        );
    }
}
