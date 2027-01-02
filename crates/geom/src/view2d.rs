//! 目前視圖匯出為平面 2D（SVG／DXF）：相機正交／透視投影＋輪廓線＋隱藏線（工程虛線）。
//! 移植自 V16 `core/export2dView.ts`。純 L0：輸入網格與世界矩陣（欄主序），不依賴任何 GUI／核心。
use crate::{DisplayMesh, LengthUnit, Vec2};
use std::collections::{HashMap, HashSet};

type V3 = [f64; 3];

/// 一個實體的顯示網格與世界矩陣。
pub struct ViewSolid<'a> {
    pub mesh: &'a DisplayMesh,
    pub world: [f64; 16],
}

/// 一個草圖的局部 2D 折線與世界矩陣。
pub struct ViewSketch {
    pub polylines: Vec<Vec<Vec2>>,
    pub world: [f64; 16],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Projected2d {
    /// 可見實線。
    pub polylines: Vec<Vec<Vec2>>,
    /// 被遮蔽的虛線。
    pub hidden_polylines: Vec<Vec<Vec2>>,
    pub size: [f64; 2],
    /// 正規化前的投影座標最小角；polylines 已平移 `-origin`，原座標 = 點 + origin。
    pub origin: [f64; 2],
}

impl Projected2d {
    pub fn is_empty(&self) -> bool {
        self.polylines.is_empty() && self.hidden_polylines.is_empty()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ProjectOpts {
    /// `None`：視線接近座標軸（正軸視圖）用正交，否則透視。
    pub perspective: Option<bool>,
    pub include_hidden: bool,
}

impl Default for ProjectOpts {
    fn default() -> Self {
        Self {
            perspective: None,
            include_hidden: true,
        }
    }
}

#[derive(Clone, Copy)]
struct Seg2 {
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
}

struct Seg3 {
    a: V3,
    b: V3,
    from_solid: bool,
}

struct Tri {
    p: [V3; 3],
    inv_z: [f64; 3],
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    min_z: f64,
    denom: f64,
}

fn normalize(v: V3) -> V3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-12 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn apply(m: &[f64; 16], p: V3) -> V3 {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

fn point_seg_dist(px: f64, py: f64, s: &Seg2) -> f64 {
    let (dx, dy) = (s.bx - s.ax, s.by - s.ay);
    let l2 = dx * dx + dy * dy;
    if l2 < 1e-12 {
        return (px - s.ax).hypot(py - s.ay);
    }
    let t = (((px - s.ax) * dx + (py - s.ay) * dy) / l2).clamp(0.0, 1.0);
    (px - (s.ax + dx * t)).hypot(py - (s.ay + dy * t))
}

/// JS 的 `Math.round`（.5 往正無限）。
fn round_js(x: f64) -> f64 {
    (x + 0.5).floor()
}

fn key2(x: f64, y: f64) -> (i64, i64) {
    (round_js(x * 200.0) as i64, round_js(y * 200.0) as i64)
}

/// 串接線段成折線，並刪除共線的中間點。
fn chain_and_simplify(segs: &[Seg2]) -> Vec<Vec<Vec2>> {
    let mut seen: HashSet<((i64, i64), (i64, i64))> = HashSet::new();
    let mut uniq: Vec<Seg2> = Vec::new();
    for s in segs {
        let (ka, kb) = (key2(s.ax, s.ay), key2(s.bx, s.by));
        if ka == kb {
            continue;
        }
        let key = if ka < kb { (ka, kb) } else { (kb, ka) };
        if seen.insert(key) {
            uniq.push(*s);
        }
    }
    let mut adj: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, s) in uniq.iter().enumerate() {
        adj.entry(key2(s.ax, s.ay)).or_default().push(i);
        adj.entry(key2(s.bx, s.by)).or_default().push(i);
    }
    let mut used = vec![false; uniq.len()];
    let mut raw: Vec<Vec<Vec2>> = Vec::new();
    for i in 0..uniq.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut chain: std::collections::VecDeque<Vec2> =
            [[uniq[i].ax, uniq[i].ay], [uniq[i].bx, uniq[i].by]].into();
        for front in [false, true] {
            loop {
                let end = if front {
                    chain[0]
                } else {
                    chain[chain.len() - 1]
                };
                let k = key2(end[0], end[1]);
                let next = adj.get(&k).and_then(|c| {
                    c.iter().copied().filter(|&ci| !used[ci]).find_map(|ci| {
                        let s = &uniq[ci];
                        if key2(s.ax, s.ay) == k {
                            Some((ci, [s.bx, s.by]))
                        } else if key2(s.bx, s.by) == k {
                            Some((ci, [s.ax, s.ay]))
                        } else {
                            None
                        }
                    })
                });
                let Some((ci, p)) = next else { break };
                used[ci] = true;
                if front {
                    chain.push_front(p);
                } else {
                    chain.push_back(p);
                }
            }
        }
        raw.push(chain.into());
    }
    raw.into_iter()
        .map(|poly| {
            if poly.len() <= 2 {
                return poly;
            }
            let mut out = vec![poly[0]];
            for i in 1..poly.len() - 1 {
                let (a, b, c) = (out[out.len() - 1], poly[i], poly[i + 1]);
                let (abx, aby, acx, acy) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
                let acl = acx.hypot(acy);
                let area = (abx * acy - aby * acx).abs();
                if acl > 1e-6 && area / acl < 1e-3 && abx * acx + aby * acy > 0.0 {
                    continue;
                }
                out.push(b);
            }
            out.push(poly[poly.len() - 1]);
            out
        })
        .collect()
}

fn poly_len(p: &[Vec2]) -> f64 {
    p.windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum()
}

fn poly_segs(polys: &[Vec<Vec2>]) -> Vec<Seg2> {
    polys
        .iter()
        .flat_map(|p| {
            p.windows(2).map(|w| Seg2 {
                ax: w[0][0],
                ay: w[0][1],
                bx: w[1][0],
                by: w[1][1],
            })
        })
        .collect()
}

/// 把目前 3D 視圖投影成平面 2D。正軸視角維持 1:1 mm 正交投影，斜向視角依 3D 透視投影；
/// 與可見實線重合的隱藏線不輸出（工程製圖慣例）。
/// 管線：相機基底 → 世界頂點 → 收集特徵邊/輪廓線/投影三角 →
/// 格線遮蔽分類（實線/虛線）→ 殘線與重合虛線過濾 → 平移正規化。
/// 每段只吃上一段的產出，投影與遮蔽各自收在 Projector / OcclusionGrid。
pub fn project_view_2d(
    solids: &[ViewSolid],
    sketches: &[ViewSketch],
    cam_pos: V3,
    target: V3,
    cam_up: V3,
    opts: ProjectOpts,
) -> Projected2d {
    let (view, right, up, persp) = view_basis(cam_pos, target, cam_up, opts);
    let Some((world_v, sketch_segs, d_ref)) =
        world_vertices(solids, sketches, cam_pos, view)
    else {
        return Projected2d::default();
    };
    let proj = Projector { cam_pos, view, right, up, persp, d_ref };
    let mut tris: Vec<Tri> = Vec::new();
    let mut cand: Vec<Seg3> = Vec::new();
    let mut extent = Extent::new();
    for (s, wv) in solids.iter().zip(&world_v) {
        collect_solid(s, wv, &proj, &mut tris, &mut cand, &mut extent);
    }
    for &(a, b) in &sketch_segs {
        cand.push(Seg3 { a, b, from_solid: false });
        extent.grow(proj.proj(a));
        extent.grow(proj.proj(b));
    }
    if cand.is_empty() || !extent.min_x.is_finite() {
        return Projected2d::default();
    }
    let grid = OcclusionGrid::build(tris, &extent, persp);
    let diag = grid.span_x.hypot(grid.span_y);
    let (visible_segs, raw_hidden, step) =
        classify_segments(&cand, &proj, &grid, diag, opts.include_hidden);
    let vis_polys = drop_slivers(&visible_segs, diag);
    let hid_polys = filter_hidden(&raw_hidden, &vis_polys, diag, step);
    normalize_output(vis_polys, hid_polys)
}

/// 相機基底（view/right/up）與是否透視：視線接近座標軸（正軸視圖）用正交。
fn view_basis(cam_pos: V3, target: V3, cam_up: V3, opts: ProjectOpts) -> (V3, V3, V3, bool) {
    let view = normalize([
        target[0] - cam_pos[0],
        target[1] - cam_pos[1],
        target[2] - cam_pos[2],
    ]);
    let mut right = cross(view, cam_up);
    if dot(right, right).sqrt() < 1e-6 {
        let fb = if view[2].abs() < 0.9 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        right = cross(view, fb);
    }
    let right = normalize(right);
    let up = normalize(cross(right, view));
    let max_axis = view.iter().map(|v| v.abs()).fold(0.0, f64::max);
    let persp = opts.perspective.unwrap_or(max_axis < 0.9995);
    (view, right, up, persp)
}

/// 世界座標頂點與草圖線段，並求場景中心深度 d_ref；場景為空回 `None`。
fn world_vertices(
    solids: &[ViewSolid],
    sketches: &[ViewSketch],
    cam_pos: V3,
    view: V3,
) -> Option<(Vec<Vec<V3>>, Vec<(V3, V3)>, f64)> {
    // 世界座標頂點，並求場景中心深度 dRef
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut grow = |p: V3| {
        for c in 0..3 {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    };
    let world_v: Vec<Vec<V3>> = solids
        .iter()
        .map(|s| {
            s.mesh
                .positions
                .chunks_exact(3)
                .map(|p| {
                    let w = apply(
                        &s.world,
                        [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])],
                    );
                    grow(w);
                    w
                })
                .collect()
        })
        .collect();
    let mut sketch_segs: Vec<(V3, V3)> = Vec::new();
    for sk in sketches {
        for poly in &sk.polylines {
            for w in poly.windows(2) {
                let a = apply(&sk.world, [w[0][0], w[0][1], 0.0]);
                let b = apply(&sk.world, [w[1][0], w[1][1], 0.0]);
                grow(a);
                grow(b);
                sketch_segs.push((a, b));
            }
        }
    }
    if !lo[0].is_finite() {
        return None;
    }
    let center = [
        (lo[0] + hi[0]) / 2.0,
        (lo[1] + hi[1]) / 2.0,
        (lo[2] + hi[2]) / 2.0,
    ];
    let d_ref = dot(
        [
            center[0] - cam_pos[0],
            center[1] - cam_pos[1],
            center[2] - cam_pos[2],
        ],
        view,
    )
    .max(1.0);
    Some((world_v, sketch_segs, d_ref))
}

/// 投影器：世界點 → 投影平面座標（x, y）＋深度 z。透視時以場景中心
/// 深度 d_ref 為基準縮放，正軸視圖維持 1:1 mm。
struct Projector {
    cam_pos: V3,
    view: V3,
    right: V3,
    up: V3,
    persp: bool,
    d_ref: f64,
}

impl Projector {
    fn proj(&self, w: V3) -> V3 {
        let d = [w[0] - self.cam_pos[0], w[1] - self.cam_pos[1], w[2] - self.cam_pos[2]];
        let depth = dot(d, self.view);
        if self.persp {
            let zc = depth.max(0.1);
            let k = self.d_ref / zc;
            [dot(d, self.right) * k, dot(d, self.up) * k, zc]
        } else {
            [dot(w, self.right), dot(w, self.up), depth]
        }
    }
}

/// 投影後座標的包圍盒（x/y 定格線範圍，z 定遮蔽容差）。
struct Extent {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    min_z: f64,
    max_z: f64,
}

impl Extent {
    fn new() -> Self {
        Self {
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
            min_z: f64::INFINITY,
            max_z: f64::NEG_INFINITY,
        }
    }

