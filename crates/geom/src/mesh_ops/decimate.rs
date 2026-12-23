//! QEM 簡化。

use super::{V3, bbox_diag, build, edge_uses, face_cross, parse, sorted_edge, v_add, v_cross, v_dist, v_dot, v_len, v_scale, v_sub};
use crate::WeldedMesh;
use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap};

/// 二次誤差矩陣：cost(x) = xᵀAx + 2bᵀx + c，
/// 由各相鄰面的平面距離平方（以面面積加權）累加而成。
#[derive(Clone, Copy, Default)]
struct Quadric {
    a: [[f64; 3]; 3],
    b: V3,
    c: f64,
}

impl Quadric {
    fn add_plane(&mut self, n: V3, d: f64, w: f64) {
        for i in 0..3 {
            for j in 0..3 {
                self.a[i][j] += w * n[i] * n[j];
            }
            self.b[i] += w * d * n[i];
        }
        self.c += w * d * d;
    }

    fn plus(mut self, other: Quadric) -> Quadric {
        for i in 0..3 {
            for j in 0..3 {
                self.a[i][j] += other.a[i][j];
            }
            self.b[i] += other.b[i];
        }
        self.c += other.c;
        self
    }

    fn eval(&self, x: V3) -> f64 {
        let mut s = self.c + 2.0 * v_dot(self.b, x);
        for i in 0..3 {
            for j in 0..3 {
                s += x[i] * self.a[i][j] * x[j];
            }
        }
        s
    }

    fn trace(&self) -> f64 {
        self.a[0][0] + self.a[1][1] + self.a[2][2]
    }

    /// 解 Ax = -b 的最佳收縮點；矩陣近奇異（平面／直線特徵）時回 None。
    fn optimal(&self) -> Option<V3> {
        let m = self.a;
        let det = det3(m);
        let scale = (self.trace() / 3.0).abs();
        if scale <= 0.0 || det.abs() <= 1e-12 * scale * scale * scale {
            return None;
        }
        let rhs = v_scale(self.b, -1.0);
        let mut x = [0.0; 3];
        for col in 0..3 {
            let mut replaced = m;
            for row in 0..3 {
                replaced[row][col] = rhs[row];
            }
            x[col] = det3(replaced) / det;
        }
        if x.iter().all(|v| v.is_finite()) {
            Some(x)
        } else {
            None
        }
    }
}

fn det3(m: [[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

#[derive(Clone, Copy)]
struct Collapse {
    cost: f64,
    survivor: u32,
    removed: u32,
    pos: V3,
}

/// 優先佇列項目：BinaryHeap 是最大堆，Ord 反轉成最小 cost 先出；
/// version 用來淘汰端點已被收縮過的舊項目（lazy deletion）。
struct HeapEntry {
    cost: f64,
    u: u32,
    v: u32,
    vu: u64,
    vv: u64,
}

impl PartialEq for HeapEntry {
    fn eq(&self, other: &Self) -> bool {
        self.cost.to_bits() == other.cost.to_bits() && self.u == other.u && self.v == other.v
    }
}
impl Eq for HeapEntry {}
impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.u.cmp(&self.u))
            .then_with(|| other.v.cmp(&self.v))
    }
}

struct DecimateState {
    pos: Vec<V3>,
    faces: Vec<Option<[u32; 3]>>,
    alive: Vec<bool>,
    boundary: Vec<bool>,
    quadrics: Vec<Quadric>,
    version: Vec<u64>,
    vertex_faces: Vec<BTreeSet<usize>>,
    face_count: usize,
    diag: f64,
}

impl DecimateState {
    /// 鄰居頂點（排序去重的小 Vec；evaluate 是熱路徑，避免 BTreeSet 配置）。
    fn neighbors(&self, v: u32) -> Vec<u32> {
        let mut set: Vec<u32> = Vec::new();
        for &fi in &self.vertex_faces[v as usize] {
            if let Some(f) = self.faces[fi] {
                for &i in &f {
                    if i != v && !set.contains(&i) {
                        set.push(i);
                    }
                }
            }
        }
        set.sort_unstable();
        set
    }

