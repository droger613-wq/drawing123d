//! 曲面分區：每一輪用 RANSAC 找出最多內點的解析曲面，取內點中最大的相連群，
//! 重新擬合後沿鄰接關係往外長，再從剩下的三角形重複（`docs/p5r-plan.md` §5.2）。
//!
//! 不用 `Instant`、執行緒與檔案 IO；隨機數來自固定種子，同一輸入的結果完全相同。

use std::collections::BTreeMap;

use crate::adjacency::tri_neighbors;
use crate::fit::{
    TriSample, cone_from_three, cone_refit, cylinder_from_two, cylinder_refit, samples_from_mesh,
    sphere_from_two, sphere_refit, torus_from_samples,
};
use crate::primitive::{V3, add, cross, dot, norm, scale, sub};
use crate::refine::refine;
use crate::Primitive;

/// 計分時最多抽樣的三角形數，固定上限讓每次假設的成本不隨網格變大。
const PROBE_SIZE: usize = 300;

/// 分區參數。長度單位與網格相同（mm）。
#[derive(Clone, Copy, Debug)]
pub struct SegmentOptions {
    /// 內點距離容差（點到曲面距離的上限）
    pub dist_tol: f64,
    /// 內點法線與曲面法線的最大夾角（度）
    pub angle_deg: f64,
    /// 半徑下限；比它小的假設直接丟掉，避免把雜訊當成小圓柱
    pub min_radius: f64,
    /// 半徑上限
    pub max_radius: f64,
    /// 一張曲面至少要有的三角形數
    pub min_triangles: usize,
    /// RANSAC 迭代次數
    pub iterations: u32,
    /// 隨機種子
    pub seed: u64,
}

impl SegmentOptions {
    /// 依網格對角線長度決定的預設值。
    pub fn for_diagonal(diag: f64) -> Self {
        Self {
            dist_tol: (diag * 3e-4).max(0.025),
            angle_deg: 20.0,
            min_radius: (diag * 1e-3).max(0.05),
            max_radius: diag * 2.0,
            min_triangles: 4,
            iterations: 1000,
            seed: 0x5EED,
        }
    }
}

/// 一張被辨識出的曲面，`triangles` 是實際標到這張曲面的三角形數。
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub primitive: Primitive,
    pub triangles: u32,
}

