//! 網格造型運算（0.38.0）：QEM 簡化、抽殼、倒角、Loop 細分與焊接。
//!
//! 全部自寫實作，只依賴標準函式庫與 [`crate::WeldedMesh`]
//! （僅位置＋索引，沒有 UV／法線可保留，運算後一律重新推導）。
//! 座標單位沿用呼叫端的模型單位（通常是 mm），內部以 f64 計算。
//!
//! 已知限制：
//! - 簡化與細分不保留銳邊／摺痕（crease），尖角會被磨圓；
//!   簡化只特別保護邊界頂點（見 [`decimate_qem`]）。
//! - 倒角以「每個三角形內縮」為基礎，共平面四邊形的對角線
//!   也會出現倒角溝槽。
//! - 抽殼沿平均頂點法線偏移，尖角處的實際垂直壁厚會小於
//!   指定厚度；厚度過大導致內壁翻轉時回錯誤而不是產生壞網格。

use crate::WeldedMesh;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};

type V3 = [f64; 3];

fn v_add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn v_sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn v_scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn v_dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn v_cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn v_len(a: V3) -> f64 {
    v_dot(a, a).sqrt()
}

fn v_dist(a: V3, b: V3) -> f64 {
    v_len(v_sub(a, b))
}

/// 解析並清理輸入網格：檢查長度／索引範圍／有限值，
/// 丟棄重複索引的退化面，並壓縮未被任何面引用的頂點
/// （保留原始順序）。
struct Parsed {
    pos: Vec<V3>,
    faces: Vec<[u32; 3]>,
}

fn parse(mesh: &WeldedMesh) -> Result<Parsed, String> {
    if mesh.positions.len() % 3 != 0 {
        return Err("網格位置資料長度不是 3 的倍數".into());
    }
    if mesh.indices.len() % 3 != 0 {
        return Err("網格索引資料長度不是 3 的倍數".into());
    }
    let mut pos: Vec<V3> = Vec::with_capacity(mesh.positions.len() / 3);
    for c in mesh.positions.chunks_exact(3) {
        let p = [c[0] as f64, c[1] as f64, c[2] as f64];
        if !p.iter().all(|v| v.is_finite()) {
            return Err("網格含有非有限座標".into());
        }
        pos.push(p);
    }
    let mut faces: Vec<[u32; 3]> = Vec::with_capacity(mesh.indices.len() / 3);
    for c in mesh.indices.chunks_exact(3) {
        let f = [c[0], c[1], c[2]];
        if f.iter().any(|&i| i as usize >= pos.len()) {
            return Err("網格索引超出頂點範圍".into());
        }
        if f[0] == f[1] || f[1] == f[2] || f[2] == f[0] {
            continue;
        }
        faces.push(f);
    }
    if faces.is_empty() {
        return Err("網格沒有有效的三角形面".into());
    }
    let mut remap: Vec<Option<u32>> = vec![None; pos.len()];
    let mut used: Vec<bool> = vec![false; pos.len()];
    for f in &faces {
        for &i in f {
            used[i as usize] = true;
        }
    }
    let mut new_pos: Vec<V3> = Vec::new();
    for (i, p) in pos.iter().enumerate() {
        if used[i] {
            remap[i] = Some(new_pos.len() as u32);
            new_pos.push(*p);
        }
    }
    let faces = faces
        .iter()
        .map(|f| {
            [
                remap[f[0] as usize].unwrap(),
                remap[f[1] as usize].unwrap(),
                remap[f[2] as usize].unwrap(),
            ]
        })
        .collect();
    Ok(Parsed {
        pos: new_pos,
        faces,
    })
}

