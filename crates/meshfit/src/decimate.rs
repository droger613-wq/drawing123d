//! 二次誤差度量（Garland–Heckbert）邊摺疊減面（P5R-08）。
//!
//! 同時算出每個保留頂點的平滑法線：法線是原始網格的面積加權和，摺疊時累加，
//! 所以減面後的頂點仍然帶著原始高模的曲面方向。
//!
//! 全部確定性：不用亂數；鄰居與邊用 `BTreeMap`／`BTreeSet`；堆積以 (成本, 邊, 版本) 排序。
//! 不用 `Instant`、執行緒與檔案 IO。

use crate::linalg::solve3;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// 減面結果。`normals` 每頂點一個單位法線（3 個一組）。
#[derive(Clone, Debug, PartialEq)]
pub struct Decimated {
    pub positions: Vec<f64>,
    pub indices: Vec<u32>,
    pub normals: Vec<f64>,
}

/// 邊界邊的懲罰權重（乘在該三角形面積上）。大到開放邊不會往內縮。
const BOUNDARY_WEIGHT: f64 = 1000.0;
/// 摺疊後受影響的三角形，新舊法線內積低於這個值就拒絕（防止翻面）。
const FLIP_DOT: f64 = 0.2;
/// 新三角形面積低於原面積的這個倍數就拒絕（防止退化）。
const DEGENERATE_RATIO: f64 = 1e-6;
/// 解出的最佳位置離邊中點超過邊長的這個倍數，就不信任它，改用端點或中點。
const MAX_OFFSET_RATIO: f64 = 3.0;

type V3 = [f64; 3];
/// 堆積的鍵：(成本位元, 邊的小端點, 邊的大端點, 小端點版本, 大端點版本)。
type Key = (u64, u32, u32, u32, u32);

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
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

/// 4×4 對稱矩陣的上三角（10 個數）。`IDX[i][j]` 是 (i, j) 在陣列裡的位置，對稱。
const IDX: [[usize; 4]; 4] = [[0, 1, 2, 3], [1, 4, 5, 6], [2, 5, 7, 8], [3, 6, 8, 9]];

#[derive(Clone, Copy, Debug, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    /// 平面 n·x + d = 0（n 為單位向量）的權重二次式 w·ppᵀ，p = (n, d)。
    fn plane(n: V3, d: f64, w: f64) -> Self {
        let p = [n[0], n[1], n[2], d];
        let mut q = [0.0; 10];
        for i in 0..4 {
            for j in i..4 {
                q[IDX[i][j]] = w * p[i] * p[j];
            }
        }
        Self(q)
    }

    fn at(&self, i: usize, j: usize) -> f64 {
        self.0[IDX[i][j]]
    }

    fn add(&mut self, o: &Quadric) {
        for (a, b) in self.0.iter_mut().zip(o.0.iter()) {
            *a += b;
        }
    }

    /// v̄ᵀ Q v̄，v̄ = (v, 1)：這個點到所有平面的加權平方距離和。
    fn eval(&self, v: V3) -> f64 {
        let p = [v[0], v[1], v[2], 1.0];
        let mut s = 0.0;
        for i in 0..4 {
            for j in 0..4 {
                s += self.at(i, j) * p[i] * p[j];
            }
        }
        s
    }

    /// 解 ∂(v̄ᵀQv̄)/∂v = 0，也就是 A v = −b；矩陣奇異時回傳 None。
    fn optimum(&self) -> Option<V3> {
        let a = [
            [self.at(0, 0), self.at(0, 1), self.at(0, 2)],
            [self.at(0, 1), self.at(1, 1), self.at(1, 2)],
            [self.at(0, 2), self.at(1, 2), self.at(2, 2)],
        ];
        let b = [-self.at(0, 3), -self.at(1, 3), -self.at(2, 3)];
        solve3(a, b)
    }
}

