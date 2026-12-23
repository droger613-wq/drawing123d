//! 倒角。

use super::{V3, bbox_diag, build, edge_uses, parse, v_add, v_cross, v_dist, v_dot, v_len, v_scale, v_sub};
use crate::WeldedMesh;
use std::collections::BTreeMap;

/// 倒角（bevel）：每個三角形向內縮、相鄰內縮邊之間補邊四邊形、
/// 每個原頂點周圍以 fan 封口。結果保持封閉流形（水密）。
///
/// - `width` 是內縮邊相對原邊的垂直偏移距離；逐面夾限為
///   該面內切圓半徑的 0.8 倍（且角點移動不超過相鄰邊長的
///   0.45 倍），避免小面內縮翻轉。相鄰面夾限不同時，
///   邊四邊形寬度會不一致但仍水密。
/// - 需要封閉、方向一致的流形網格：每條邊恰由兩個面共用，
///   否則回錯誤。
/// - 共平面四邊形的對角線也會被倒角（三角形為單位的固有限制）。
pub fn bevel_mesh(mesh: &WeldedMesh, width: f64) -> Result<WeldedMesh, String> {
    if !width.is_finite() || width <= 0.0 {
        return Err("倒角寬度必須為正數".into());
    }
    let parsed = parse(mesh)?;
    if parsed.faces.len() > (u32::MAX / 4) as usize {
        return Err("網格面數過多".into());
    }
    let diag = bbox_diag(&parsed.pos).max(1e-12);
    let uses = edge_uses(&parsed.faces);
    if uses.values().any(|list| list.len() != 2) {
        return Err("倒角需要封閉流形網格（每條邊恰由兩個面共用）".into());
    }

    // 每個面的三個內縮角點，輸出頂點 id = 面索引*3 + 角索引。
    let mut out_pos: Vec<V3> = Vec::with_capacity(parsed.faces.len() * 3);
    for f in &parsed.faces {
        let p: [V3; 3] = f.map(|i| parsed.pos[i as usize]);
        let cross = v_cross(v_sub(p[1], p[0]), v_sub(p[2], p[0]));
        let area2 = v_len(cross);
        if area2 <= 1e-14 * diag * diag {
            return Err("網格含有退化面，無法倒角".into());
        }
        let perimeter = v_dist(p[0], p[1]) + v_dist(p[1], p[2]) + v_dist(p[2], p[0]);
        let inradius = area2 / perimeter; // 2*面積/周長
        let w = width.min(0.8 * inradius);
        for k in 0..3 {
            let a = p[k];
            let b = p[(k + 1) % 3];
            let c = p[(k + 2) % 3];
            let ab = v_sub(b, a);
            let ac = v_sub(c, a);
            let (lab, lac) = (v_len(ab), v_len(ac));
            let e1 = v_scale(ab, 1.0 / lab);
            let e2 = v_scale(ac, 1.0 / lac);
            let bisector = v_add(e1, e2);
            let blen = v_len(bisector);
            if blen <= 1e-12 {
                return Err("網格含有退化角，無法倒角".into());
            }
            let cos = v_dot(e1, e2).clamp(-1.0, 1.0);
            let sin_half = ((1.0 - cos) * 0.5).sqrt();
            if sin_half <= 1e-12 {
                return Err("網格含有退化角，無法倒角".into());
            }
            // 沿角平分線移動 w/sin(θ/2)，使兩條內縮邊各偏移 w。
            let dist = (w / sin_half).min(0.45 * lab.min(lac));
            out_pos.push(v_add(a, v_scale(bisector, dist / blen)));
        }
    }

    let corner_id = |face: usize, vertex: u32| -> usize {
        let f = parsed.faces[face];
        let k = f.iter().position(|&i| i == vertex).unwrap();
        face * 3 + k
    };

    let mut out_faces: Vec<[u32; 3]> = Vec::new();
    for fi in 0..parsed.faces.len() {
        let base = (fi * 3) as u32;
        out_faces.push([base, base + 1, base + 2]);
    }

    // 邊四邊形與頂點 fan 的有向邊。
    // 邊 (u,v)：f 面以 u->v 方向使用、g 面以 v->u 使用（方向須一致）。
    // 四邊形循環 v_f -> u_f -> u_g -> v_g 與兩側內縮面反向共邊；
    // 剩下的 u_f->u_g、v_g->v_f 兩段由頂點 fan 反向封口。
    let mut fan_next: BTreeMap<usize, usize> = BTreeMap::new();
    for ((u, v), list) in &uses {
        let (u, v) = (*u, *v);
        let f_use = list.iter().find(|&&(_, from, to)| from == u && to == v);
        let g_use = list.iter().find(|&&(_, from, to)| from == v && to == u);
        let (Some(&(f_face, _, _)), Some(&(g_face, _, _))) = (f_use, g_use) else {
            return Err("網格面方向不一致，無法倒角".into());
        };
        let cu_f = corner_id(f_face, u);
        let cv_f = corner_id(f_face, v);
        let cu_g = corner_id(g_face, u);
        let cv_g = corner_id(g_face, v);
        out_faces.push([cv_f as u32, cu_f as u32, cu_g as u32]);
        out_faces.push([cv_f as u32, cu_g as u32, cv_g as u32]);
        for (from, to) in [(cu_g, cu_f), (cv_f, cv_g)] {
            if fan_next.insert(from, to).is_some() {
                return Err("網格頂點非流形（多組面共用同一頂點），無法倒角".into());
            }
        }
    }

    // 每個原頂點：沿 fan 有向邊走一圈角點，以重心 fan 封口。
    let mut corners_of: Vec<Vec<usize>> = vec![Vec::new(); parsed.pos.len()];
    for (fi, f) in parsed.faces.iter().enumerate() {
        for (k, &vertex) in f.iter().enumerate() {
            corners_of[vertex as usize].push(fi * 3 + k);
        }
    }
    for corners in &corners_of {
        if corners.is_empty() {
            continue;
        }
        let start = corners[0];
        let mut cycle: Vec<usize> = Vec::with_capacity(corners.len());
        let mut cur = start;
        loop {
            cycle.push(cur);
            let Some(&next) = fan_next.get(&cur) else {
                return Err("網格頂點非流形，無法倒角".into());
            };
            if next == start {
                break;
            }
            if cycle.len() > corners.len() {
                return Err("網格頂點非流形，無法倒角".into());
            }
            cur = next;
        }
        if cycle.len() != corners.len() {
            return Err("網格頂點非流形（多組面共用同一頂點），無法倒角".into());
        }
        let mut center = [0.0; 3];
        for &cid in &cycle {
            center = v_add(center, out_pos[cid]);
        }
        center = v_scale(center, 1.0 / cycle.len() as f64);
        let center_id =
            u32::try_from(out_pos.len()).map_err(|_| "網格頂點數超過 u32 索引上限".to_string())?;
        out_pos.push(center);
        for i in 0..cycle.len() {
            let a = cycle[i] as u32;
            let b = cycle[(i + 1) % cycle.len()] as u32;
            out_faces.push([center_id, a, b]);
        }
    }
    build(&out_pos, &out_faces)
}
