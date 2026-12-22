//! 網格剖面：平面切過網格，交點依共用邊串成折線（「剖面取樣成草圖」的第一步）。
//!
//! 移植自 SurfaceCraft（<https://github.com/d0pawlus/SurfaceCraft>，版本 e8293d0）的
//! `crates/geom/src/section.rs`。Copyright (c) 2026 SurfaceCraft contributors，
//! 授權 MIT OR Apache-2.0，本專案採 Apache-2.0。
//!
//! 已修改：輸入改為 `WeldedMesh` 加「網格座標 → 草圖平面」矩陣，輸出改為平面 2D 座標；
//! 新增去除重合點、過濾碎鏈與異常輸入檢查。
//!
//! 結果是確定性的：起點依邊的編號排序，不受雜湊表順序影響。

use geom::WeldedMesh;
use std::collections::{HashMap, HashSet};

type P2 = [f64; 2];
type P3 = [f64; 3];
/// 網格邊（小編號在前）。每個交點都落在一條網格邊上，以邊辨識交點就不必用距離猜相鄰。
type EdgeKey = (u32, u32);

/// 相鄰兩點近於此距離（mm）視為同一點。平面剛好通過頂點時，共用該頂點的邊會各給一個交點。
const SAME_POINT: f64 = 1e-9;

/// 一條剖面折線，座標是草圖平面的局部座標（mm）。
#[derive(Clone, Debug, PartialEq)]
pub struct SectionChain {
    /// 依序的點；封閉時最後一點不重複第一點。
    pub points: Vec<P2>,
    /// 是否首尾相接。網格有破洞時會切出開口折線。
    pub closed: bool,
}

impl SectionChain {
    /// 折線長度（mm），封閉時含最後一點回到第一點的那段。
    pub fn length(&self) -> f64 {
        let open: f64 = self.points.windows(2).map(|w| dist(w[0], w[1])).sum();
        match (self.closed, self.points.first(), self.points.last()) {
            (true, Some(&a), Some(&b)) => open + dist(b, a),
            _ => open,
        }
    }
}

/// 以草圖平面切網格，回傳剖面折線；沒切到時回傳空清單。
///
/// - `to_plane`：網格座標 → 草圖平面局部座標的仿射矩陣（column-major，與 `frame_from_face`
///   相同排列），也就是「草圖世界矩陣的反矩陣 × 網格世界矩陣」。切的是局部座標的 z = 0。
/// - `min_length`：短於此長度（mm）的折線丟掉；0 表示全部保留。
///
/// 網格頂點必須已焊接，否則共用邊接不起來。剛好落在平面上的頂點視為在平面上方，
/// 所以平面貼齊實體頂面時會切出輪廓，貼齊底面時沒有結果。
pub fn section_cut(mesh: &WeldedMesh, to_plane: &[f64; 16], min_length: f64) -> Vec<SectionChain> {
    let points = transformed(&mesh.positions, to_plane);
    let adjacency = crossing_edges(&mesh.indices, &points);
    link_chains(&adjacency)
        .into_iter()
        .filter_map(|(edges, closed)| to_chain(&edges, closed, &points))
        .filter(|c| c.length() >= min_length)
        .collect()
}

fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// 頂點轉到平面局部座標；z 幾乎為 0 的推到平面上方，讓每個交點都落在邊的內部。
fn transformed(positions: &[f32], m: &[f64; 16]) -> Vec<P3> {
    let mut out: Vec<P3> = positions
        .chunks_exact(3)
        .map(|p| {
            let (x, y, z) = (f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
            [0, 1, 2].map(|r| m[r] * x + m[4 + r] * y + m[8 + r] * z + m[12 + r])
        })
        .collect();
    let extent = out.iter().flatten().filter(|v| v.is_finite()).fold(0.0_f64, |a, v| a.max(v.abs()));
    let eps = 1e-12 * (1.0 + extent);
    for p in &mut out {
        if p[2].abs() < eps {
            p[2] = eps;
        }
    }
    out
}

/// 每個跨過平面的三角形貢獻一段，連接它被切到的兩條邊。
fn crossing_edges(indices: &[u32], points: &[P3]) -> HashMap<EdgeKey, Vec<EdgeKey>> {
    let mut adjacency: HashMap<EdgeKey, Vec<EdgeKey>> = HashMap::new();
    for tri in indices.chunks_exact(3) {
        // 編號超出範圍或座標不是有限值的三角形跳過
        let valid = |i: &u32| points.get(*i as usize).is_some_and(|p| p.iter().all(|v| v.is_finite()));
        if !tri.iter().all(valid) {
            continue;
        }
        let above = |i: u32| points[i as usize][2] > 0.0;
        let mut cut: Vec<EdgeKey> = Vec::with_capacity(2);
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            if above(a) != above(b) {
                cut.push((a.min(b), a.max(b)));
            }
        }
        if let [e0, e1] = cut[..] {
            adjacency.entry(e0).or_default().push(e1);
            adjacency.entry(e1).or_default().push(e0);
        }
    }
    adjacency
}