/// 減面過程的可變狀態。三角形與頂點都用編號參照，已刪除的只標記、不搬移，編號保持穩定。
struct State {
    pos: Vec<V3>,
    tris: Vec<[u32; 3]>,
    tri_alive: Vec<bool>,
    vert_alive: Vec<bool>,
    /// 每頂點的版本號；摺疊會改變存活端點的二次式，舊的堆積項目因此失效
    version: Vec<u32>,
    quad: Vec<Quadric>,
    /// 面積加權的原始法線和（不正規化）
    nacc: Vec<V3>,
    /// 每頂點所在的三角形（可能含已失效的項目，查詢時再過濾）
    vtris: Vec<Vec<usize>>,
    live: usize,
}

impl State {
    /// 目前存活、且真的含有 `v` 的三角形（已排序、去重）。
    fn incident(&self, v: u32) -> Vec<usize> {
        let mut out: Vec<usize> = self.vtris[v as usize]
            .iter()
            .copied()
            .filter(|&t| self.tri_alive[t] && self.tris[t].contains(&v))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// 同時含有 `a`、`b` 的存活三角形。數量 1 是開放邊，2 是內部邊，>2 是非流形。
    fn shared(&self, a: u32, b: u32) -> Vec<usize> {
        self.incident(a).into_iter().filter(|&t| self.tris[t].contains(&b)).collect()
    }

    fn neighbors(&self, v: u32) -> BTreeSet<u32> {
        let mut s = BTreeSet::new();
        for t in self.incident(v) {
            for &w in &self.tris[t] {
                if w != v {
                    s.insert(w);
                }
            }
        }
        s
    }

    fn is_boundary_vertex(&self, v: u32) -> bool {
        self.neighbors(v).into_iter().any(|u| self.shared(v, u).len() == 1)
    }

    /// 邊 (a, b) 的摺疊成本與位置。先試解出的最佳位置；失敗或太遠就從端點與中點選最便宜的。
    fn edge_target(&self, a: u32, b: u32) -> (f64, V3) {
        let (pa, pb) = (self.pos[a as usize], self.pos[b as usize]);
        let mut q = self.quad[a as usize];
        q.add(&self.quad[b as usize]);
        let mid = scale(add(pa, pb), 0.5);
        let len = norm(sub(pa, pb));
        let clamp = |e: f64| if e.is_finite() && e > 0.0 { e } else if e.is_finite() { 0.0 } else { f64::MAX };
        // 開放邊只能落在原來的兩個端點上，邊界頂點因此永遠留在原來的圓上（最佳位置會沿半徑漂）
        if self.shared(a, b).len() == 1 {
            let (ea, eb) = (clamp(q.eval(pa)), clamp(q.eval(pb)));
            return if eb < ea { (eb, pb) } else { (ea, pa) };
        }
        if let Some(x) = q.optimum() {
            if norm(sub(x, mid)) <= MAX_OFFSET_RATIO * len {
                return (clamp(q.eval(x)), x);
            }
        }
        let mut best = (clamp(q.eval(pa)), pa);
        for c in [pb, mid] {
            let e = clamp(q.eval(c));
            if e < best.0 {
                best = (e, c);
            }
        }
        best
    }

    fn push_edge(&self, heap: &mut BinaryHeap<Reverse<Key>>, a: u32, b: u32) {
        let (lo, hi) = (a.min(b), a.max(b));
        let n = self.shared(lo, hi).len();
        if n == 0 || n > 2 {
            return;
        }
        let (cost, _) = self.edge_target(lo, hi);
        heap.push(Reverse((cost.to_bits(), lo, hi, self.version[lo as usize], self.version[hi as usize])));
    }

    /// 端點 `v` 的位置或二次式變了，重新排入它的所有邊。
    fn repush(&self, heap: &mut BinaryHeap<Reverse<Key>>, v: u32) {
        for u in self.neighbors(v) {
            self.push_edge(heap, v, u);
        }
    }

    /// 摺疊前檢查：連結條件、開放邊保護、翻面與退化。`s` 保留、`r` 併入 `s`，`s` 會移到 `p`。
    fn can_collapse(&self, s: u32, r: u32, p: V3) -> bool {
        let shared = self.shared(s, r);
        if shared.is_empty() || shared.len() > 2 {
            return false;
        }
        let boundary_edge = shared.len() == 1;
        // 連結條件：共同鄰居數要和邊的種類一致，否則會造成非流形
        let common = self.neighbors(s).intersection(&self.neighbors(r)).filter(|&&w| w != s && w != r).count();
        let want = if boundary_edge { 1 } else { 2 };
        if common != want {
            return false;
        }
        // 開放邊的端點只能沿著開放邊摺疊，避免把開口邊界往內併掉
        if !boundary_edge && (self.is_boundary_vertex(s) || self.is_boundary_vertex(r)) {
            return false;
        }
        let mut touched: BTreeSet<usize> = self.incident(s).into_iter().collect();
        touched.extend(self.incident(r));
        for t in touched {
            if shared.contains(&t) {
                continue;
            }
            let tri = self.tris[t];
            let old = tri.map(|v| self.pos[v as usize]);
            // 併入後，`s` 與 `r` 這兩個角都會落在 p
            let new = tri.map(|v| if v == s || v == r { p } else { self.pos[v as usize] });
            let no = cross(sub(old[1], old[0]), sub(old[2], old[0]));
            let nn = cross(sub(new[1], new[0]), sub(new[2], new[0]));
            let (lo, ln) = (norm(no), norm(nn));
            if ln < DEGENERATE_RATIO * lo {
                return false;
            }
            if lo > 0.0 && dot(no, nn) < FLIP_DOT * lo * ln {
                return false;
            }
        }
        true
    }

    /// 執行摺疊（前提：`can_collapse` 已通過）。
    fn collapse(&mut self, s: u32, r: u32, p: V3) {
        let shared = self.shared(s, r);
        for &t in &shared {
            self.tri_alive[t] = false;
        }
        self.live -= shared.len();
        for t in self.incident(r) {
            for v in self.tris[t].iter_mut() {
                if *v == r {
                    *v = s;
                }
            }
            self.vtris[s as usize].push(t);
        }
        self.pos[s as usize] = p;
        let qr = self.quad[r as usize];
        self.quad[s as usize].add(&qr);
        self.nacc[s as usize] = add(self.nacc[s as usize], self.nacc[r as usize]);
        self.vert_alive[r as usize] = false;
        self.vtris[r as usize].clear();
        self.version[s as usize] += 1;
        let (tris, alive) = (&self.tris, &self.tri_alive);
        self.vtris[s as usize].retain(|&t| alive[t] && tris[t].contains(&s));
    }
}

/// 把網格減到約 `target_tris` 個三角形（至少 4）。網格本來就不多於目標時原樣回傳（仍算法線）。
///
/// 每次摺疊的成本是 `v̄ᵀ(Q₁+Q₂)v̄`。受影響的三角形若翻面或退化、或連結條件不成立，就跳過這條邊。
/// 所以實際結果可能比目標多幾個三角形，取決於哪些摺疊被拒絕。
pub fn decimate(positions: &[f32], indices: &[u32], target_tris: usize) -> Decimated {
    let target = target_tris.max(4);
    let nv = positions.len() / 3;
    let pos: Vec<V3> = positions.chunks_exact(3).map(|p| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]).collect();
    let tris: Vec<[u32; 3]> = indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    let nt = tris.len();
    let mut st = State {
        pos,
        tris,
        tri_alive: vec![true; nt],
        vert_alive: vec![true; nv],
        version: vec![0; nv],
        quad: vec![Quadric::default(); nv],
        nacc: vec![[0.0; 3]; nv],
        vtris: vec![Vec::new(); nv],
        live: nt,
    };