    fn grow(&mut self, p: V3) {
            self.min_x = self.min_x.min(p[0]);
            self.max_x = self.max_x.max(p[0]);
            self.min_y = self.min_y.min(p[1]);
            self.max_y = self.max_y.max(p[1]);
            self.min_z = self.min_z.min(p[2]);
            self.max_z = self.max_z.max(p[2]);
    }
}

/// 一個實體：投影頂點更新包圍盒，特徵邊與輪廓線收進候選線段。
fn collect_solid(
    s: &ViewSolid,
    wv: &[V3],
    proj: &Projector,
    tris: &mut Vec<Tri>,
    cand: &mut Vec<Seg3>,
    extent: &mut Extent,
) {
    let pv: Vec<V3> = wv.iter().map(|&w| proj.proj(w)).collect();
    pv.iter().for_each(|&p| extent.grow(p));
    collect_edges(s, cand);
    collect_tris(s, wv, &pv, tris, cand);
}

/// 實體的特徵邊（mesh.edges）收進候選線段。
fn collect_edges(s: &ViewSolid, cand: &mut Vec<Seg3>) {
    for e in s.mesh.edges.chunks_exact(6) {
        let a = apply(
            &s.world,
            [f64::from(e[0]), f64::from(e[1]), f64::from(e[2])],
        );
        let b = apply(
            &s.world,
            [f64::from(e[3]), f64::from(e[4]), f64::from(e[5])],
        );
        cand.push(Seg3 {
            a,
            b,
            from_solid: true,
        });
    }
}

/// 投影三角形（遮蔽查詢用）與輪廓線：一邊相鄰面朝向相機、另一邊背向。
fn collect_tris(s: &ViewSolid, wv: &[V3], pv: &[V3], tris: &mut Vec<Tri>, cand: &mut Vec<Seg3>) {
    let qkey = |p: V3| {
        (
            round_js(p[0] * 1e3) as i64,
            round_js(p[1] * 1e3) as i64,
            round_js(p[2] * 1e3) as i64,
        )
    };
    // 輪廓線：一邊相鄰面朝向相機、另一邊背向
    let mut order: Vec<(V3, V3, Vec<f64>)> = Vec::new();
    let mut index: HashMap<((i64, i64, i64), (i64, i64, i64)), usize> = HashMap::new();
    for t in s.mesh.indices.chunks_exact(3) {
        let ids = [t[0] as usize, t[1] as usize, t[2] as usize];
        if ids.iter().any(|&i| i >= pv.len()) {
            continue;
        }
        let [p0, p1, p2] = ids.map(|i| pv[i]);
        let denom = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
        if denom.abs() > 1e-8 {
            tris.push(Tri {
                p: [p0, p1, p2],
                inv_z: [
                    1.0 / p0[2].max(0.1),
                    1.0 / p1[2].max(0.1),
                    1.0 / p2[2].max(0.1),
                ],
                min_x: p0[0].min(p1[0]).min(p2[0]),
                max_x: p0[0].max(p1[0]).max(p2[0]),
                min_y: p0[1].min(p1[1]).min(p2[1]),
                max_y: p0[1].max(p1[1]).max(p2[1]),
                min_z: p0[2].min(p1[2]).min(p2[2]),
                denom,
            });
        }
        for (u, v) in [(ids[0], ids[1]), (ids[1], ids[2]), (ids[2], ids[0])] {
            let (a, b) = (wv[u], wv[v]);
            let (ku, kv) = (qkey(a), qkey(b));
            if ku == kv {
                continue;
            }
            let key = if ku < kv { (ku, kv) } else { (kv, ku) };
            match index.get(&key) {
                Some(&i) => order[i].2.push(denom),
                None => {
                    index.insert(key, order.len());
                    order.push((a, b, vec![denom]));
                }
            }
        }
    }
    for (a, b, areas) in order {
        if areas.len() >= 2
            && areas.iter().any(|&x| x > 1e-6)
            && areas.iter().any(|&x| x < -1e-6)
        {
            cand.push(Seg3 {
                a,
                b,
                from_solid: true,
            });
        }
    }
}

/// 2D 格線加速遮蔽查詢的格子座標。
const GRID_G: usize = 48;

fn grid_cell(min_x: f64, min_y: f64, span_x: f64, span_y: f64, x: f64, y: f64) -> (usize, usize) {
    let c = |v: f64, lo: f64, span: f64| {
        (((v - lo) / span * GRID_G as f64).floor().max(0.0) as usize).min(GRID_G - 1)
    };
    (c(x, min_x, span_x), c(y, min_y, span_y))
}

/// 遮蔽查詢：投影三角形分進 2D 格線，點是否被更近的面擋住。
struct OcclusionGrid {
    tris: Vec<Tri>,
    grid: Vec<Vec<usize>>,
    min_x: f64,
    min_y: f64,
    span_x: f64,
    span_y: f64,
    eps: f64,
    persp: bool,
}

impl OcclusionGrid {
    fn build(tris: Vec<Tri>, extent: &Extent, persp: bool) -> Self {
        let span_x = (extent.max_x - extent.min_x).max(1e-3);
        let span_y = (extent.max_y - extent.min_y).max(1e-3);
        let mut grid: Vec<Vec<usize>> = vec![Vec::new(); GRID_G * GRID_G];
        for (ti, t) in tris.iter().enumerate() {
            let (gx0, gy0) =
                grid_cell(extent.min_x, extent.min_y, span_x, span_y, t.min_x, t.min_y);
            let (gx1, gy1) =
                grid_cell(extent.min_x, extent.min_y, span_x, span_y, t.max_x, t.max_y);
            for gy in gy0..=gy1 {
                for gx in gx0..=gx1 {
                    grid[gy * GRID_G + gx].push(ti);
                }
            }
        }
        let z_span = extent.max_z - extent.min_z;
        let eps = (if z_span.is_finite() { z_span } else { 10.0 } * 5e-4).max(0.05);
        Self {
            tris,
            grid,
            min_x: extent.min_x,
            min_y: extent.min_y,
            span_x,
            span_y,
            eps,
            persp,
        }
    }