/// 由 f64 位置與面組裝輸出網格（丟退化面、壓縮未引用頂點）。
fn build(pos: &[V3], faces: &[[u32; 3]]) -> Result<WeldedMesh, String> {
    let faces: Vec<[u32; 3]> = faces
        .iter()
        .copied()
        .filter(|f| f[0] != f[1] && f[1] != f[2] && f[2] != f[0])
        .collect();
    if faces.is_empty() {
        return Ok(WeldedMesh {
            positions: Vec::new(),
            indices: Vec::new(),
        });
    }
    let mut used: Vec<bool> = vec![false; pos.len()];
    for f in &faces {
        for &i in f {
            if i as usize >= pos.len() {
                return Err("內部錯誤：面索引超出頂點範圍".into());
            }
            used[i as usize] = true;
        }
    }
    let mut remap: Vec<Option<u32>> = vec![None; pos.len()];
    let mut positions: Vec<f32> = Vec::new();
    for (i, p) in pos.iter().enumerate() {
        if used[i] {
            let id = u32::try_from(positions.len() / 3)
                .map_err(|_| "網格頂點數超過 u32 索引上限".to_string())?;
            remap[i] = Some(id);
            for &v in p {
                let v32 = v as f32;
                if !v32.is_finite() && v != 0.0 {
                    return Err("座標超出 f32 可表示範圍".into());
                }
                positions.push(v32);
            }
        }
    }
    let mut indices: Vec<u32> = Vec::with_capacity(faces.len() * 3);
    for f in &faces {
        for &i in f {
            indices.push(remap[i as usize].unwrap());
        }
    }
    Ok(WeldedMesh { positions, indices })
}

fn bbox(pos: &[V3]) -> (V3, V3) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in pos {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    (min, max)
}

fn bbox_diag(pos: &[V3]) -> f64 {
    if pos.is_empty() {
        return 0.0;
    }
    let (min, max) = bbox(pos);
    v_dist(min, max)
}

fn face_cross(pos: &[V3], f: [u32; 3]) -> V3 {
    let a = pos[f[0] as usize];
    let b = pos[f[1] as usize];
    let c = pos[f[2] as usize];
    v_cross(v_sub(b, a), v_sub(c, a))
}

fn sorted_edge(a: u32, b: u32) -> (u32, u32) {
    if a < b { (a, b) } else { (b, a) }
}

/// 無向邊 -> 使用它的面清單（面索引、該面中的有向邊起訖）。
type EdgeUses = BTreeMap<(u32, u32), Vec<(usize, u32, u32)>>;

fn edge_uses(faces: &[[u32; 3]]) -> EdgeUses {
    let mut map: EdgeUses = BTreeMap::new();
    for (fi, f) in faces.iter().enumerate() {
        for k in 0..3 {
            let a = f[k];
            let b = f[(k + 1) % 3];
            map.entry(sorted_edge(a, b)).or_default().push((fi, a, b));
        }
    }
    map
}