    // 每個面的平面二次式（權重＝面積）與面積加權法線；頂點的 Q 與法線是相鄰面的和
    for t in 0..nt {
        let tri = st.tris[t];
        let n = cross(sub(st.pos[tri[1] as usize], st.pos[tri[0] as usize]), sub(st.pos[tri[2] as usize], st.pos[tri[0] as usize]));
        let len = norm(n);
        for &v in &tri {
            st.nacc[v as usize] = add(st.nacc[v as usize], n);
            st.vtris[v as usize].push(t);
        }
        if len > 0.0 {
            let u = scale(n, 1.0 / len);
            let k = Quadric::plane(u, -dot(u, st.pos[tri[0] as usize]), 0.5 * len);
            for &v in &tri {
                st.quad[v as usize].add(&k);
            }
        }
    }

    // 開放邊：垂直於該面、通過該邊的平面，權重很大，讓開放邊不往內縮
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for t in 0..nt {
        let tri = st.tris[t];
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    for (&(a, b), ts) in &edges {
        if ts.len() != 1 {
            continue;
        }
        let tri = st.tris[ts[0]];
        let n = cross(sub(st.pos[tri[1] as usize], st.pos[tri[0] as usize]), sub(st.pos[tri[2] as usize], st.pos[tri[0] as usize]));
        let len = norm(n);
        let (pa, pb) = (st.pos[a as usize], st.pos[b as usize]);
        let el = norm(sub(pb, pa));
        if len == 0.0 || el == 0.0 {
            continue;
        }
        let u = scale(n, 1.0 / len);
        let e = scale(sub(pb, pa), 1.0 / el);
        // u 與 e 互相垂直，所以 u×e 已經是單位向量
        let m = cross(u, e);
        let k = Quadric::plane(m, -dot(m, pa), BOUNDARY_WEIGHT * 0.5 * len);
        st.quad[a as usize].add(&k);
        st.quad[b as usize].add(&k);
    }

    let mut heap = BinaryHeap::new();
    for &(a, b) in edges.keys() {
        st.push_edge(&mut heap, a, b);
    }

    let original_count = st.live;
    while st.live > target {
        let Some(Reverse((_, a, b, va, vb))) = heap.pop() else { break };
        if !st.vert_alive[a as usize] || !st.vert_alive[b as usize] || st.version[a as usize] != va || st.version[b as usize] != vb {
            continue;
        }
        let (_, p) = st.edge_target(a, b);
        if st.can_collapse(a, b, p) {
            st.collapse(a, b, p);
            st.repush(&mut heap, a);
        } else if st.can_collapse(b, a, p) {
            st.collapse(b, a, p);
            st.repush(&mut heap, b);
        }
    }

    let normal_of = |v: usize| -> V3 {
        let n = st.nacc[v];
        let l = norm(n);
        if l > 0.0 { scale(n, 1.0 / l) } else { [0.0, 0.0, 1.0] }
    };

    if original_count <= target {
        // 沒有摺疊：原樣回傳，頂點與索引都不動
        return Decimated {
            positions: st.pos.iter().flatten().copied().collect(),
            indices: indices.to_vec(),
            normals: (0..nv).flat_map(|v| normal_of(v)).collect(),
        };
    }

    // 壓縮頂點編號：只留下存活三角形用到的頂點，順序依原編號，結果確定
    let alive: Vec<[u32; 3]> = (0..nt).filter(|&t| st.tri_alive[t]).map(|t| st.tris[t]).collect();
    let mut used = vec![false; nv];
    for tri in &alive {
        for &v in tri {
            used[v as usize] = true;
        }
    }
    let mut remap = vec![u32::MAX; nv];
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    for v in 0..nv {
        if used[v] {
            remap[v] = (positions.len() / 3) as u32;
            positions.extend_from_slice(&st.pos[v]);
            normals.extend_from_slice(&normal_of(v));
        }
    }
    let indices = alive.iter().flat_map(|tri| tri.iter().map(|&v| remap[v as usize])).collect();
    Decimated { positions, indices, normals }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testmesh;
    use geom::mesh_prep::non_manifold_edge_count;
    use geom::stl::open_edge_count;
    use geom::WeldedMesh;

    fn to_f64(positions: &[f32]) -> Vec<f64> {
        positions.iter().map(|&x| f64::from(x)).collect()
    }

    /// 有號體積的絕對值（散度定理，三角形朝外時為正）。
    fn tri_volume(pos: &[f64], idx: &[u32]) -> f64 {
        let p = |i: u32| {
            let k = i as usize * 3;
            [pos[k], pos[k + 1], pos[k + 2]]
        };
        let s: f64 = idx.chunks_exact(3).map(|t| dot(p(t[0]), cross(p(t[1]), p(t[2])))).sum();
        (s / 6.0).abs()
    }

    /// 邊界上的頂點：只屬於一個三角形的邊的端點。
    fn boundary_vertices(idx: &[u32]) -> BTreeSet<u32> {
        let mut count: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for t in idx.chunks_exact(3) {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *count.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        count.iter().filter(|(_, c)| **c == 1).flat_map(|(&(a, b), _)| [a, b]).collect()
    }

    fn run(m: &WeldedMesh, target: usize) -> Decimated {
        decimate(&m.positions, &m.indices, target)
    }

    #[test]
    fn small_mesh_is_untouched() {
        // 40×30×20 的方塊，12 個三角形，目標 100 → 原樣
        let positions: Vec<f32> = vec![0., 0., 0., 40., 0., 0., 40., 30., 0., 0., 30., 0., 0., 0., 20., 40., 0., 20., 40., 30., 20., 0., 30., 20.];
        let indices: Vec<u32> = vec![0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5];
        let d = decimate(&positions, &indices, 100);
        assert_eq!(d.positions, to_f64(&positions));
        assert_eq!(d.indices, indices);
        assert_eq!(d.normals.len(), positions.len());
    }

    #[test]
    fn sphere_to_target() {
        let m = testmesh::sphere(20.0, 60, 120);
        let t0 = std::time::Instant::now();
        let d = run(&m, 800);
        println!("sphere_to_target: {:.1} ms，三角形 {}", t0.elapsed().as_secs_f64() * 1000.0, d.indices.len() / 3);
        let n = d.indices.len() / 3;
        assert!((760..=800).contains(&n), "三角形數 {n} 不在 [760, 800]");
        assert_eq!(open_edge_count(&d.indices), 0);
        for p in d.positions.chunks_exact(3) {
            let r = norm([p[0], p[1], p[2]]);
            assert!((r - 20.0).abs() < 0.6, "頂點半徑 {r}");
        }
        let v0 = tri_volume(&to_f64(&m.positions), &m.indices);
        let v1 = tri_volume(&d.positions, &d.indices);
        assert!(((v1 - v0) / v0).abs() < 0.03, "體積 {v0} → {v1}");
    }

    /// `testmesh::revolve` 的翻轉判斷用的是 `mesh_volume`（取絕對值），所以它產生的網格不一定朝外。
    /// 這裡先把輸入整體翻成朝外，讓測試的前提成立（減面本身只沿用輸入的繞向）。
    fn outward(m: &WeldedMesh) -> WeldedMesh {
        let mut out = m.clone();
        let pos = to_f64(&m.positions);
        let signed: f64 = out.indices.chunks_exact(3).map(|t| {
            let p = |i: u32| { let k = i as usize * 3; [pos[k], pos[k + 1], pos[k + 2]] };
            dot(p(t[0]), cross(p(t[1]), p(t[2])))
        }).sum();
        if signed < 0.0 {
            for t in out.indices.chunks_exact_mut(3) {
                t.swap(1, 2);
            }
        }
        out
    }

    #[test]
    fn normals_point_outward() {
        let m = outward(&testmesh::sphere(20.0, 60, 120));
        let d = run(&m, 800);
        for (i, p) in d.positions.chunks_exact(3).enumerate() {
            let n = [d.normals[3 * i], d.normals[3 * i + 1], d.normals[3 * i + 2]];
            let r = norm([p[0], p[1], p[2]]);
            let cos = dot(n, [p[0] / r, p[1] / r, p[2] / r]);
            assert!(cos > 0.95, "頂點 {i} 法線與徑向的內積 {cos}");
        }
    }

    /// 有內部環的封閉圓柱：蓋面有兩圈（半徑 r/2 與 r），圓心之外還有內部頂點，
    /// 用來確認平坦區的內部頂點都被移除。
    fn ringed_cylinder(r: f64, h: f64, n: usize) -> WeldedMesh {
        testmesh::revolve(&[(0.0, 0.0), (r / 2.0, 0.0), (r, 0.0), (r, h), (r / 2.0, h), (0.0, h)], n, false)
    }

    /// 判準不能用「蓋面三角形比側面少很多」：頂點都落在兩個圓周上時，封閉網格的
    /// F = 2V − 4 使蓋面恆等於側面 − 4。真正要看的是蓋面內部頂點全部移除，
    /// 而且每個蓋面只剩「圓周頂點數 − 2」個三角形（那個圓周能用的最少數量）。
    #[test]
    fn flat_regions_collapse() {
        let m = ringed_cylinder(20.0, 40.0, 96);
        let d = run(&m, 200);
        assert!(d.indices.len() / 3 <= 200, "沒有減到目標：{}", d.indices.len() / 3);
        for p in d.positions.chunks_exact(3) {
            let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
            assert!(r > 19.0, "蓋面內部還有頂點，離軸 {r}");
        }
        for z in [0.0, 40.0] {
            let on = |i: u32| (d.positions[i as usize * 3 + 2] - z).abs() < 1e-6;
            let rim = (0..d.positions.len() as u32 / 3).filter(|&i| on(i)).count();
            let cap = d.indices.chunks_exact(3).filter(|t| t.iter().all(|&i| on(i))).count();
            assert!(rim >= 3, "z={z} 的圓周只剩 {rim} 個頂點");
            assert_eq!(cap, rim - 2, "z={z} 的蓋面三角形數不是最少值（圓周 {rim} 點）");
        }
    }

    #[test]
    fn no_non_manifold() {
        let sphere = run(&testmesh::sphere(20.0, 60, 120), 800);
        assert_eq!(non_manifold_edge_count(&sphere.indices), 0);
        assert_eq!(open_edge_count(&sphere.indices), 0);
        let cyl = run(&testmesh::cylinder(20.0, 40.0, 96), 200);
        assert_eq!(non_manifold_edge_count(&cyl.indices), 0);
        assert_eq!(open_edge_count(&cyl.indices), 0);
    }

    #[test]
    fn open_boundary_kept() {
        // 無蓋圓筒：兩個圓（z=0、z=40，半徑 20）上的開放邊要留在原來的圓上
        let tube = testmesh::revolve(&[(20.0, 0.0), (20.0, 40.0)], 96, false);
        let d = run(&tube, 100);
        assert!(d.indices.len() / 3 < tube.indices.len() / 3, "沒有減面");
        let bverts = boundary_vertices(&d.indices);
        assert!(!bverts.is_empty(), "開放邊不見了");
        for &v in &bverts {
            let k = v as usize * 3;
            let (x, y, z) = (d.positions[k], d.positions[k + 1], d.positions[k + 2]);
            let r = (x * x + y * y).sqrt();
            assert!((r - 20.0).abs() < 0.01, "開放邊頂點 {v} 離軸 {r}");
            let on_circle = z.abs() < 0.01 || (z - 40.0).abs() < 0.01;
            assert!(on_circle, "開放邊頂點 {v} 不在兩個圓上 z={z}");
        }
    }

    #[test]
    fn deterministic() {
        let m = testmesh::sphere(20.0, 60, 120);
        assert_eq!(run(&m, 800), run(&m, 800));
    }
}