    fn visible(&self, x: f64, y: f64, z: f64) -> bool {
            if self.tris.is_empty() {
                return true;
            }
            let (gx, gy) = grid_cell(self.min_x, self.min_y, self.span_x, self.span_y, x, y);
            for &ti in &self.grid[gy * GRID_G + gx] {
                let t = &self.tris[ti];
                if t.min_z >= z - self.eps
                    || x < t.min_x - 1e-4
                    || x > t.max_x + 1e-4
                    || y < t.min_y - 1e-4
                    || y > t.max_y + 1e-4
                {
                    continue;
                }
                let [p0, p1, p2] = t.p;
                let (dx, dy) = (x - p0[0], y - p0[1]);
                let u = (dx * (p2[1] - p0[1]) - dy * (p2[0] - p0[0])) / t.denom;
                if u <= 1e-4 || u >= 1.0 - 1e-4 {
                    continue;
                }
                let v = ((p1[0] - p0[0]) * dy - (p1[1] - p0[1]) * dx) / t.denom;
                if v <= 1e-4 || u + v >= 1.0 - 1e-4 {
                    continue;
                }
                let z_tri = if self.persp {
                    let iz = t.inv_z[0] + u * (t.inv_z[1] - t.inv_z[0]) + v * (t.inv_z[2] - t.inv_z[0]);
                    if iz > 1e-9 { 1.0 / iz } else { p0[2] }
                } else {
                    p0[2] + u * (p1[2] - p0[2]) + v * (p2[2] - p0[2])
                };
                if z_tri < z - self.eps {
                    return false;
                }
            }
            true
    }
}

/// 全部候選線段分類成可見實線與原始虛線；回傳取樣步長供虛線過濾用。
fn classify_segments(
    cand: &[Seg3],
    proj: &Projector,
    grid: &OcclusionGrid,
    diag: f64,
    include_hidden: bool,
) -> (Vec<Seg2>, Vec<Seg2>, f64) {
    let step = (diag / 220.0).max(0.4);
    let mut visible_segs: Vec<Seg2> = Vec::new();
    let mut raw_hidden: Vec<Seg2> = Vec::new();
    for s in cand {
        classify_one(s, proj, grid, step, include_hidden, &mut visible_segs, &mut raw_hidden);
    }
    (visible_segs, raw_hidden, step)
}

/// 一條候選線段沿長度取樣判可見性，切換點二分細修，實線與虛線銜接。
fn classify_one(
    s: &Seg3,
    proj: &Projector,
    grid: &OcclusionGrid,
    step: f64,
    include_hidden: bool,
    visible_segs: &mut Vec<Seg2>,
    raw_hidden: &mut Vec<Seg2>,
) {
    let (pa, pb) = (proj.proj(s.a), proj.proj(s.b));
    let len2d = (pb[0] - pa[0]).hypot(pb[1] - pa[1]);
    if len2d < 1e-4 {
        return;
    }
    let n = ((len2d / step).ceil() as usize).clamp(1, 64);
    let at = |t: f64| {
        [
            pa[0] + (pb[0] - pa[0]) * t,
            pa[1] + (pb[1] - pa[1]) * t,
            pa[2] + (pb[2] - pa[2]) * t,
        ]
    };
    let vis_at = |t: f64| {
        let p = at(t);
        grid.visible(p[0], p[1], p[2])
    };
    let vis: Vec<bool> = (0..n)
        .map(|i| vis_at((i as f64 + 0.5) / n as f64))
        .collect();
    // 預先求出各段交界的切換點，讓實線與虛線銜接
    let mut split = vec![0.0; n + 1];
    split[n] = 1.0;
    for i in 1..n {
        split[i] = if vis[i - 1] == vis[i] {
            i as f64 / n as f64
        } else {
            let (mut lo_t, mut hi_t) =
                ((i as f64 - 0.5) / n as f64, (i as f64 + 0.5) / n as f64);
            for _ in 0..4 {
                let mid = (lo_t + hi_t) / 2.0;
                if vis_at(mid) == vis[i - 1] {
                    lo_t = mid;
                } else {
                    hi_t = mid;
                }
            }
            (lo_t + hi_t) / 2.0
        };
    }
    let mut i = 0;
    while i < n {
        let cur = vis[i];
        let start = i;
        while i < n && vis[i] == cur {
            i += 1;
        }
        let (p0, p1) = (at(split[start]), at(split[i]));
        if (p1[0] - p0[0]).hypot(p1[1] - p0[1]) > 1e-3 {
            let seg = Seg2 {
                ax: p0[0],
                ay: p0[1],
                bx: p1[0],
                by: p1[1],
            };
            if cur {
                visible_segs.push(seg);
            } else if include_hidden && s.from_solid {
                raw_hidden.push(seg);
            }
        }
    }
}

fn drop_slivers(visible_segs: &[Seg2], diag: f64) -> Vec<Vec<Vec2>> {
    // 串接可見實線，移除貼在長外框上的微小切邊殘線
    let mut vis_polys = chain_and_simplify(&visible_segs);
    let vis_list = poly_segs(&vis_polys);
    let sliver_tol = (diag * 8e-4).max(0.03);
    vis_polys.retain(|poly| {
        let len = poly_len(poly);
        if len >= diag * 0.03 {
            return true;
        }
        let m = poly[poly.len() / 2];
        let (first, last) = (poly[0], poly[poly.len() - 1]);
        !vis_list.iter().any(|seg| {
            (seg.bx - seg.ax).hypot(seg.by - seg.ay) > len * 2.0
                && point_seg_dist(first[0], first[1], seg) < sliver_tol
                && point_seg_dist(m[0], m[1], seg) < sliver_tol
                && point_seg_dist(last[0], last[1], seg) < sliver_tol
        })
    });
    vis_polys
}

fn filter_hidden(
    raw_hidden: &[Seg2],
    vis_polys: &[Vec<Vec2>],
    diag: f64,
    step: f64,
) -> Vec<Vec<Vec2>> {
    // 與可見實線重合的虛線不輸出
    let clean = poly_segs(vis_polys);
    let dist_vis = |x: f64, y: f64| {
        clean
            .iter()
            .map(|s| point_seg_dist(x, y, s))
            .fold(f64::INFINITY, f64::min)
    };
    let overlap_tol = (diag * 1.2e-3).max(0.04);
    let mut hid_segs: Vec<Seg2> = Vec::new();
    for h in raw_hidden {
        let hl = (h.bx - h.ax).hypot(h.by - h.ay);
        let sub = ((hl / (step * 1.5)).ceil() as usize).clamp(1, 32);
        for k in 0..sub {
            let (t0, t1) = (k as f64 / sub as f64, (k + 1) as f64 / sub as f64);
            let (sx0, sy0) = (h.ax + (h.bx - h.ax) * t0, h.ay + (h.by - h.ay) * t0);
            let (sx1, sy1) = (h.ax + (h.bx - h.ax) * t1, h.ay + (h.by - h.ay) * t1);
            let q1 = dist_vis(sx0 + (sx1 - sx0) * 0.25, sy0 + (sy1 - sy0) * 0.25);
            let q3 = dist_vis(sx0 + (sx1 - sx0) * 0.75, sy0 + (sy1 - sy0) * 0.75);
            if q1 > overlap_tol || q3 > overlap_tol {
                hid_segs.push(Seg2 {
                    ax: sx0,
                    ay: sy0,
                    bx: sx1,
                    by: sy1,
                });
            }
        }
    }
    let hid_polys = chain_and_simplify(&hid_segs);
    hid_polys
}

/// 平移到原點並算尺寸；兩邊都空回空結果。
fn normalize_output(vis_polys: Vec<Vec<Vec2>>, hid_polys: Vec<Vec<Vec2>>) -> Projected2d {
    if vis_polys.is_empty() && hid_polys.is_empty() {
        return Projected2d::default();
    }
    let (mut p_min_x, mut p_min_y, mut p_max_x, mut p_max_y) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for p in vis_polys.iter().chain(&hid_polys).flatten() {
        p_min_x = p_min_x.min(p[0]);
        p_max_x = p_max_x.max(p[0]);
        p_min_y = p_min_y.min(p[1]);
        p_max_y = p_max_y.max(p[1]);
    }
    let shift = |list: Vec<Vec<Vec2>>| -> Vec<Vec<Vec2>> {
        list.into_iter()
            .map(|poly| {
                poly.into_iter()
                    .map(|p| [p[0] - p_min_x, p[1] - p_min_y])
                    .collect()
            })
            .collect()
    };
    Projected2d {
        polylines: shift(vis_polys),
        hidden_polylines: shift(hid_polys),
        size: [p_max_x - p_min_x, p_max_y - p_min_y],
        origin: [p_min_x, p_min_y],
    }
}

/// 四捨五入到 4 位小數的數字文字（不輸出 `-0`、不用科學記號）。
fn fmt4(n: f64) -> String {
    fmt_dec(n, 4)
}

/// 四捨五入到 `dec` 位小數（不輸出 `-0`）。單位越大（km/mi）需要越多位，
/// 否則一般零件的座標會被捨入成 0。
fn fmt_dec(n: f64, dec: usize) -> String {
    let k = 10f64.powi(dec as i32);
    let r = round_js(n * k) / k;
    if r == 0.0 { "0".into() } else { r.to_string() }
}

/// 某單位匯出座標需要的小數位數：mm 基準 4 位，再補單位倍率的位數。
fn unit_decimals(unit: LengthUnit) -> usize {
    4 + unit.mm_per_unit().log10().ceil().max(0.0) as usize
}

fn is_closed(poly: &[Vec2]) -> bool {
    poly.len() >= 4
        && (poly[0][0] - poly[poly.len() - 1][0]).hypot(poly[0][1] - poly[poly.len() - 1][1]) < 1e-2
}

fn svg_path(list: &[Vec<Vec2>], h: f64, margin: f64, dec: usize) -> String {
    list.iter()
        .filter(|p| p.len() >= 2)
        .map(|poly| {
            let closed = is_closed(poly);
            let pts = if closed {
                &poly[..poly.len() - 1]
            } else {
                &poly[..]
            };
            let mut cmds: Vec<String> = pts
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    format!(
                        "{}{},{}",
                        if i == 0 { 'M' } else { 'L' },
                        fmt_dec(p[0] + margin, dec),
                        fmt_dec(h - p[1] + margin, dec)
                    )
                })
                .collect();
            if closed {
                cmds.push("Z".into());
            }
            cmds.join(" ")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn dash_gap(span: f64) -> (f64, f64) {
    let dash = (span.clamp(0.0, f64::MAX) * 0.06).clamp(1.2, 4.0);
    let dash = round_js(dash * 100.0) / 100.0;
    (dash, round_js(dash * 55.0) / 100.0)
}

/// 把投影（mm）縮放到目標單位的副本，供 SVG/DXF 匯出全縮放
/// （座標、尺寸、邊界、線寬與虛線間距都跟著縮放）。
fn scaled_view(view: &Projected2d, unit: LengthUnit) -> Projected2d {
    if unit.is_mm() {
        return view.clone();
    }
    let k = 1.0 / unit.mm_per_unit();
    let scale = |list: &[Vec<Vec2>]| -> Vec<Vec<Vec2>> {
        list.iter()
            .map(|poly| poly.iter().map(|p| [p[0] * k, p[1] * k]).collect())
            .collect()
    };
    Projected2d {
        polylines: scale(&view.polylines),
        hidden_polylines: scale(&view.hidden_polylines),
        size: [view.size[0] * k, view.size[1] * k],
        origin: [view.origin[0] * k, view.origin[1] * k],
    }
}

/// 平面 SVG（可見實線＋被遮蔽工程虛線）。座標與 width/height 以 `unit` 宣告；
/// SVG 後綴只支援 mm/cm/in，不支援的單位退回 mm（呼叫端應先說明）。
pub fn format_view_svg(view: &Projected2d, margin_mm: f64, unit: LengthUnit) -> String {
    let unit = if unit.svg_supported() {
        unit
    } else {
        LengthUnit::Mm
    };
    let scaled = scaled_view(view, unit);
    let view = &scaled;
    let margin_mm = margin_mm / unit.mm_per_unit();
    let code = unit.code();
    let [w, h] = view.size;
    let min_size = 1.0 / unit.mm_per_unit();
    let (ww, hh) = (
        (w + margin_mm * 2.0).max(min_size),
        (h + margin_mm * 2.0).max(min_size),
    );
    // 虛線間距與線寬先以 mm 決定再縮放，避免 clamp 門檻在小單位下失真
    let (dash_mm, gap_mm) = dash_gap(w.max(h) * unit.mm_per_unit());
    let (dash, gap) = (dash_mm / unit.mm_per_unit(), gap_mm / unit.mm_per_unit());
    let dec = unit_decimals(unit);
    let stroke_hidden = fmt_dec(0.2 / unit.mm_per_unit(), dec);
    let stroke_visible = fmt_dec(0.3 / unit.mm_per_unit(), dec);
    let mut lines = vec![
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>".to_owned(),
        "<!-- Generator: Drawing123D 2D View Export -->".to_owned(),
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" data-generator=\"Drawing123D\" width=\"{}{}\" height=\"{}{}\" viewBox=\"0 0 {} {}\">",
            fmt_dec(ww, dec),
            code,
            fmt_dec(hh, dec),
            code,
            fmt_dec(ww, dec),
            fmt_dec(hh, dec)
        ),
    ];
    let hid = svg_path(&view.hidden_polylines, h, margin_mm, dec);
    if !hid.is_empty() {
        lines.push("  <g id=\"HIDDEN\">".into());
        lines.push(format!(
            "    <path fill=\"none\" stroke=\"#666666\" stroke-width=\"{stroke_hidden}\" stroke-dasharray=\"{dash},{gap}\" stroke-linecap=\"butt\" stroke-linejoin=\"round\" d=\"{hid}\"/>"
        ));
        lines.push("  </g>".into());
    }
    let vis = svg_path(&view.polylines, h, margin_mm, dec);
    if !vis.is_empty() {
        lines.push("  <g id=\"VISIBLE\">".into());
        lines.push(format!("    <path fill=\"none\" stroke=\"#000000\" stroke-width=\"{stroke_visible}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" d=\"{vis}\"/>"));
        lines.push("  </g>".into());
    }
    lines.push("</svg>".into());
    lines.join("\n")
}

fn dxf_entities(lines: &mut Vec<String>, list: &[Vec<Vec2>], layer: &str, ltype: &str, dec: usize) {
    let mut push = |items: &[&str]| lines.extend(items.iter().map(|s| (*s).to_owned()));
    for poly in list {
        if poly.len() < 2 {
            continue;
        }
        if poly.len() == 2 {
            push(&["0", "LINE", "8", layer, "6", ltype]);
            for (code, v) in [
                ("10", poly[0][0]),
                ("20", poly[0][1]),
                ("11", poly[1][0]),
                ("21", poly[1][1]),
            ] {
                push(&[code, &fmt_dec(v, dec)]);
            }
        } else {
            let closed = (poly[0][0] - poly[poly.len() - 1][0])
                .hypot(poly[0][1] - poly[poly.len() - 1][1])
                < 1e-2;
            let pts = if closed {
                &poly[..poly.len() - 1]
            } else {
                &poly[..]
            };
            push(&[
                "0",
                "LWPOLYLINE",
                "8",
                layer,
                "6",
                ltype,
                "90",
                &pts.len().to_string(),
                "70",
                if closed { "1" } else { "0" },
            ]);
            for p in pts {
                push(&["10", &fmt_dec(p[0], dec), "20", &fmt_dec(p[1], dec)]);
            }
        }
    }
}

/// 平面 DXF，含 CONTINUOUS 實線與 HIDDEN 虛線圖層；座標以 `unit` 縮放並
/// 以 `$INSUNITS` 宣告（七種單位全支援）。
pub fn format_view_dxf(view: &Projected2d, unit: LengthUnit) -> String {
    let scaled = scaled_view(view, unit);
    let view = &scaled;
    let insunits = unit.dxf_insunits().to_string();
    let (dash_mm, gap_mm) =
        dash_gap((view.size[0].max(view.size[1]) * unit.mm_per_unit()).max(10.0));
    let (dash, gap) = (dash_mm / unit.mm_per_unit(), gap_mm / unit.mm_per_unit());
    let pattern = dash + gap;
    let dec = unit_decimals(unit);
    let (pattern, dash_s, gap_s) = (
        fmt_dec(pattern, dec),
        fmt_dec(dash, dec),
        fmt_dec(-gap, dec),
    );
    let mut lines: Vec<String> = [
        "0",
        "SECTION",
        "2",
        "HEADER",
        "9",
        "$INSUNITS",
        "70",
        &insunits,
        "0",
        "ENDSEC",
        "0",
        "SECTION",
        "2",
        "TABLES",
        "0",
        "TABLE",
        "2",
        "LTYPE",
        "70",
        "2",
        "0",
        "LTYPE",
        "2",
        "CONTINUOUS",
        "70",
        "0",
        "3",
        "Solid line",
        "72",
        "65",
        "73",
        "0",
        "40",
        "0.0",
        "0",
        "LTYPE",
        "2",
        "HIDDEN",
        "70",
        "0",
        "3",
        "Hidden __ __",
        "72",
        "65",
        "73",
        "2",
        "40",
        &pattern,
        "49",
        &dash_s,
        "49",
        &gap_s,
        "0",
        "ENDTAB",
        "0",
        "TABLE",
        "2",
        "LAYER",
        "70",
        "2",
        "0",
        "LAYER",
        "2",
        "0",
        "70",
        "0",
        "62",
        "7",
        "6",
        "CONTINUOUS",
        "0",
        "LAYER",
        "2",
        "HIDDEN",
        "70",
        "0",
        "62",
        "8",
        "6",
        "HIDDEN",
        "0",
        "ENDTAB",
        "0",
        "ENDSEC",
        "0",
        "SECTION",
        "2",
        "ENTITIES",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    dxf_entities(&mut lines, &view.hidden_polylines, "HIDDEN", "HIDDEN", dec);
    dxf_entities(&mut lines, &view.polylines, "0", "CONTINUOUS", dec);
    lines.extend(["0", "ENDSEC", "0", "EOF"].map(str::to_owned));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BBox;

    const ID: [f64; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];

    fn box_mesh(w: f32, d: f32, h: f32) -> DisplayMesh {
        let v = [
            [0.0, 0.0, 0.0],
            [w, 0.0, 0.0],
            [w, d, 0.0],
            [0.0, d, 0.0],
            [0.0, 0.0, h],
            [w, 0.0, h],
            [w, d, h],
            [0.0, d, h],
        ];
        let indices = vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4,
            7, 1, 2, 6, 1, 6, 5,
        ];
        let edges: Vec<f32> = [
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 0),
            (4, 5),
            (5, 6),
            (6, 7),
            (7, 4),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ]
        .iter()
        .flat_map(|&(a, b)| [v[a], v[b]].concat())
        .collect();
        DisplayMesh {
            positions: v.concat(),
            normals: vec![],
            uv: Vec::new(),
            indices,
            faces: vec![],
            edge_ranges: vec![],
            edges,
            volume: f64::from(w * d * h),
            bbox: BBox {
                min: [0.0; 3],
                max: [f64::from(w), f64::from(d), f64::from(h)],
            },
        }
    }