/// 量化焊接：把距離在容差內的重複頂點合併成一個。
///
/// 容差取包圍盒對角線的 1e-6（相對容差，避免小模型被誤合併、
/// 大模型合併不到）；以空間雜湊格搜尋鄰近代表點，所以跨格
/// 邊界的近點也能合併。保留首次出現的位置原值。
/// 索引越界或焊接後退化的面會被丟棄；若沒有任何有效面，
/// 回傳去重後的頂點與空索引（保留點雲）。
pub fn weld(positions: &[f32], indices: &[u32]) -> WeldedMesh {
    let verts: Vec<[f32; 3]> = positions
        .chunks_exact(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    // 容差由有限座標的包圍盒決定。
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in &verts {
        if p.iter().all(|v| v.is_finite()) {
            for k in 0..3 {
                min[k] = min[k].min(p[k] as f64);
                max[k] = max[k].max(p[k] as f64);
            }
        }
    }
    let diag = if min[0].is_finite() {
        v_dist(min, max)
    } else {
        0.0
    };
    let tol = if diag > 0.0 { diag * 1e-6 } else { 1e-9 };
    let cell = tol;

    let mut reps: Vec<[f32; 3]> = Vec::new();
    let mut grid: HashMap<(i64, i64, i64), Vec<u32>> = HashMap::new();
    let mut nonfinite: BTreeMap<[u32; 3], u32> = BTreeMap::new();
    let mut remap: Vec<u32> = Vec::with_capacity(verts.len());

    for p in &verts {
        if !p.iter().all(|v| v.is_finite()) {
            // 非有限座標只與位元完全相同者合併。
            let key = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
            let id = *nonfinite.entry(key).or_insert_with(|| {
                reps.push(*p);
                (reps.len() - 1) as u32
            });
            remap.push(id);
            continue;
        }
        let pf = [p[0] as f64, p[1] as f64, p[2] as f64];
        let c = [
            (pf[0] / cell).floor() as i64,
            (pf[1] / cell).floor() as i64,
            (pf[2] / cell).floor() as i64,
        ];
        let mut best: Option<(f64, u32)> = None;
        for dx in -1i64..=1 {
            for dy in -1i64..=1 {
                for dz in -1i64..=1 {
                    let (Some(cx), Some(cy), Some(cz)) = (
                        c[0].checked_add(dx),
                        c[1].checked_add(dy),
                        c[2].checked_add(dz),
                    ) else {
                        continue;
                    };
                    if let Some(ids) = grid.get(&(cx, cy, cz)) {
                        for &id in ids {
                            let q = reps[id as usize];
                            let d2 = (0..3)
                                .map(|k| {
                                    let d = pf[k] - q[k] as f64;
                                    d * d
                                })
                                .sum::<f64>();
                            if d2 <= tol * tol
                                && best.is_none_or(|(bd, bid)| d2 < bd || (d2 == bd && id < bid))
                            {
                                best = Some((d2, id));
                            }
                        }
                    }
                }
            }
        }
        if let Some((_, id)) = best {
            remap.push(id);
        } else {
            let id = reps.len() as u32;
            reps.push(*p);
            grid.entry((c[0], c[1], c[2])).or_default().push(id);
            remap.push(id);
        }
    }

    let mut faces: Vec<[u32; 3]> = Vec::new();
    for c in indices.chunks_exact(3) {
        if c.iter().any(|&i| i as usize >= verts.len()) {
            continue;
        }
        let f = [
            remap[c[0] as usize],
            remap[c[1] as usize],
            remap[c[2] as usize],
        ];
        if f[0] != f[1] && f[1] != f[2] && f[2] != f[0] {
            faces.push(f);
        }
    }
    if faces.is_empty() {
        let positions: Vec<f32> = reps.iter().flat_map(|p| p.iter().copied()).collect();
        return WeldedMesh {
            positions,
            indices: Vec::new(),
        };
    }
    // 壓縮未被面引用的代表點（保留首次出現順序）。
    let mut used: Vec<bool> = vec![false; reps.len()];
    for f in &faces {
        for &i in f {
            used[i as usize] = true;
        }
    }
    let mut compact: Vec<Option<u32>> = vec![None; reps.len()];
    let mut positions: Vec<f32> = Vec::new();
    for (i, p) in reps.iter().enumerate() {
        if used[i] {
            compact[i] = Some((positions.len() / 3) as u32);
            positions.extend_from_slice(p);
        }
    }
    let indices: Vec<u32> = faces
        .iter()
        .flat_map(|f| f.iter().map(|&i| compact[i as usize].unwrap()))
        .collect();
    WeldedMesh { positions, indices }
}

// ---------------------------------------------------------------------
// QEM 簡化
// ---------------------------------------------------------------------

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

// ---------------------------------------------------------------------
// 抽殼
// ---------------------------------------------------------------------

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

// ---------------------------------------------------------------------
// 倒角
// ---------------------------------------------------------------------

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

// ---------------------------------------------------------------------
// Loop 細分
// ---------------------------------------------------------------------

/// Loop 細分 `levels` 層（1..=3），每層面數變 4 倍。
///
/// - 邊點：內部邊用 3/8·(a+b) + 1/8·(對頂點和)，
///   邊界邊（或非流形邊）取中點。
/// - 舊頂點：內部用 Loop β 權重（Warren 公式）；
///   邊界頂點（恰兩條邊界邊）用 3/4·v + 1/8·(兩邊界鄰居和)；
///   邊界鄰居數異常（尖角／非流形）時保持原位。
/// - 不保留銳邊：立方體細分後會縮小並磨圓。
/// - 結果面數上限 2000 萬，超過回錯誤避免記憶體爆炸。
pub fn subsurf_mesh(mesh: &WeldedMesh, levels: u32) -> Result<WeldedMesh, String> {
    if !(1..=3).contains(&levels) {
        return Err("細分層數必須介於 1 到 3".into());
    }
    let parsed = parse(mesh)?;
    let factor = 4usize.pow(levels);
    if parsed
        .faces
        .len()
        .checked_mul(factor)
        .is_none_or(|n| n > 20_000_000)
    {
        return Err("細分後面數過多（上限 2000 萬面）".into());
    }
    let mut pos = parsed.pos;
    let mut faces = parsed.faces;
    for _ in 0..levels {
        let (p, f) = subdivide_once(&pos, &faces);
        pos = p;
        faces = f;
    }
    build(&pos, &faces)
}

fn subdivide_once(pos: &[V3], faces: &[[u32; 3]]) -> (Vec<V3>, Vec<[u32; 3]>) {
    let uses = edge_uses(faces);
    let mut new_pos: Vec<V3> = pos.to_vec();
    let mut edge_point: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    // 邊點（以原位置計算，舊頂點更新在後）。
    for ((a, b), list) in &uses {
        let pa = pos[*a as usize];
        let pb = pos[*b as usize];
        let point = if list.len() == 2 {
            let opposite = |face: usize| -> V3 {
                let f = faces[face];
                let v = f.iter().copied().find(|&i| i != *a && i != *b).unwrap();
                pos[v as usize]
            };
            let c = opposite(list[0].0);
            let d = opposite(list[1].0);
            v_add(
                v_scale(v_add(pa, pb), 3.0 / 8.0),
                v_scale(v_add(c, d), 1.0 / 8.0),
            )
        } else {
            v_scale(v_add(pa, pb), 0.5)
        };
        edge_point.insert((*a, *b), new_pos.len() as u32);
        new_pos.push(point);
    }
    // 鄰居與邊界鄰居。
    let mut neighbors: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); pos.len()];
    let mut boundary_neighbors: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); pos.len()];
    for ((a, b), list) in &uses {
        neighbors[*a as usize].insert(*b);
        neighbors[*b as usize].insert(*a);
        if list.len() == 1 {
            boundary_neighbors[*a as usize].insert(*b);
            boundary_neighbors[*b as usize].insert(*a);
        }
    }
    for v in 0..pos.len() {
        let bn = &boundary_neighbors[v];
        new_pos[v] = if bn.len() == 2 {
            let sum = bn
                .iter()
                .fold([0.0; 3], |acc, &n| v_add(acc, pos[n as usize]));
            v_add(v_scale(pos[v], 3.0 / 4.0), v_scale(sum, 1.0 / 8.0))
        } else if !bn.is_empty() {
            pos[v] // 尖角／非流形邊界點保持原位
        } else {
            let n = neighbors[v].len();
            if n == 0 {
                pos[v]
            } else {
                let nf = n as f64;
                let inner = 3.0 / 8.0 + 0.25 * (2.0 * std::f64::consts::PI / nf).cos();
                let beta = (5.0 / 8.0 - inner * inner) / nf;
                let sum = neighbors[v]
                    .iter()
                    .fold([0.0; 3], |acc, &nb| v_add(acc, pos[nb as usize]));
                v_add(v_scale(pos[v], 1.0 - nf * beta), v_scale(sum, beta))
            }
        };
    }
    let mut new_faces: Vec<[u32; 3]> = Vec::with_capacity(faces.len() * 4);
    for f in faces {
        let (a, b, c) = (f[0], f[1], f[2]);
        let ab = edge_point[&sorted_edge(a, b)];
        let bc = edge_point[&sorted_edge(b, c)];
        let ca = edge_point[&sorted_edge(c, a)];
        new_faces.push([a, ab, ca]);
        new_faces.push([ab, b, bc]);
        new_faces.push([ca, bc, c]);
        new_faces.push([ab, bc, ca]);
    }
    (new_pos, new_faces)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10×10×10 立方體，8 頂點、12 面，外向法線。
    fn cube() -> WeldedMesh {
        WeldedMesh {
            positions: vec![
                0.0, 0.0, 0.0, // 0
                10.0, 0.0, 0.0, // 1
                10.0, 10.0, 0.0, // 2
                0.0, 10.0, 0.0, // 3
                0.0, 0.0, 10.0, // 4
                10.0, 0.0, 10.0, // 5
                10.0, 10.0, 10.0, // 6
                0.0, 10.0, 10.0, // 7
            ],
            indices: vec![
                0, 2, 1, 0, 3, 2, // 底 -Z
                4, 5, 6, 4, 6, 7, // 頂 +Z
                0, 1, 5, 0, 5, 4, // 前 -Y
                3, 7, 6, 3, 6, 2, // 後 +Y
                0, 4, 7, 0, 7, 3, // 左 -X
                1, 2, 6, 1, 6, 5, // 右 +X
            ],
        }
    }

    fn face_count(m: &WeldedMesh) -> usize {
        m.indices.len() / 3
    }

    fn signed_volume(m: &WeldedMesh) -> f64 {
        let p = |i: u32| -> V3 {
            let i = i as usize * 3;
            [
                m.positions[i] as f64,
                m.positions[i + 1] as f64,
                m.positions[i + 2] as f64,
            ]
        };
        m.indices
            .chunks_exact(3)
            .map(|f| v_dot(p(f[0]), v_cross(p(f[1]), p(f[2]))) / 6.0)
            .sum()
    }

    /// 水密檢查：每條無向邊恰被兩個面以相反方向使用。
    fn assert_watertight(m: &WeldedMesh) {
        let faces: Vec<[u32; 3]> = m
            .indices
            .chunks_exact(3)
            .map(|c| [c[0], c[1], c[2]])
            .collect();
        for (edge, list) in edge_uses(&faces) {
            assert_eq!(list.len(), 2, "邊 {edge:?} 被 {} 個面使用", list.len());
            assert_eq!(
                (list[0].1, list[0].2),
                (list[1].2, list[1].1),
                "邊 {edge:?} 兩側方向未相反"
            );
        }
    }

    #[test]
    fn weld_dedupes_soup() {
        let c = cube();
        // 展開成三角形湯：每面獨立頂點，共 36 個。
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for &i in &c.indices {
            let i = i as usize * 3;
            positions.extend_from_slice(&c.positions[i..i + 3]);
            indices.push((positions.len() / 3 - 1) as u32);
        }
        assert_eq!(positions.len() / 3, 36);
        let w = weld(&positions, &indices);
        assert_eq!(w.positions.len() / 3, 8);
        assert_eq!(face_count(&w), 12);
        assert_watertight(&w);
        assert!((signed_volume(&w) - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn decimate_cube_reduces_faces() {
        let out = decimate_qem(&cube(), 6).unwrap();
        assert!(
            face_count(&out) < 12,
            "面數應下降，得到 {}",
            face_count(&out)
        );
        assert!(face_count(&out) >= 4);
        assert_watertight(&out);
        assert!(decimate_qem(&cube(), 0).is_err());
        // 目標不小於現有面數：原樣回傳。
        assert_eq!(face_count(&decimate_qem(&cube(), 12).unwrap()), 12);
    }

    #[test]
    fn decimate_smooth_mesh_and_boundary() {
        // 細分兩層的立方體（192 面）簡化到 96 面。
        let smooth = subsurf_mesh(&cube(), 2).unwrap();
        assert_eq!(face_count(&smooth), 192);
        let out = decimate_qem(&smooth, 96).unwrap();
        assert!(
            face_count(&out) <= 100 && face_count(&out) < 192,
            "得到 {} 面",
            face_count(&out)
        );
        assert_watertight(&out);

        // 開放平面格線：簡化後邊界範圍應保留。
        let n = 5usize;
        let mut positions = Vec::new();
        for y in 0..n {
            for x in 0..n {
                positions.extend_from_slice(&[x as f32 * 10.0, y as f32 * 10.0, 0.0]);
            }
        }
        let mut indices = Vec::new();
        for y in 0..n - 1 {
            for x in 0..n - 1 {
                let a = (y * n + x) as u32;
                let b = a + 1;
                let c = a + n as u32;
                let d = c + 1;
                indices.extend_from_slice(&[a, b, d, a, d, c]);
            }
        }
        let grid = WeldedMesh { positions, indices };
        assert_eq!(face_count(&grid), 32);
        let out = decimate_qem(&grid, 16).unwrap();
        assert!(face_count(&out) < 32);
        let xs: Vec<f32> = out.positions.iter().step_by(3).copied().collect();
        let ys: Vec<f32> = out.positions.iter().skip(1).step_by(3).copied().collect();
        assert_eq!(xs.iter().copied().fold(f32::INFINITY, f32::min), 0.0);
        assert_eq!(xs.iter().copied().fold(f32::NEG_INFINITY, f32::max), 40.0);
        assert_eq!(ys.iter().copied().fold(f32::INFINITY, f32::min), 0.0);
        assert_eq!(ys.iter().copied().fold(f32::NEG_INFINITY, f32::max), 40.0);
    }

    #[test]
    fn shell_cube_volume_and_faces() {
        let closed = shell_mesh(&cube(), 1.0, false).unwrap();
        assert_eq!(face_count(&closed), 24);
        let vol = signed_volume(&closed);
        assert!(vol > 0.0 && vol < 1000.0, "抽殼體積應變小，得到 {vol}");

        let open = shell_mesh(&cube(), 1.0, true).unwrap();
        // 外壁 10 + 內壁 10 + rim 4 邊×2 = 28 面。
        assert_eq!(face_count(&open), 28);
        let vol = signed_volume(&open);
        assert!(vol > 0.0 && vol < 1000.0, "開口抽殼體積應變小，得到 {vol}");
        assert_watertight(&open);
        let max_z = open
            .positions
            .iter()
            .skip(2)
            .step_by(3)
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((max_z - 10.0).abs() < 1e-4);

        assert!(shell_mesh(&cube(), 0.0, false).is_err());
        assert!(shell_mesh(&cube(), 5.0, false).is_err());
    }

    #[test]
    fn bevel_cube_watertight() {
        let out = bevel_mesh(&cube(), 1.0).unwrap();
        assert!(
            face_count(&out) > 12,
            "面數應增加，得到 {}",
            face_count(&out)
        );
        assert_watertight(&out);
        let vol = signed_volume(&out);
        assert!(vol > 0.0 && vol < 1000.0, "倒角體積應略小，得到 {vol}");
        // 寬度夾限：超大寬度也不翻轉、仍水密。
        let wide = bevel_mesh(&cube(), 100.0).unwrap();
        assert_watertight(&wide);
        assert!(signed_volume(&wide) > 0.0);
        assert!(bevel_mesh(&cube(), 0.0).is_err());
        // 開放網格不可倒角。
        let mut open = cube();
        open.indices.truncate(30);
        assert!(bevel_mesh(&open, 1.0).is_err());
    }

    #[test]
    fn subsurf_cube_quadruples_faces() {
        let one = subsurf_mesh(&cube(), 1).unwrap();
        assert_eq!(face_count(&one), 48);
        assert_watertight(&one);
        let two = subsurf_mesh(&cube(), 2).unwrap();
        assert_eq!(face_count(&two), 192);
        let three = subsurf_mesh(&cube(), 3).unwrap();
        assert_eq!(face_count(&three), 768);
        assert!(subsurf_mesh(&cube(), 0).is_err());
        assert!(subsurf_mesh(&cube(), 4).is_err());
    }
}