    /// 評估收縮邊 (u, v) 的最佳可行方案；不可行（拓樸／退化／翻面）回 None。
    fn evaluate(&self, u: u32, v: u32) -> Option<Collapse> {
        if u == v || !self.alive[u as usize] || !self.alive[v as usize] {
            return None;
        }
        // 共用此邊的面：流形內部邊 2 個、邊界邊 1 個；非流形邊不收縮。
        let shared: Vec<usize> = self.vertex_faces[u as usize]
            .iter()
            .copied()
            .filter(|&fi| self.faces[fi].is_some_and(|f| f.contains(&v)))
            .collect();
        if shared.is_empty() || shared.len() > 2 {
            return None;
        }
        // Link condition：共同鄰居必須恰好是共用面的對頂點，
        // 否則收縮會改變拓樸（捏合或產生非流形）。
        let nu = self.neighbors(u);
        let nv = self.neighbors(v);
        let common: Vec<u32> = nu
            .iter()
            .copied()
            .filter(|&i| i != u && i != v && nv.contains(&i))
            .collect();
        let mut opposites: Vec<u32> = Vec::new();
        for &fi in &shared {
            for &i in &self.faces[fi].unwrap() {
                if i != u && i != v && !opposites.contains(&i) {
                    opposites.push(i);
                }
            }
        }
        opposites.sort_unstable();
        if common != opposites {
            return None;
        }

        let pu = self.pos[u as usize];
        let pv = self.pos[v as usize];
        let edge_len = v_dist(pu, pv);
        let quad = self.quadrics[u as usize].plus(self.quadrics[v as usize]);
        // 邊界懲罰：讓碰到邊界的收縮排在內部收縮之後，
        // 盡量保留邊界形狀與解析度。
        let boundary_factor = match (self.boundary[u as usize], self.boundary[v as usize]) {
            (true, true) => 2.0,
            (true, false) | (false, true) => 0.5,
            (false, false) => 0.0,
        };
        let penalty = boundary_factor * (quad.trace() / 6.0).abs() * edge_len * edge_len;

        // 候選收縮點：邊界頂點盡量不動——
        // 只有一端在邊界時，內部點收縮進邊界點原位；
        // 兩端都在邊界時，只考慮保留其中一端原位。
        let mut candidates: Vec<(u32, u32, V3)> = Vec::new();
        match (self.boundary[u as usize], self.boundary[v as usize]) {
            (true, false) => candidates.push((u, v, pu)),
            (false, true) => candidates.push((v, u, pv)),
            (true, true) => {
                candidates.push((u, v, pu));
                candidates.push((v, u, pv));
            }
            (false, false) => {
                let mid = v_scale(v_add(pu, pv), 0.5);
                if let Some(opt) = quad.optimal() {
                    // 最佳點離邊太遠會產生尖刺，捨棄改用中點／端點。
                    if v_dist(opt, mid) <= edge_len.max(self.diag * 1e-12) {
                        candidates.push((u, v, opt));
                    }
                }
                candidates.push((u, v, mid));
                candidates.push((u, v, pu));
                candidates.push((u, v, pv));
            }
        }

        let mut incident: Vec<usize> = self.vertex_faces[u as usize]
            .iter()
            .chain(self.vertex_faces[v as usize].iter())
            .copied()
            .collect();
        incident.sort_unstable();
        incident.dedup();
        let mut all_neighbors: Vec<u32> = nu.clone();
        for &n in &nv {
            if !all_neighbors.contains(&n) {
                all_neighbors.push(n);
            }
        }
        let eps_len = self.diag * 1e-9;

        let mut best: Option<Collapse> = None;
        for (survivor, removed, cand) in candidates {
            // 不與其他鄰居頂點重合（避免捏合出非流形點）。
            if all_neighbors
                .iter()
                .filter(|&&n| n != u && n != v)
                .any(|&n| v_dist(cand, self.pos[n as usize]) <= eps_len)
            {
                continue;
            }
            let mut ok = true;
            for &fi in &incident {
                if shared.contains(&fi) {
                    continue; // 收縮後消失的面
                }
                let f = self.faces[fi].unwrap();
                let nf = f.map(|i| if i == removed { survivor } else { i });
                if nf[0] == nf[1] || nf[1] == nf[2] || nf[2] == nf[0] {
                    ok = false;
                    break;
                }
                let np: [V3; 3] = nf.map(|i| {
                    if i == survivor {
                        cand
                    } else {
                        self.pos[i as usize]
                    }
                });
                let e1 = v_sub(np[1], np[0]);
                let e2 = v_sub(np[2], np[0]);
                let new_cross = v_cross(e1, e2);
                // 防退化：新面面積不可趨近 0（相對邊長判斷）。
                if v_len(new_cross) <= 1e-12 * v_len(e1) * v_len(e2) {
                    ok = false;
                    break;
                }
                // 防法線翻轉：新面法線與原面法線同向。
                let old_cross = face_cross(&self.pos, f);
                if v_len(old_cross) > 1e-14 * self.diag * self.diag
                    && v_dot(new_cross, old_cross) <= 0.0
                {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            let cost = (quad.eval(cand) + penalty).max(0.0);
            if best.is_none_or(|b| cost < b.cost) {
                best = Some(Collapse {
                    cost,
                    survivor,
                    removed,
                    pos: cand,
                });
            }
        }
        best
    }

    fn push_edge(&self, heap: &mut BinaryHeap<HeapEntry>, u: u32, v: u32) {
        if let Some(col) = self.evaluate(u, v) {
            heap.push(HeapEntry {
                cost: col.cost,
                u,
                v,
                vu: self.version[u as usize],
                vv: self.version[v as usize],
            });
        }
    }
}

/// QEM（二次誤差）邊收縮簡化到約 `target_faces` 個面。
///
/// - 優先佇列依誤差由小到大收縮；候選點取 QEM 最佳點，
///   不可行時退回中點／端點。
/// - 邊界頂點盡量不動：內部點收縮進邊界點原位、邊界收縮
///   加懲罰排在後面，並加入邊界平面 quadric 保護邊界形狀。
/// - 以 link condition 保拓樸，並檢查退化與法線翻轉；
///   若剩餘邊都不可收縮，會停在比目標多的面數（盡力而為），
///   不會為了達標產生壞網格。封閉流形每次收縮少 2 面，
///   結果面數可能比目標少 1。
/// - `target_faces` 為 0 回錯誤；大於等於現有面數時回清理後原網格。
pub fn decimate_qem(mesh: &WeldedMesh, target_faces: usize) -> Result<WeldedMesh, String> {
    if target_faces == 0 {
        return Err("簡化目標面數必須大於 0".into());
    }
    let parsed = parse(mesh)?;
    if target_faces >= parsed.faces.len() {
        return build(&parsed.pos, &parsed.faces);
    }
    let nv = parsed.pos.len();
    let diag = bbox_diag(&parsed.pos).max(1e-12);

    // 頂點 quadric：相鄰面平面、以面積加權。
    let mut quadrics = vec![Quadric::default(); nv];
    for f in &parsed.faces {
        let cross = face_cross(&parsed.pos, *f);
        let area2 = v_len(cross);
        if area2 <= 0.0 {
            continue;
        }
        let n = v_scale(cross, 1.0 / area2);
        let d = -v_dot(n, parsed.pos[f[0] as usize]);
        let w = 0.5 * area2;
        for &i in f {
            quadrics[i as usize].add_plane(n, d, w);
        }
    }
    // 邊界頂點與邊界平面 quadric（通過邊界邊、垂直於相鄰面的平面，
    // 懲罰離開邊界線的移動）。
    let uses = edge_uses(&parsed.faces);
    let mut boundary = vec![false; nv];
    for ((a, b), list) in &uses {
        if list.len() != 1 {
            continue;
        }
        boundary[*a as usize] = true;
        boundary[*b as usize] = true;
        let (fi, from, to) = list[0];
        let f = parsed.faces[fi];
        let cross = face_cross(&parsed.pos, f);
        let area2 = v_len(cross);
        let edge = v_sub(parsed.pos[to as usize], parsed.pos[from as usize]);
        let edge_len = v_len(edge);
        if area2 <= 0.0 || edge_len <= 0.0 {
            continue;
        }
        let n = v_scale(cross, 1.0 / area2);
        let m_raw = v_cross(v_scale(edge, 1.0 / edge_len), n);
        let m_len = v_len(m_raw);
        if m_len <= 0.0 {
            continue;
        }
        let m = v_scale(m_raw, 1.0 / m_len);
        let d = -v_dot(m, parsed.pos[from as usize]);
        let w = 0.5 * area2 * 4.0;
        quadrics[*a as usize].add_plane(m, d, w);
        quadrics[*b as usize].add_plane(m, d, w);
    }

    let mut vertex_faces: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); nv];
    for (fi, f) in parsed.faces.iter().enumerate() {
        for &i in f {
            vertex_faces[i as usize].insert(fi);
        }
    }
    let face_count = parsed.faces.len();
    let mut state = DecimateState {
        pos: parsed.pos,
        faces: parsed.faces.into_iter().map(Some).collect(),
        alive: vec![true; nv],
        boundary,
        quadrics,
        version: vec![0; nv],
        vertex_faces,
        face_count,
        diag,
    };