    #[test]
    fn top_view_is_one_to_one_orthographic_rectangle() {
        let m = box_mesh(20.0, 10.0, 5.0);
        let solids = [ViewSolid {
            mesh: &m,
            world: ID,
        }];
        let p = project_view_2d(
            &solids,
            &[],
            [10.0, 5.0, 100.0],
            [10.0, 5.0, 0.0],
            [0.0, 1.0, 0.0],
            ProjectOpts::default(),
        );
        assert!(
            (p.size[0] - 20.0).abs() < 1e-6 && (p.size[1] - 10.0).abs() < 1e-6,
            "{:?}",
            p.size
        );
        assert_eq!(p.polylines.len(), 1);
        assert!(p.hidden_polylines.is_empty());
        assert!(is_closed(&p.polylines[0]));
    }

    #[test]
    fn oblique_view_has_hidden_lines_and_both_formats() {
        let m = box_mesh(20.0, 10.0, 5.0);
        let solids = [ViewSolid {
            mesh: &m,
            world: ID,
        }];
        let p = project_view_2d(
            &solids,
            &[],
            [60.0, -80.0, 50.0],
            [10.0, 5.0, 2.5],
            [0.0, 0.0, 1.0],
            ProjectOpts::default(),
        );
        assert!(
            !p.polylines.is_empty() && !p.hidden_polylines.is_empty(),
            "vis {} hid {}",
            p.polylines.len(),
            p.hidden_polylines.len()
        );
        let no_hidden = project_view_2d(
            &solids,
            &[],
            [60.0, -80.0, 50.0],
            [10.0, 5.0, 2.5],
            [0.0, 0.0, 1.0],
            ProjectOpts {
                include_hidden: false,
                ..Default::default()
            },
        );
        assert!(no_hidden.hidden_polylines.is_empty());
        let svg = format_view_svg(&p, 2.0, LengthUnit::Mm);
        assert!(
            svg.contains("<g id=\"HIDDEN\">")
                && svg.contains("<g id=\"VISIBLE\">")
                && svg.contains("mm\" height=\"")
        );
        let dxf = format_view_dxf(&p, LengthUnit::Mm);
        assert!(dxf.contains("$INSUNITS") && dxf.ends_with("EOF") && dxf.contains("HIDDEN"));
    }

