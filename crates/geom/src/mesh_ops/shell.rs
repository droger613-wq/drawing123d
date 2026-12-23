//! 抽殼。

use super::{V3, bbox, bbox_diag, build, face_cross, parse, sorted_edge, v_add, v_dot, v_len, v_scale, v_sub};
use crate::WeldedMesh;
use std::collections::BTreeSet;

/// 抽殼：沿平均頂點法線向內偏移 `thickness` 建內壁（反向面）。
///
/// - `open_top == false`：外壁＋內壁形成封閉空心體，
///   有號體積 = 外體積 − 內腔體積。
/// - `open_top == true`：移除頂面（法線 z 分量 ≥ 0.7 且重心在
///   最高處 25% 高度內的面，+Z 為上），內壁只建保留面，
///   並沿頂部開口縫 rim 四邊形連接外壁與內壁，做成開口容器。
///   找不到頂面時回錯誤。
/// - 厚度必須為正且小於最小包圍盒邊長的一半；偏移後內壁
///   若翻轉（局部太薄）回錯誤。原本就有的邊界（非頂部開口）
///   不會被縫合。
pub fn shell_mesh(mesh: &WeldedMesh, thickness: f64, open_top: bool) -> Result<WeldedMesh, String> {
    if !thickness.is_finite() || thickness <= 0.0 {
        return Err("抽殼厚度必須為正數".into());
    }
    let parsed = parse(mesh)?;
    let (min, max) = bbox(&parsed.pos);
    let extent = v_sub(max, min);
    let min_extent = extent[0].min(extent[1]).min(extent[2]);
    if min_extent <= 0.0 {
        return Err("抽殼需要有體積的網格（包圍盒某一邊長為 0）".into());
    }
    if thickness * 2.0 >= min_extent {
        return Err("抽殼厚度過大（須小於最小邊長的一半）".into());
    }
    let diag = bbox_diag(&parsed.pos).max(1e-12);

    // 決定保留／移除的面。
    let mut kept: Vec<[u32; 3]> = Vec::new();
    let mut removed_edges: BTreeSet<(u32, u32)> = BTreeSet::new();
    if open_top {
        let z_threshold = max[2] - 0.25 * extent[2];
        let mut removed = 0usize;
        for f in &parsed.faces {
            let cross = face_cross(&parsed.pos, *f);
            let area2 = v_len(cross);
            let centroid_z = (parsed.pos[f[0] as usize][2]
                + parsed.pos[f[1] as usize][2]
                + parsed.pos[f[2] as usize][2])
                / 3.0;
            let is_top = area2 > 0.0 && cross[2] / area2 >= 0.7 && centroid_z >= z_threshold;
            if is_top {
                removed += 1;
                for k in 0..3 {
                    removed_edges.insert(sorted_edge(f[k], f[(k + 1) % 3]));
                }
            } else {
                kept.push(*f);
            }
        }
        if removed == 0 {
            return Err("找不到可移除的頂面（需要朝上 +Z 的面）".into());
        }
        if kept.is_empty() {
            return Err("頂面移除後沒有剩餘的面".into());
        }
    } else {
        kept = parsed.faces.clone();
    }

    // 平均頂點法線（以保留面的面積加權；開口時頂面不參與，
    // rim 因此落在頂部平面附近）。
    let nv = parsed.pos.len();
    let mut normals = vec![[0.0; 3]; nv];
    let mut used = vec![false; nv];
    for f in &kept {
        let cross = face_cross(&parsed.pos, *f);
        for &i in f {
            normals[i as usize] = v_add(normals[i as usize], cross);
            used[i as usize] = true;
        }
    }
    let mut inner_pos: Vec<V3> = Vec::with_capacity(nv);
    for i in 0..nv {
        if !used[i] {
            inner_pos.push(parsed.pos[i]);
            continue;
        }
        let len = v_len(normals[i]);
        if len <= 1e-15 * diag * diag {
            return Err("網格有法線無法定義的頂點（相鄰面互相抵銷）".into());
        }
        let n = v_scale(normals[i], 1.0 / len);
        inner_pos.push(v_sub(parsed.pos[i], v_scale(n, thickness)));
    }

    let offset = u32::try_from(nv).map_err(|_| "網格頂點數超過 u32 索引上限".to_string())?;
    let mut out_pos: Vec<V3> = parsed.pos.clone();
    out_pos.extend_from_slice(&inner_pos);
    let mut out_faces: Vec<[u32; 3]> = Vec::with_capacity(kept.len() * 2);
    for f in &kept {
        out_faces.push(*f);
        // 內壁反向面；先檢查偏移後的內面沒有翻轉。
        let inner_cross = face_cross(&inner_pos, *f);
        let outer_cross = face_cross(&parsed.pos, *f);
        if v_dot(inner_cross, outer_cross) <= 0.0 {
            return Err("抽殼厚度過大，內壁已翻轉（局部壁厚不足）".into());
        }
        out_faces.push([f[0] + offset, f[2] + offset, f[1] + offset]);
    }
    if open_top {
        // rim：保留面中與被移除頂面共用的有向邊 a->b，
        // rim 四邊形反向走外壁邊 b->a，再接內壁 a'->b'，保持流形方向。
        let mut done: BTreeSet<(u32, u32)> = BTreeSet::new();
        for f in &kept {
            for k in 0..3 {
                let a = f[k];
                let b = f[(k + 1) % 3];
                if removed_edges.contains(&sorted_edge(a, b)) && done.insert((a, b)) {
                    out_faces.push([b, a, a + offset]);
                    out_faces.push([b, a + offset, b + offset]);
                }
            }
        }
    }
    build(&out_pos, &out_faces)
}
