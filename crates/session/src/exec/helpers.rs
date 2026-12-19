//! exec 各領域共用的輔助函式。
use doc::{Doc, SceneNode};
use geom::face_prim::FacePrimKind;
use geom::{BoolOp, Geom, PrimKind, Transform};
use crate::command::*;

/// 基本形體的自動名稱翻譯 key（與工具列文字同一組 key，切換語系時名稱跟著變）。
/// 真牙型退回底孔／只切前段的提示後綴（以全形分號串在操作訊息後，
/// core_msg 逐句翻譯）；完整切真牙時為空字串。
pub(crate) fn thread_notice_suffix(spec: &doc::HoleSpec, depth: Option<f64>) -> String {
    spec.thread_notice(depth)
        .map(|n| format!("；{n}"))
        .unwrap_or_default()
}

pub(crate) fn prim_name_key(kind: PrimKind) -> &'static str {
    match kind {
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

/// 平面基本形體的自動名稱翻譯 key。
pub(crate) fn face_name_key(kind: FacePrimKind) -> &'static str {
    match kind {
        FacePrimKind::Rect => "tool.face_rect.label",
        FacePrimKind::Circle => "tool.face_circle.label",
        FacePrimKind::Ellipse => "tool.face_ellipse.label",
        FacePrimKind::Polygon => "tool.face_polygon.label",
    }
}

pub(crate) fn commit_sketch_feature_solid(
    doc: &mut Doc,
    geom: Geom,
    world_t: Transform,
    host_id: Option<&str>,
    mode: FeatureBoolMode,
    dist_for_auto: f64,
    base_name: &str,
    name_key: &str,
) -> Result<(String, Option<BoolOp>), String> {
    let valid_host = host_id.filter(|hid| matches!(doc.get(hid), Some(SceneNode::Solid(_))));
    let eff = mode.resolve(dist_for_auto, valid_host.is_some());
    if let Some(op) = eff {
        let Some(hid) = valid_host else {
            // host 是組裝／零件庫 Instance 時指路，不要只說找不到實體
            let host_is_instance = host_id.is_some_and(|hid| {
                matches!(
                    doc.find(hid),
                    Some(SceneNode::Instance(_) | SceneNode::Assembly(_))
                ) || doc
                    .flatten(true)
                    .iter()
                    .any(|f| f.id == hid && f.instance_id.is_some())
            });
            if host_is_instance {
                return Err("草圖的主體是組裝實例／零件，不能直接套用布林特徵：打螺孔請改用命名螺紋孔規格，改形狀請到零件庫編輯零件幾何".into());
            }
            return Err(format!(
                "沒有可以{}的實體：請把草圖放在實體的面上，或改用「新建實體」",
                op.display_name()
            ));
        };
        let mut tmp = doc.clone();
        let target_color = match tmp.get(hid) {
            Some(SceneNode::Solid(s)) => s.color.clone(),
            _ => doc::DEFAULT_COLOR.to_owned(),
        };
        let nid = tmp.add_solid(geom, world_t, base_name, Some(&target_color));
        let (bool_geom, bool_t, color, mat) = tmp.make_boolean(op, &[hid.to_owned(), nid])?;
        let res_id = doc.commit_boolean(op, &[hid.to_owned()], bool_geom, bool_t, color, mat);
        Ok((res_id, Some(op)))
    } else {
        Ok((
            doc.add_auto_solid(geom, world_t, name_key, base_name, None),
            None,
        ))
    }
}

pub(crate) fn apply_solid_feature(
    doc: &mut Doc,
    id: &str,
    build: impl FnOnce(Geom) -> Result<Geom, String>,
) -> Result<String, String> {
    let base = match doc.find(id) {
        Some(SceneNode::Solid(sol)) => {
            if matches!(sol.geom, Geom::Mesh { .. }) {
                return Err(
                    "網格物件無法直接套用 B-rep 特徵，請先用「修改」→「網格轉實體」".into(),
                );
            }
            sol.geom.clone()
        }
        Some(SceneNode::Instance(_)) | Some(SceneNode::Assembly(_)) => {
            return Err("組裝實例／零件不能直接套用此特徵，請先納入零件庫，再到零件庫編輯零件幾何（全部零件一起更新）".into());
        }
        _ => {
            // 組裝內實例 id 不在節點樹上（flatten 才展開），也要給同樣明確的提示，
            // 不要誤報找不到端點／實體。
            if doc
                .flatten(true)
                .iter()
                .any(|f| f.id == id && f.instance_id.is_some())
            {
                return Err("組裝實例／零件不能直接套用此特徵，請先納入零件庫，再到零件庫編輯零件幾何（全部零件一起更新）".into());
            }
            return Err("找不到可編輯的實體物件".into());
        }
    };
    let next_geom = build(base)?;
    if !doc.replace_geom(id, next_geom) {
        return Err("更新實體特徵失敗".into());
    }
    Ok(id.to_owned())
}

/// 爆炸百分比的狀態訊息（0% 講「歸位」，其餘講百分比）。
pub(crate) fn explode_msg(percent: f64) -> String {
    if percent <= 0.0 {
        "已歸位（爆炸 0%）".into()
    } else {
        format!("爆炸圖 {percent:.0}%")
    }
}

/// 節點本身或其群組子孫是否含組裝／Instance（爆炸時擋對齊／面貼附用）。
pub(crate) fn node_has_explodable(doc: &Doc, id: &str) -> bool {
    fn walk(n: &SceneNode) -> bool {
        match n {
            SceneNode::Assembly(_) | SceneNode::Instance(_) => true,
            SceneNode::Group(g) => g.children.iter().any(walk),
            _ => false,
        }
    }
    doc.explode_ids.iter().any(|e| e == id) || doc.find(id).is_some_and(walk)
}