    #[test]
    fn world_matrix_moves_part_but_not_size_and_sketch_only_works() {
        let m = box_mesh(20.0, 10.0, 5.0);
        let mut moved = ID;
        moved[12] = 500.0;
        moved[13] = -300.0;
        let p = project_view_2d(
            &[ViewSolid {
                mesh: &m,
                world: moved,
            }],
            &[],
            [510.0, -295.0, 100.0],
            [510.0, -295.0, 0.0],
            [0.0, 1.0, 0.0],
            ProjectOpts::default(),
        );
        assert!((p.size[0] - 20.0).abs() < 1e-6 && (p.size[1] - 10.0).abs() < 1e-6);
        let sk = ViewSketch {
            polylines: vec![vec![
                [0.0, 0.0],
                [30.0, 0.0],
                [30.0, 15.0],
                [0.0, 15.0],
                [0.0, 0.0],
            ]],
            world: ID,
        };
        let p = project_view_2d(
            &[],
            &[sk],
            [15.0, 7.5, 100.0],
            [15.0, 7.5, 0.0],
            [0.0, 1.0, 0.0],
            ProjectOpts::default(),
        );
        assert_eq!(p.polylines.len(), 1);
        assert!((p.size[0] - 30.0).abs() < 1e-6 && (p.size[1] - 15.0).abs() < 1e-6);
        assert!(p.hidden_polylines.is_empty());
        let svg = format_view_svg(&p, 2.0, LengthUnit::Mm);
        assert!(
            svg.contains("width=\"34mm\" height=\"19mm\"") && svg.contains("Z"),
            "{svg}"
        );
    }