/// 沿鄰接關係走成一條條鏈；先走開口鏈的端點，剩下的才是封閉圈。
fn link_chains(adjacency: &HashMap<EdgeKey, Vec<EdgeKey>>) -> Vec<(Vec<EdgeKey>, bool)> {
    let mut starts: Vec<EdgeKey> = adjacency.iter().filter(|(_, v)| v.len() == 1).map(|(k, _)| *k).collect();
    let mut rest: Vec<EdgeKey> = adjacency.keys().copied().collect();
    starts.sort_unstable();
    rest.sort_unstable();
    starts.extend(rest);

    let mut seen: HashSet<EdgeKey> = HashSet::with_capacity(adjacency.len());
    let mut out = Vec::new();
    for start in starts {
        if !seen.insert(start) {
            continue;
        }
        let mut chain = vec![start];
        let mut current = start;
        while let Some(next) = adjacency[&current].iter().copied().find(|e| !seen.contains(e)) {
            seen.insert(next);
            chain.push(next);
            current = next;
        }
        let closed = chain.len() > 2 && adjacency[&current].contains(&start);
        out.push((chain, closed));
    }
    out
}

/// 邊換成交點座標並去掉重合點；剩不到 2 點（封閉圈不到 3 點）就不算折線。
fn to_chain(edges: &[EdgeKey], closed: bool, points: &[P3]) -> Option<SectionChain> {
    let mut out: Vec<P2> = Vec::with_capacity(edges.len());
    for &(a, b) in edges {
        let (pa, pb) = (points[a as usize], points[b as usize]);
        let t = pa[2] / (pa[2] - pb[2]);
        let p = [pa[0] + (pb[0] - pa[0]) * t, pa[1] + (pb[1] - pa[1]) * t];
        if out.last().is_none_or(|&q| dist(p, q) > SAME_POINT) {
            out.push(p);
        }
    }
    while closed && out.len() > 1 && dist(out[0], out[out.len() - 1]) <= SAME_POINT {
        out.pop();
    }
    let needed = if closed { 3 } else { 2 };
    (out.len() >= needed).then_some(SectionChain { points: out, closed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testmesh::{add_noise, cylinder, revolve, sphere};
    use std::f64::consts::FRAC_1_SQRT_2;

    /// 水平切面 z = `height`，平面座標就是網格的 x、y。
    fn at_height(height: f64) -> [f64; 16] {
        let mut m = [0.0; 16];
        for i in [0, 5, 10, 15] {
            m[i] = 1.0;
        }
        m[14] = -height;
        m
    }

    fn radius(p: &P2) -> f64 {
        p[0].hypot(p[1])
    }

    /// 原點為一角的長方體。
    fn cuboid(x: f32, y: f32, z: f32) -> WeldedMesh {
        let positions = (0..8u8)
            .flat_map(|i| {
                [
                    if i & 1 != 0 { x } else { 0.0 },
                    if i & 2 != 0 { y } else { 0.0 },
                    if i & 4 != 0 { z } else { 0.0 },
                ]
            })
            .collect();
        let quads: [[u32; 4]; 6] =
            [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let indices = quads.iter().flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]]).collect();
        WeldedMesh { positions, indices }
    }

    // 移植自 SurfaceCraft 的 cylinder_section_is_a_circle
    #[test]
    fn cylinder_section_is_a_circle() {
        let s = section_cut(&cylinder(5.0, 10.0, 64), &at_height(3.3), 0.0);
        assert_eq!(s.len(), 1);
        assert!(s[0].closed);
        assert!(s[0].points.iter().all(|p| (radius(p) - 5.0).abs() < 0.02));
    }

    // 移植自 SurfaceCraft 的 cylinder_section_is_a_circle（長方體部分）
    #[test]
    fn box_section_is_a_rectangle_and_a_miss_is_empty() {
        let b = cuboid(10.0, 6.0, 4.0);
        let s = section_cut(&b, &at_height(1.7), 0.0);
        assert_eq!(s.len(), 1);
        assert!(s[0].closed);
        assert!((s[0].length() - 32.0).abs() < 1e-6, "周長 {}", s[0].length());
        assert!(section_cut(&b, &at_height(99.0), 0.0).is_empty());
    }

    #[test]
    fn faces_on_the_plane_cut_only_at_the_top() {
        let b = cuboid(10.0, 6.0, 4.0);
        let top = section_cut(&b, &at_height(4.0), 0.0);
        assert_eq!(top.len(), 1);
        assert!((top[0].length() - 32.0).abs() < 1e-6);
        assert!(section_cut(&b, &at_height(0.0), 0.0).is_empty());
    }

    #[test]
    fn tilted_plane_gives_an_ellipse() {
        // 通過 (0, 0, 10)、繞 X 軸傾斜 45° 的平面
        let k = FRAC_1_SQRT_2;
        let m = [
            1.0, 0.0, 0.0, 0.0, //
            0.0, k, -k, 0.0, //
            0.0, k, k, 0.0, //
            0.0, -10.0 * k, -10.0 * k, 1.0,
        ];
        let s = section_cut(&cylinder(5.0, 20.0, 64), &m, 0.0);
        assert_eq!(s.len(), 1);
        assert!(s[0].closed);
        for p in &s[0].points {
            let e = (p[0] / 5.0).powi(2) + (p[1] * k / 5.0).powi(2);
            assert!((e - 1.0).abs() < 0.01, "{p:?} 不在橢圓上：{e}");
        }
    }

    #[test]
    fn mesh_scale_is_applied() {
        let mut m = at_height(5.0);
        m[0] = 2.0;
        let s = section_cut(&cylinder(5.0, 10.0, 64), &m, 0.0);
        assert_eq!(s.len(), 1);
        let widest = |axis: usize| s[0].points.iter().fold(0.0_f64, |a, p| a.max(p[axis].abs()));
        assert!((widest(0) - 10.0).abs() < 0.02 && (widest(1) - 5.0).abs() < 0.02);
    }

    #[test]
    fn tube_gives_two_loops_and_short_ones_can_be_dropped() {
        let tube = revolve(&[(5.0, 0.0), (10.0, 0.0), (10.0, 4.0), (5.0, 4.0)], 64, true);
        let s = section_cut(&tube, &at_height(1.5), 0.0);
        assert_eq!(s.len(), 2);
        assert!(s.iter().all(|c| c.closed));
        // 內圈長約 31 mm、外圈約 63 mm
        let long = section_cut(&tube, &at_height(1.5), 40.0);
        assert_eq!(long.len(), 1);
        assert!(long[0].points.iter().all(|p| (radius(p) - 10.0).abs() < 0.02));
    }

    #[test]
    fn hole_in_the_mesh_gives_an_open_chain() {
        let mut m = cylinder(5.0, 10.0, 64);
        // 前 64 個三角形是底面，接著每兩個是一片側面；拿掉第一片
        m.indices.drain(64 * 3..66 * 3);
        let s = section_cut(&m, &at_height(5.0), 0.0);
        assert_eq!(s.len(), 1);
        assert!(!s[0].closed);
        // 63 片側面，每片兩段
        assert_eq!(s[0].points.len(), 127);
    }

    #[test]
    fn plane_through_vertices_has_no_repeated_points() {
        let s = section_cut(&sphere(10.0, 16, 48), &at_height(0.0), 0.0);
        assert_eq!(s.len(), 1);
        assert!(s[0].closed);
        assert_eq!(s[0].points.len(), 48);
        assert!(s[0].points.iter().all(|p| (radius(p) - 10.0).abs() < 1e-5));
    }

    #[test]
    fn noisy_mesh_stays_one_loop_and_is_repeatable() {
        let mut m = cylinder(20.0, 40.0, 96);
        add_noise(&mut m, 0.03, 7);
        let s = section_cut(&m, &at_height(20.0), 0.0);
        assert_eq!(s.len(), 1);
        assert!(s[0].closed);
        assert_eq!(s, section_cut(&m, &at_height(20.0), 0.0));
    }

    #[test]
    fn bad_input_does_not_panic() {
        let empty = WeldedMesh { positions: Vec::new(), indices: Vec::new() };
        assert!(section_cut(&empty, &at_height(0.0), 0.0).is_empty());

        let mut m = cylinder(5.0, 10.0, 16);
        assert!(section_cut(&m, &[f64::NAN; 16], 0.0).is_empty());
        assert!(section_cut(&m, &[0.0; 16], 0.0).is_empty());
        m.indices.extend([0, 1, 9999]);
        m.positions[0] = f32::NAN;
        let _ = section_cut(&m, &at_height(5.0), 0.0);
    }
}
