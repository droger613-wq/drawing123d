//! 顯示資料的純函式：外框、拾取目標、網格 key。
//! 輸入是文件＋動畫狀態＋爆炸百分比＋網格表，輸出不碰 App；
//! App 方法與各領域 context 共用同一份邏輯，單一真相。
//! 抽成自由函式而非在各 context 複製：拾取目標的嚴格／fallback
//! 語意（面編號對齊）只有一份定義，改一處全域生效。

use crate::anim_ctrl::AnimState;
use doc::Doc;
use geom::{BBox, DisplayMesh, Geom, geom_key};
use glam::DVec3;
use std::collections::HashMap;
use viewport::subpick::SolidPickTarget;

/// 顯示／拾取用的網格 key：目前幾何的網格還沒算好時退回該實體
/// 上一次的網格（見 `last_mesh_key`），都沒有才回目前 key。
pub(crate) fn display_mesh_key(
    meshes: &HashMap<String, DisplayMesh>,
    last_mesh_key: &HashMap<String, String>,
    flat_id: &str,
    geom: &Geom,
) -> String {
    let k = geom_key(geom);
    if meshes.contains_key(&k) {
        return k;
    }
    match last_mesh_key.get(flat_id) {
        Some(prev) if meshes.contains_key(prev) => prev.clone(),
        _ => k,
    }
}

/// 實體拾取目標（嚴格版）：幾何剛改變、網格還沒算好的實體不給拾取，
/// 避免面編號對不上。
pub(crate) fn solid_pick_targets<'a>(
    doc: &'a Doc,
    anim: &'a AnimState,
    explode: f64,
    meshes: &'a HashMap<String, DisplayMesh>,
) -> Vec<SolidPickTarget<'a>> {
    crate::anim_ctrl::display_solids(doc, anim, explode)
        .into_iter()
        .filter(|flat| doc.in_open_group(flat.top_id))
        .filter_map(|flat| {
            meshes.get(&geom_key(&flat.geom)).map(|dm| SolidPickTarget {
                solid_id: flat.id,
                top_id: flat.top_id,
                mesh: dm,
                model: flat.world.as_mat4(),
            })
        })
        .collect()
}

/// 實體拾取目標（fallback 版）：網格還沒算好的實體用上一次的網格拾取，
/// 共用孔／螺孔待挖連打時，剛挖完的面立刻能再點下一個位置。
pub(crate) fn solid_pick_targets_fallback<'a>(
    doc: &'a Doc,
    anim: &'a AnimState,
    explode: f64,
    meshes: &'a HashMap<String, DisplayMesh>,
    last_mesh_key: &HashMap<String, String>,
) -> Vec<SolidPickTarget<'a>> {
    let mut targets = solid_targets_all(doc, anim, explode, meshes, last_mesh_key);
    targets.retain(|t| doc.in_open_group(t.top_id));
    targets
}

/// 看得到的全部實體，含打開中的群組外面的；吸附位置用。
pub(crate) fn solid_targets_all<'a>(
    doc: &'a Doc,
    anim: &'a AnimState,
    explode: f64,
    meshes: &'a HashMap<String, DisplayMesh>,
    last_mesh_key: &HashMap<String, String>,
) -> Vec<SolidPickTarget<'a>> {
    crate::anim_ctrl::display_solids(doc, anim, explode)
        .into_iter()
        .filter_map(|flat| {
            let key = display_mesh_key(meshes, last_mesh_key, flat.id, &flat.geom);
            meshes.get(&key).map(|dm| SolidPickTarget {
                solid_id: flat.id,
                top_id: flat.top_id,
                mesh: dm,
                model: flat.world.as_mat4(),
            })
        })
        .collect()
}

/// 選取（或指定 id）物體的世界外框；網格未算好的實體不計。
pub(crate) fn bbox_for_ids(
    doc: &Doc,
    anim: &AnimState,
    explode: f64,
    meshes: &HashMap<String, DisplayMesh>,
    only_ids: Option<&[String]>,
) -> Option<BBox> {
    let mut has_any = false;
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for flat in crate::anim_ctrl::display_solids(doc, anim, explode)
    {
        if let Some(filter) = only_ids
            && !filter.iter().any(|id| id == flat.top_id || id == flat.id)
        {
            continue;
        }
        let k = geom_key(&flat.geom);
        if let Some(dm) = meshes.get(&k) {
            has_any = true;
            let cols = flat.world.to_cols_array_2d();
            let mut axis_aligned = true;
            for c in 0..3 {
                let mut nz = 0;
                for r in 0..3 {
                    if cols[c][r].abs() > 1e-7 {
                        nz += 1;
                    }
                }
                if nz != 1 {
                    axis_aligned = false;
                    break;
                }
            }
            if axis_aligned {
                let pts = [
                    DVec3::new(dm.bbox.min[0], dm.bbox.min[1], dm.bbox.min[2]),
                    DVec3::new(dm.bbox.max[0], dm.bbox.min[1], dm.bbox.min[2]),
                    DVec3::new(dm.bbox.min[0], dm.bbox.max[1], dm.bbox.min[2]),
                    DVec3::new(dm.bbox.max[0], dm.bbox.max[1], dm.bbox.min[2]),
                    DVec3::new(dm.bbox.min[0], dm.bbox.min[1], dm.bbox.max[2]),
                    DVec3::new(dm.bbox.max[0], dm.bbox.min[1], dm.bbox.max[2]),
                    DVec3::new(dm.bbox.min[0], dm.bbox.max[1], dm.bbox.max[2]),
                    DVec3::new(dm.bbox.max[0], dm.bbox.max[1], dm.bbox.max[2]),
                ];
                for p in pts {
                    let wp = flat.world.transform_point3(p);
                    min[0] = min[0].min(wp.x);
                    min[1] = min[1].min(wp.y);
                    min[2] = min[2].min(wp.z);
                    max[0] = max[0].max(wp.x);
                    max[1] = max[1].max(wp.y);
                    max[2] = max[2].max(wp.z);
                }
            } else {
                for p in dm.positions.chunks_exact(3) {
                    let wp = flat.world.transform_point3(DVec3::new(
                        p[0] as f64,
                        p[1] as f64,
                        p[2] as f64,
                    ));
                    min[0] = min[0].min(wp.x);
                    min[1] = min[1].min(wp.y);
                    min[2] = min[2].min(wp.z);
                    max[0] = max[0].max(wp.x);
                    max[1] = max[1].max(wp.y);
                    max[2] = max[2].max(wp.z);
                }
            }
        }
    }
    has_any.then_some(BBox { min, max })
}