    let mut heap: BinaryHeap<HeapEntry> = BinaryHeap::new();
    let edges: Vec<(u32, u32)> = uses.keys().copied().collect();
    for (u, v) in edges {
        state.push_edge(&mut heap, u, v);
    }

    while state.face_count > target_faces {
        let Some(entry) = heap.pop() else {
            break; // 沒有可收縮的邊，盡力而為
        };
        let (u, v) = (entry.u, entry.v);
        if !state.alive[u as usize]
            || !state.alive[v as usize]
            || state.version[u as usize] != entry.vu
            || state.version[v as usize] != entry.vv
        {
            continue;
        }
        // 重新評估：鄰居移動可能讓原本可行／不可行的判斷改變。
        let Some(col) = state.evaluate(u, v) else {
            continue;
        };
        let (s, r) = (col.survivor, col.removed);
        state.pos[s as usize] = col.pos;
        state.quadrics[s as usize] = state.quadrics[s as usize].plus(state.quadrics[r as usize]);
        state.boundary[s as usize] |= state.boundary[r as usize];
        state.alive[r as usize] = false;
        state.version[s as usize] += 1;

        let incident: Vec<usize> = state.vertex_faces[s as usize]
            .union(&state.vertex_faces[r as usize])
            .copied()
            .collect();
        for fi in incident {
            let Some(f) = state.faces[fi] else {
                continue;
            };
            if f.contains(&s) && f.contains(&r) {
                state.faces[fi] = None;
                state.face_count -= 1;
                for &i in &f {
                    state.vertex_faces[i as usize].remove(&fi);
                }
            } else if f.contains(&r) {
                state.faces[fi] = Some(f.map(|i| if i == r { s } else { i }));
                state.vertex_faces[r as usize].remove(&fi);
                state.vertex_faces[s as usize].insert(fi);
            }
        }
        state.vertex_faces[r as usize].clear();

        // 重新推入受影響的邊（存活點相鄰面的所有邊）；
        // 其餘邊的 cost 不變，舊項目在 pop 時會重新評估可行性。
        let mut affected: BTreeSet<(u32, u32)> = BTreeSet::new();
        for &fi in &state.vertex_faces[s as usize] {
            if let Some(f) = state.faces[fi] {
                for k in 0..3 {
                    affected.insert(sorted_edge(f[k], f[(k + 1) % 3]));
                }
            }
        }
        for (a, b) in affected {
            state.push_edge(&mut heap, a, b);
        }
    }

    let faces: Vec<[u32; 3]> = state.faces.into_iter().flatten().collect();
    build(&state.pos, &faces)
}