/// 分區結果。`labels[t]` 是三角形 `t` 的曲面編號（對應 `surfaces` 的索引），-1 表示沒有歸到任何曲面。
#[derive(Debug, Default)]
pub struct Segmentation {
    pub labels: Vec<i32>,
    pub surfaces: Vec<Surface>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SegmentError {
    /// `components` 的長度和三角形數不同
    ComponentCountMismatch,
    /// 索引數不是三的倍數，或有索引超出頂點數
    BadIndices,
}

/// 把每個 component（>= 0）的三角形分成曲面。`components[t] < 0` 的三角形不參與，標號為 -1。
pub fn segment(
    positions: &[f32],
    indices: &[u32],
    components: &[i32],
    opts: &SegmentOptions,
) -> Result<Segmentation, SegmentError> {
    let vertex_count = positions.len() / 3;
    if indices.len() % 3 != 0 || indices.iter().any(|&i| i as usize >= vertex_count) {
        return Err(SegmentError::BadIndices);
    }
    if components.len() != indices.len() / 3 {
        return Err(SegmentError::ComponentCountMismatch);
    }

    // 退化三角形（面積為零）不進分區；compact 是保留下來的三角形的索引，
    // orig[k] 是第 k 個保留三角形在原網格中的編號。判斷式要和 samples_from_mesh 一致。
    let at = |i: u32| -> V3 {
        let k = i as usize * 3;
        [f64::from(positions[k]), f64::from(positions[k + 1]), f64::from(positions[k + 2])]
    };
    let mut orig: Vec<usize> = Vec::new();
    let mut compact: Vec<u32> = Vec::new();
    for (t, tri) in indices.chunks_exact(3).enumerate() {
        let p = [at(tri[0]), at(tri[1]), at(tri[2])];
        if norm(cross(sub(p[1], p[0]), sub(p[2], p[0]))) > 0.0 {
            orig.push(t);
            compact.extend_from_slice(tri);
        }
    }
    let samples = samples_from_mesh(positions, &compact);
    let nbr = tri_neighbors(&compact);
    debug_assert_eq!(samples.len(), orig.len());

    let mut groups: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
    for (k, &t) in orig.iter().enumerate() {
        if components[t] >= 0 {
            groups.entry(components[t]).or_default().push(k);
        }
    }

    let mut labels = vec![-1i32; indices.len() / 3];
    let mut surfaces: Vec<Surface> = Vec::new();
    for (&g, members) in &groups {
        // 每組用不同的種子，結果和組的順序無關
        let mut rng = fastrand::Rng::with_seed(opts.seed ^ g as u64);
        for (surface, tris) in peel_group(members, &samples, &nbr, opts, &mut rng) {
            let id = surfaces.len() as i32;
            for k in tris {
                labels[orig[k]] = id;
            }
            surfaces.push(surface);
        }
    }
    Ok(Segmentation { labels, surfaces })
}

/// 一組三角形的迭代剝離。回傳每張曲面和它標到的（compact）三角形。
fn peel_group(
    members: &[usize],
    samples: &[TriSample],
    nbr: &[[i32; 3]],
    opts: &SegmentOptions,
    rng: &mut fastrand::Rng,
) -> Vec<(Surface, Vec<usize>)> {
    let mut remaining: Vec<usize> = members.to_vec();
    let mut in_rem = vec![false; samples.len()];
    for &k in &remaining {
        in_rem[k] = true;
    }
    let mut out = Vec::new();
    loop {
        if remaining.len() < opts.min_triangles {
            break;
        }
        let Some(hyp) = best_hypothesis(&remaining, samples, opts, rng) else { break };

        // 目前假設的內點；只算 remaining 裡的三角形
        let mut is_in = vec![false; samples.len()];
        for &k in &remaining {
            is_in[k] = is_inlier(&hyp, &samples[k], opts);
        }
        let cluster = largest_cluster(&remaining, &is_in, nbr);
        if cluster.len() < opts.min_triangles {
            break;
        }

        // 用整群重新擬合；擬合失敗或超出半徑範圍就保留原假設
        let cluster_samples: Vec<TriSample> = cluster.iter().map(|&k| samples[k]).collect();
        let prim = refit(&hyp, &cluster_samples)
            .filter(|p| radius_ok(p, opts))
            .unwrap_or(hyp);

        let grown = grow(&cluster, &in_rem, samples, nbr, &prim, opts);
        // 長完之後用全部內點做幾何誤差的精修；結果超出半徑範圍就保留原本的
        let grown_samples: Vec<TriSample> = grown.iter().map(|&k| samples[k]).collect();
        let prim = Some(refine(&prim, &grown_samples)).filter(|p| radius_ok(p, opts)).unwrap_or(prim);
        for &k in &grown {
            in_rem[k] = false;
        }
        remaining.retain(|&k| in_rem[k]);
        out.push((Surface { primitive: prim, triangles: grown.len() as u32 }, grown));
    }
    out
}

/// RANSAC：多次從剩下的三角形隨機取樣，各自產生四種假設，留下在抽樣上內點面積最大的一個。
/// 分數相差不到 2% 時，依圓柱 > 球 > 圓錐 > 圓環 取較簡單的假設。
fn best_hypothesis(
    remaining: &[usize],
    samples: &[TriSample],
    opts: &SegmentOptions,
    rng: &mut fastrand::Rng,
) -> Option<Primitive> {
    if remaining.is_empty() {
        return None;
    }
    let rem_area: f64 = remaining.iter().map(|&k| samples[k].area).sum();
    let mut best: Option<(Primitive, f64)> = None;
    for _ in 0..opts.iterations {
        let s = pick_six(remaining, samples, rng);
        // 同一輪的所有假設共用同一組計分抽樣，分數才能互相比較
        let probe: Vec<usize> = if remaining.len() <= PROBE_SIZE {
            remaining.to_vec()
        } else {
            (0..PROBE_SIZE).map(|_| remaining[rng.usize(..remaining.len())]).collect()
        };
        let probe_area: f64 = probe.iter().map(|&k| samples[k].area).sum();

        let hyps = [
            cylinder_from_two(&s[0], &s[1]),
            sphere_from_two(&s[0], &s[1]),
            cone_from_three(&s[0], &s[1], &s[2]),
            torus_from_samples(&s),
        ];
        for cand in hyps.into_iter().flatten() {
            if !radius_ok(&cand, opts) {
                continue;
            }
            let cand = local_refine(cand, &probe, samples, opts);
            let inliers: f64 = probe
                .iter()
                .filter(|&&k| is_inlier(&cand, &samples[k], opts))
                .map(|&k| samples[k].area)
                .sum();
            let score = if probe_area > 0.0 { inliers / probe_area * rem_area } else { 0.0 };
            best = match best {
                None => Some((cand, score)),
                Some((bp, bs)) => {
                    let tie = (score - bs).abs() < 0.02 * score.max(bs);
                    if (tie && rank(&cand) > rank(&bp)) || (!tie && score > bs) {
                        Some((cand, score))
                    } else {
                        Some((bp, bs))
                    }
                }
            };
        }
        // 最佳分數已涵蓋 95% 面積，再跑下去也不會更好
        if let Some((_, bs)) = best {
            if bs >= 0.95 * rem_area {
                break;
            }
        }
    }
    best.map(|(p, _)| p)
}

/// 從剩下的三角形取 6 個樣本；不足 6 個時允許重複。
fn pick_six(remaining: &[usize], samples: &[TriSample], rng: &mut fastrand::Rng) -> Vec<TriSample> {
    if remaining.len() >= 6 {
        let mut chosen: Vec<usize> = Vec::with_capacity(6);
        while chosen.len() < 6 {
            let k = remaining[rng.usize(..remaining.len())];
            if !chosen.contains(&k) {
                chosen.push(k);
            }
        }
        chosen.iter().map(|&k| samples[k]).collect()
    } else {
        (0..6).map(|_| samples[remaining[rng.usize(..remaining.len())]]).collect()
    }
}

/// 內點：三個頂點到曲面的距離都在容差內，且三角形法線與曲面法線夾角在門檻內。
fn is_inlier(prim: &Primitive, s: &TriSample, opts: &SegmentOptions) -> bool {
    inlier_within(prim, s, opts.dist_tol, opts)
}

/// 內點：三個頂點到曲面的距離都在容差內；重心和三個頂點處的法線都與曲面法線夾角在門檻內。
/// 只看頂點的距離有盲點：縱向很長的圓柱側面三角形，頂點都在上下兩圈，過這兩圈的球會通過距離檢查；
/// 但球在圈上的法線與圓柱法線夾角約 27°，超過 20°，所以要再看頂點處的法線。
fn inlier_within(prim: &Primitive, s: &TriSample, dist_tol: f64, opts: &SegmentOptions) -> bool {
    if s.p.iter().any(|&p| prim.distance(p) > dist_tol) {
        return false;
    }
    let cos_min = opts.angle_deg.to_radians().cos();
    let c = scale(add(add(s.p[0], s.p[1]), s.p[2]), 1.0 / 3.0);
    dot(s.n, prim.normal_at(c)).abs() >= cos_min
        && s.p.iter().all(|&p| dot(s.n, prim.normal_at(p)).abs() >= cos_min)
}

/// 寬鬆內點容差相對於曲面尺寸（半徑或圓環小半徑）的比例。
const LO_RATIO: f64 = 0.05;

/// 局部最佳化（LO-RANSAC）。兩個三角形估出的假設常有零點幾毫米的偏差，超過嚴格容差，
/// 會讓正確的曲面得分偏低、被雜湊的球取代。先用寬鬆容差取內點重擬合，再交給嚴格計分。
/// 圓錐和平面沒有單一尺寸，不做這一步。
fn local_refine(p: Primitive, probe: &[usize], samples: &[TriSample], opts: &SegmentOptions) -> Primitive {
    let size = match p {
        Primitive::Cylinder { radius, .. } | Primitive::Sphere { radius, .. } => radius,
        Primitive::Torus { minor, .. } => minor,
        Primitive::Cone { .. } | Primitive::Plane { .. } => return p,
    };
    let tol = (LO_RATIO * size).max(opts.dist_tol);
    let loose: Vec<TriSample> = probe
        .iter()
        .map(|&k| samples[k])
        .filter(|s| inlier_within(&p, s, tol, opts))
        .collect();
    refit(&p, &loose).filter(|q| radius_ok(q, opts)).unwrap_or(p)
}

/// 內點中沿鄰接關係相連的最大一群（BFS，同樣大小取先出現的）。
fn largest_cluster(remaining: &[usize], is_in: &[bool], nbr: &[[i32; 3]]) -> Vec<usize> {
    let mut seen = vec![false; is_in.len()];
    let mut best: Vec<usize> = Vec::new();
    for &s in remaining {
        if !is_in[s] || seen[s] {
            continue;
        }
        seen[s] = true;
        let mut comp = vec![s];
        let mut i = 0;
        while i < comp.len() {
            let k = comp[i];
            i += 1;
            for &nb in &nbr[k] {
                if nb < 0 {
                    continue;
                }
                let g = nb as usize;
                if is_in[g] && !seen[g] {
                    seen[g] = true;
                    comp.push(g);
                }
            }
        }
        if comp.len() > best.len() {
            best = comp;
        }
    }
    best
}

/// 從 `cluster` 沿鄰接關係往外長：剩下的三角形中，相鄰且是內點的就加入，直到不能再長。
fn grow(
    cluster: &[usize],
    in_rem: &[bool],
    samples: &[TriSample],
    nbr: &[[i32; 3]],
    prim: &Primitive,
    opts: &SegmentOptions,
) -> Vec<usize> {
    let mut mark = vec![false; samples.len()];
    let mut out = cluster.to_vec();
    for &k in cluster {
        mark[k] = true;
    }
    let mut i = 0;
    while i < out.len() {
        let k = out[i];
        i += 1;
        for &nb in &nbr[k] {
            if nb < 0 {
                continue;
            }
            let g = nb as usize;
            if in_rem[g] && !mark[g] && is_inlier(prim, &samples[g], opts) {
                mark[g] = true;
                out.push(g);
            }
        }
    }
    out
}

/// 依種類重新擬合。平面不在分區的種類之內。
fn refit(hyp: &Primitive, s: &[TriSample]) -> Option<Primitive> {
    match hyp {
        Primitive::Cylinder { .. } => cylinder_refit(s),
        Primitive::Sphere { .. } => {
            let pts: Vec<V3> = s.iter().flat_map(|t| t.p).collect();
            sphere_refit(&pts)
        }
        Primitive::Cone { .. } => cone_refit(s),
        Primitive::Torus { .. } => torus_from_samples(s),
        Primitive::Plane { .. } => None,
    }
}

/// 半徑是否在範圍內。圓錐沒有單一半徑，不檢查；圓環兩個半徑都要檢查。
fn radius_ok(p: &Primitive, opts: &SegmentOptions) -> bool {
    let within = |r: f64| r >= opts.min_radius && r <= opts.max_radius;
    match *p {
        Primitive::Cylinder { radius, .. } | Primitive::Sphere { radius, .. } => within(radius),
        Primitive::Torus { major, minor, .. } => within(major) && within(minor),
        Primitive::Cone { .. } | Primitive::Plane { .. } => true,
    }
}

/// 同分時的優先順序：數字越大越優先（圓柱 > 球 > 圓錐 > 圓環）。
fn rank(p: &Primitive) -> u8 {
    match p {
        Primitive::Cylinder { .. } => 4,
        Primitive::Sphere { .. } => 3,
        Primitive::Cone { .. } => 2,
        Primitive::Torus { .. } => 1,
        Primitive::Plane { .. } => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testmesh::{add_noise, cone, cylinder, revolve, sphere, torus};
    use geom::WeldedMesh;

    fn corner(p: &[f32], i: u32) -> V3 {
        let k = i as usize * 3;
        [f64::from(p[k]), f64::from(p[k + 1]), f64::from(p[k + 2])]
    }

    fn bbox_diag(p: &[f32]) -> f64 {
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for v in p.chunks_exact(3) {
            for k in 0..3 {
                lo[k] = lo[k].min(f64::from(v[k]));
                hi[k] = hi[k].max(f64::from(v[k]));
            }
        }
        norm(sub(hi, lo))
    }

    fn opts_for(m: &WeldedMesh) -> SegmentOptions {
        SegmentOptions::for_diagonal(bbox_diag(&m.positions))
    }

    /// 法線和 Z 軸夾角大於 1° 的三角形設為 0（曲面），其餘為 -1（平面或退化）。
    fn curved_components(m: &WeldedMesh) -> Vec<i32> {
        let cos1 = 1f64.to_radians().cos();
        m.indices
            .chunks_exact(3)
            .map(|t| {
                let a = corner(&m.positions, t[0]);
                let b = corner(&m.positions, t[1]);
                let c = corner(&m.positions, t[2]);
                let n = cross(sub(b, a), sub(c, a));
                let len = norm(n);
                if len > 0.0 && (n[2] / len).abs() < cos1 { 0 } else { -1 }
            })
            .collect()
    }

    fn run(m: &WeldedMesh, comps: &[i32], opts: &SegmentOptions) -> Segmentation {
        segment(&m.positions, &m.indices, comps, opts).expect("分區不應出錯")
    }

    /// component >= 0 的三角形中，被標到曲面的比例。
    fn coverage(seg: &Segmentation, comps: &[i32]) -> f64 {
        let total = comps.iter().filter(|&&c| c >= 0).count();
        let hit = comps
            .iter()
            .zip(&seg.labels)
            .filter(|&(&c, &l)| c >= 0 && l >= 0)
            .count();
        hit as f64 / total.max(1) as f64
    }

    fn tri_centroid_z(m: &WeldedMesh, t: usize) -> f64 {
        let v = &m.indices[t * 3..t * 3 + 3];
        (0..3).map(|j| corner(&m.positions, v[j])[2]).sum::<f64>() / 3.0
    }

    fn merged(a: &WeldedMesh, b: &WeldedMesh, dx: f32) -> WeldedMesh {
        let mut positions = a.positions.clone();
        positions.extend(b.positions.chunks_exact(3).flat_map(|v| [v[0] + dx, v[1], v[2]]));
        let off = (a.positions.len() / 3) as u32;
        let mut indices = a.indices.clone();
        indices.extend(b.indices.iter().map(|&i| i + off));
        WeldedMesh { positions, indices }
    }

    #[test]
    fn cylinder_side_is_one_surface() {
        let m = cylinder(20.0, 40.0, 96);
        let comps = curved_components(&m);
        let seg = run(&m, &comps, &opts_for(&m));
        println!("cylinder_side：曲面數 {}，覆蓋率 {:.4}", seg.surfaces.len(), coverage(&seg, &comps));
        assert_eq!(seg.surfaces.len(), 1);
        assert!(matches!(seg.surfaces[0].primitive, Primitive::Cylinder { .. }));
        assert_eq!(coverage(&seg, &comps), 1.0);
    }

    #[test]
    fn sphere_is_one_surface() {
        let m = sphere(20.0, 24, 48);
        let comps = vec![0; m.indices.len() / 3];
        let seg = run(&m, &comps, &opts_for(&m));
        let cov = coverage(&seg, &comps);
        println!("sphere：曲面數 {}，覆蓋率 {cov:.4}", seg.surfaces.len());
        assert_eq!(seg.surfaces.len(), 1);
        assert!(matches!(seg.surfaces[0].primitive, Primitive::Sphere { .. }));
        assert!(cov >= 0.98, "覆蓋率 {cov}");
    }

    #[test]
    fn cone_frustum_is_one_surface() {
        let m = cone(20.0, 5.0, 40.0, 64);
        let comps = curved_components(&m);
        let seg = run(&m, &comps, &opts_for(&m));
        let cov = coverage(&seg, &comps);
        println!("cone：曲面數 {}，覆蓋率 {cov:.4}", seg.surfaces.len());
        assert_eq!(seg.surfaces.len(), 1);
        assert!(matches!(seg.surfaces[0].primitive, Primitive::Cone { .. }));
        assert!(cov >= 0.98, "覆蓋率 {cov}");
    }

    #[test]
    fn torus_is_one_surface() {
        let m = torus(30.0, 8.0, 24, 48);
        let comps = vec![0; m.indices.len() / 3];
        let seg = run(&m, &comps, &opts_for(&m));
        let cov = coverage(&seg, &comps);
        println!("torus：曲面數 {}，覆蓋率 {cov:.4}", seg.surfaces.len());
        assert_eq!(seg.surfaces.len(), 1);
        assert!(matches!(seg.surfaces[0].primitive, Primitive::Torus { .. }));
        assert!(cov >= 0.98, "覆蓋率 {cov}");
    }

    /// 圓柱（z 0–20）接圓錐（z 20–30），同一組。
    fn cylinder_cone_mesh() -> WeldedMesh {
        revolve(&[(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (10.0, 30.0), (0.0, 30.0)], 96, false)
    }

    #[test]
    fn cylinder_and_cone_peel_apart() {
        let m = cylinder_cone_mesh();
        let comps = curved_components(&m);
        let seg = run(&m, &comps, &opts_for(&m));
        assert_eq!(seg.surfaces.len(), 2, "{:?}", seg.surfaces);
        let cyl = seg.surfaces.iter().position(|s| matches!(s.primitive, Primitive::Cylinder { .. }));
        let con = seg.surfaces.iter().position(|s| matches!(s.primitive, Primitive::Cone { .. }));
        let (cyl, _) = (cyl.expect("應有圓柱"), con.expect("應有圓錐"));
        let mut max_z = f64::MIN;
        for (t, &l) in seg.labels.iter().enumerate() {
            if l == cyl as i32 {
                max_z = max_z.max(tri_centroid_z(&m, t));
            }
        }
        println!("cylinder_and_cone：圓柱標的三角形最高 z = {max_z:.4}");
        assert!(max_z <= 20.0 + 1e-3, "圓柱標到 z = {max_z}");
    }

    #[test]
    fn two_components_get_separate_labels() {
        let a = cylinder(20.0, 40.0, 96);
        let b = merged(&a, &cylinder(10.0, 20.0, 64), 100.0);
        // 前半是 a（component 0），後半是 b 的三角形（component 1）
        let na = a.indices.len() / 3;
        let mut comps = curved_components(&a);
        comps.extend(curved_components(&b)[na..].iter().map(|&c| if c >= 0 { 1 } else { -1 }));
        let seg = run(&b, &comps, &opts_for(&b));
        assert_eq!(seg.surfaces.len(), 2, "{:?}", seg.surfaces);
        let labels_of = |range: std::ops::Range<usize>| -> Vec<i32> {
            range.filter(|&t| comps[t] >= 0).map(|t| seg.labels[t]).collect()
        };
        let la = labels_of(0..na);
        let lb = labels_of(na..comps.len());
        assert!(la.iter().all(|&l| l >= 0 && l == la[0]), "a 的標號不一致");
        assert!(lb.iter().all(|&l| l >= 0 && l == lb[0]), "b 的標號不一致");
        assert_ne!(la[0], lb[0]);
    }

    #[test]
    fn deterministic() {
        let m = cylinder_cone_mesh();
        let comps = curved_components(&m);
        let opts = opts_for(&m);
        let s1 = run(&m, &comps, &opts);
        let s2 = run(&m, &comps, &opts);
        assert_eq!(s1.labels, s2.labels);
        assert_eq!(s1.surfaces.len(), s2.surfaces.len());
    }

    #[test]
    fn mismatch_is_an_error() {
        let m = cylinder(20.0, 40.0, 96);
        let r = segment(&m.positions, &m.indices, &[0], &opts_for(&m));
        assert_eq!(r.err(), Some(SegmentError::ComponentCountMismatch));
    }

    #[test]
    fn bad_indices_is_an_error() {
        let positions = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let r = segment(&positions, &[0, 1, 5], &[0], &SegmentOptions::for_diagonal(1.0));
        assert_eq!(r.err(), Some(SegmentError::BadIndices));
    }

    #[test]
    fn noisy_cylinder() {
        // 分類用乾淨網格：雜訊會讓上下蓋的三角形傾斜超過 1°，被誤判為曲面
        let clean = cylinder(20.0, 40.0, 96);
        let comps = curved_components(&clean);
        let mut m = clean;
        add_noise(&mut m, 0.15, 1);
        // 雜訊較大，容差放寬到 0.5（預設值不動，只在這個測試改）
        let mut opts = opts_for(&m);
        opts.dist_tol = 0.5;
        let seg = run(&m, &comps, &opts);
        let cov = coverage(&seg, &comps);
        println!("noisy_cylinder：曲面數 {}，覆蓋率 {cov:.4}，dist_tol 0.5", seg.surfaces.len());
        assert_eq!(seg.surfaces.len(), 1);
        assert!(matches!(seg.surfaces[0].primitive, Primitive::Cylinder { .. }));
        assert!(cov >= 0.95, "覆蓋率 {cov}");
    }
}
