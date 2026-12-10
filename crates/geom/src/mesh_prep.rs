//! 網格前置消毒與形狀統計（L0，純 Rust，不用 nalgebra）。
//! 轉換前先清掉零面積三角形，再統計銳利邊與平面比例，供「機械件／有機件」分流用。

use crate::recognize::curved_candidates;
use crate::WeldedMesh;
use std::collections::HashMap;

/// 共面判斷的法線門檻，與 `recognize::candidates` 相同。那邊的常數是私有的，兩處要一起改。
const COS_PLANE: f64 = 0.99990;
/// 二面角超過這個角度的內部邊算銳利邊（度）。
const SHARP_DEG: f64 = 30.0;
/// 面積佔總面積 1% 以上的共面群組才算平面。太小的群組多半是雜訊或圓角上的小塊。
const PLANAR_GROUP_MIN_FRAC: f64 = 0.01;

/// 清理統計。`open_edges`、`non_manifold_edges` 是清掉零面積三角形並補洞後、修復前的數字。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrepStats {
    pub removed_slivers: u32,
    pub open_edges: u32,
    pub non_manifold_edges: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShapeStats {
    /// 二面角 > 30° 的內部邊數 / 內部邊總數
    pub sharp_edge_ratio: f64,
    /// 屬於「面積 ≥ 總面積 1% 的共面群組」的三角形面積 / 總面積
    pub planar_area_ratio: f64,
    /// `recognize::curved_candidates` 分出的曲面分塊數（不含平面）
    pub curved_blocks: u32,
    pub triangles: u32,
}

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn corners(m: &WeldedMesh, t: usize) -> [V3; 3] {
    let v = |i: u32| {
        let k = i as usize * 3;
        [f64::from(m.positions[k]), f64::from(m.positions[k + 1]), f64::from(m.positions[k + 2])]
    };
    [v(m.indices[3 * t]), v(m.indices[3 * t + 1]), v(m.indices[3 * t + 2])]
}

fn bbox_diag(m: &WeldedMesh) -> f64 {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in m.positions.chunks_exact(3) {
        for c in 0..3 {
            lo[c] = lo[c].min(f64::from(p[c]));
            hi[c] = hi[c].max(f64::from(p[c]));
        }
    }
    if lo[0] > hi[0] {
        return 0.0;
    }
    norm(sub(hi, lo))
}

/// 單位法線與面積。退化三角形回傳零向量與零面積。
fn normal_area(p: [V3; 3]) -> (V3, f64) {
    let c = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    let len = norm(c);
    if len > 0.0 { ([c[0] / len, c[1] / len, c[2] / len], 0.5 * len) } else { ([0.0; 3], 0.0) }
}

/// 最短高（最長邊對應的高）。
fn shortest_altitude(p: [V3; 3], area: f64) -> f64 {
    let longest = [sub(p[1], p[0]), sub(p[2], p[1]), sub(p[0], p[2])].into_iter().map(norm).fold(0.0, f64::max);
    if longest > 0.0 { 2.0 * area / longest } else { 0.0 }
}

/// 無向邊 → 共用它的三角形編號。
fn edge_map(indices: &[u32]) -> HashMap<(u32, u32), Vec<usize>> {
    let mut map: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (t, tri) in indices.chunks_exact(3).enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            map.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    map
}

/// 移除面積近零的三角形（面積 < (對角線×1e-7)²，或最短高 < 對角線×1e-9）。不動頂點。
pub fn remove_slivers(m: &WeldedMesh) -> (WeldedMesh, u32) {
    let diag = bbox_diag(m);
    let min_area = (diag * 1e-7).powi(2);
    let min_height = diag * 1e-9;
    let mut indices = Vec::with_capacity(m.indices.len());
    let mut removed = 0u32;
    for t in 0..m.indices.len() / 3 {
        let p = corners(m, t);
        let (_, area) = normal_area(p);
        if area < min_area || shortest_altitude(p, area) < min_height {
            removed += 1;
            continue;
        }
        indices.extend_from_slice(&m.indices[3 * t..3 * t + 3]);
    }
    (WeldedMesh { positions: m.positions.clone(), indices }, removed)
}

/// 被 3 個以上三角形共用的邊數。
pub fn non_manifold_edge_count(indices: &[u32]) -> usize {
    edge_map(indices).values().filter(|uses| uses.len() > 2).count()
}

/// 形狀統計，供分流規則用。見 [`ShapeStats`] 的欄位說明。
pub fn shape_stats(m: &WeldedMesh) -> ShapeStats {
    let n = m.indices.len() / 3;
    let diag = bbox_diag(m);
    let tris: Vec<([V3; 3], V3, f64)> = (0..n)
        .map(|t| {
            let p = corners(m, t);
            let (u, a) = normal_area(p);
            (p, u, a)
        })
        .collect();
    let total: f64 = tris.iter().map(|t| t.2).sum();
    let edges = edge_map(&m.indices);

    // 銳利邊：只看恰好兩個三角形共用的邊，退化面不算
    let cos_sharp = SHARP_DEG.to_radians().cos();
    let (mut interior, mut sharp) = (0u32, 0u32);
    for uses in edges.values() {
        if let [a, b] = uses.as_slice() {
            if tris[*a].2 == 0.0 || tris[*b].2 == 0.0 {
                continue;
            }
            interior += 1;
            if dot(tris[*a].1, tris[*b].1) < cos_sharp {
                sharp += 1;
            }
        }
    }

    // 共面群組：從種子三角形沿共用邊擴張，條件同 candidates（法線夾角與頂點到種子平面的距離）
    let tol_plane = (5e-4 * diag).max(2e-3);
    let mut group = vec![usize::MAX; n];
    let mut groups: Vec<f64> = Vec::new();
    for seed in 0..n {
        if group[seed] != usize::MAX || tris[seed].2 == 0.0 {
            continue;
        }
        let gid = groups.len();
        let (p0, nrm) = (tris[seed].0, tris[seed].1);
        let c0 = [(p0[0][0] + p0[1][0] + p0[2][0]) / 3.0, (p0[0][1] + p0[1][1] + p0[2][1]) / 3.0, (p0[0][2] + p0[1][2] + p0[2][2]) / 3.0];
        let mut members = vec![seed];
        group[seed] = gid;
        let mut area = tris[seed].2;
        let mut i = 0;
        while i < members.len() {
            let t = members[i];
            i += 1;
            for k in 0..3 {
                let (a, b) = (m.indices[3 * t + k], m.indices[3 * t + (k + 1) % 3]);
                for &u in &edges[&(a.min(b), a.max(b))] {
                    if group[u] != usize::MAX || tris[u].2 == 0.0 {
                        continue;
                    }
                    let flat = dot(tris[u].1, nrm) >= COS_PLANE && tris[u].0.iter().all(|&v| dot(sub(v, c0), nrm).abs() < tol_plane);
                    if flat {
                        group[u] = gid;
                        members.push(u);
                        area += tris[u].2;
                    }
                }
            }
        }
        groups.push(area);
    }
    let planar: f64 = groups.iter().filter(|&&a| total > 0.0 && a >= PLANAR_GROUP_MIN_FRAC * total).sum();

    let mut blocks: Vec<i32> = curved_candidates(m).into_iter().filter(|&g| g >= 0).collect();
    blocks.sort_unstable();
    blocks.dedup();

    ShapeStats {
        sharp_edge_ratio: if interior > 0 { f64::from(sharp) / f64::from(interior) } else { 0.0 },
        planar_area_ratio: if total > 0.0 { planar / total } else { 0.0 },
        curved_blocks: blocks.len() as u32,
        triangles: n as u32,
    }
}