    #[test]
    fn svg_dxf_units_scale_and_declare() {
        let sk = ViewSketch {
            polylines: vec![vec![
                [0.0, 0.0],
                [25.4, 0.0],
                [25.4, 12.7],
                [0.0, 12.7],
                [0.0, 0.0],
            ]],
            world: ID,
        };
        let p = project_view_2d(
            &[],
            &[sk],
            [12.7, 6.35, 100.0],
            [12.7, 6.35, 0.0],
            [0.0, 1.0, 0.0],
            ProjectOpts::default(),
        );
        // in：25.4mm 寬 + 兩側 2mm 邊界 = 29.4mm = 1.15748in
        let svg = format_view_svg(&p, 2.0, LengthUnit::In);
        assert!(svg.contains("width=\"1.15748in\""), "{svg}");
        // cm
        let svg = format_view_svg(&p, 2.0, LengthUnit::Cm);
        assert!(svg.contains("width=\"2.94cm\""), "{svg}");
        // m 不支援 SVG 後綴，退回 mm
        let svg = format_view_svg(&p, 2.0, LengthUnit::M);
        assert!(svg.contains("width=\"29.4mm\""), "{svg}");
        // DXF 七種單位宣告與座標縮放
        for (unit, code) in [
            (LengthUnit::In, "1"),
            (LengthUnit::Ft, "2"),
            (LengthUnit::Mi, "3"),
            (LengthUnit::Mm, "4"),
            (LengthUnit::Cm, "5"),
            (LengthUnit::M, "6"),
            (LengthUnit::Km, "7"),
        ] {
            let dxf = format_view_dxf(&p, unit);
            assert!(
                dxf.contains(&format!("$INSUNITS\n70\n{code}")),
                "{unit:?} {dxf}"
            );
        }
        let dxf = format_view_dxf(&p, LengthUnit::In);
        assert!(dxf.contains("\n1\n") || dxf.contains("1.0"), "{dxf}");
    }

    #[test]
    fn nothing_to_project_is_empty() {
        let p = project_view_2d(
            &[],
            &[],
            [0.0, 0.0, 10.0],
            [0.0; 3],
            [0.0, 1.0, 0.0],
            ProjectOpts::default(),
        );
        assert!(p.is_empty() && p.size == [0.0, 0.0]);
        assert_eq!(fmt4(-0.00001), "0");
        assert_eq!(fmt4(2.5), "2.5");
    }
}
