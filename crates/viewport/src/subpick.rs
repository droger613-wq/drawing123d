//! L5 細粒度拓撲拾取（面／邊／端點）、特徵方向箭頭拾取、草圖平面對齊與 2D 吸附計算。

use glam::{DMat4, Mat4, Vec2, Vec3};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use geom::sketch::{self, SketchSnapKind};
use geom::{DisplayMesh, SketchEntity, SketchRegion};

use crate::{Camera, PickHit};

/// 單一 B-rep 面的幾何回傳資訊（世界座標下）。
#[derive(Clone, Debug)]
pub struct FaceInfo {
    pub planar: bool,
    pub normal: Vec3,
    pub center: Vec3,
    pub min: Vec3,
    pub max: Vec3,
}

/// 分析指定網格的某個面（局部矩陣為 `model`），判斷是否為平面與計算法向／中心／包圍盒。
pub fn inspect_face(mesh: &DisplayMesh, face: u32, model: Mat4) -> Option<FaceInfo> {
    let fr = mesh.faces.get(face as usize)?;
    if fr.count == 0 {
        return None;
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut area_sum = 0.0f32;
    let mut weighted_center = Vec3::ZERO;
    let mut n_ref: Option<Vec3> = None;
    let mut planar = true;

    let pt = |i: u32| -> Vec3 {
        let k = i as usize * 3;
        model.transform_point3(Vec3::new(mesh.positions[k], mesh.positions[k + 1], mesh.positions[k + 2]))
    };

    for ti in fr.start..(fr.start + fr.count) {
        let k = ti as usize * 3;
        if k + 2 >= mesh.indices.len() {
            break;
        }
        let a = pt(mesh.indices[k]);
        let b = pt(mesh.indices[k + 1]);
        let c = pt(mesh.indices[k + 2]);
        for p in [a, b, c] {
            min = min.min(p);
            max = max.max(p);
        }
        let cr = (b - a).cross(c - a);
        let a2 = cr.length();
        if a2 <= 1e-9 {
            continue;
        }
        let n = cr / a2;
        if let Some(nr) = n_ref {
            if nr.dot(n) < 0.9994 {
                planar = false;
            }
        } else {
            n_ref = Some(n);
        }
        area_sum += a2;
        weighted_center += ((a + b + c) / 3.0) * a2;
    }

    // 鏡射（行列式為負）會使三角形繞向反過來，法向需翻回朝外
    let outward = if model.determinant() < 0.0 { -1.0 } else { 1.0 };
    let normal = n_ref.map_or(Vec3::Z, |n| n * outward);
    let center = if area_sum > 1e-6 { weighted_center / area_sum } else { (min + max) * 0.5 };
    if planar && n_ref.is_some() {
        // 以平均法向驗證每個頂點與平均平面的最大偏差
        let mut max_dev = 0.0f32;
        for ti in fr.start..(fr.start + fr.count) {
            let k = ti as usize * 3;
            for j in 0..3 {
                let p = pt(mesh.indices[k + j]);
                max_dev = max_dev.max((p - center).dot(normal).abs());
            }
        }
        let span = (max - min).length().max(1.0);
        if max_dev > (span * 1e-4).max(1e-3) {
            planar = false;
        }
    }

    Some(FaceInfo { planar, normal, center, min, max })
}

/// 曲面上某點的平滑法向（世界座標，朝外）：用網格頂點法向在所在三角形內內插。
///
/// 曲面的「面法向」只是單一三角形的方向，貼齊球、圓柱時會讓位置偏掉；頂點法向來自曲面本身，
/// 內插後才接近該點真正的法向。點取離它最近的三角形（命中點在三角形上，誤差只有浮點）。
pub fn smooth_normal_at(mesh: &DisplayMesh, face: u32, model: Mat4, point: Vec3) -> Option<Vec3> {
    let fr = mesh.faces.get(face as usize)?;
    let pos = |i: u32| {
        let k = i as usize * 3;
        Vec3::new(mesh.positions[k], mesh.positions[k + 1], mesh.positions[k + 2])
    };
    let nor = |i: u32| {
        let k = i as usize * 3;
        (k + 2 < mesh.normals.len()).then(|| Vec3::new(mesh.normals[k], mesh.normals[k + 1], mesh.normals[k + 2]))
    };
    let p_local = model.inverse().transform_point3(point);
    let mut best: Option<(f32, Vec3)> = None;
    for ti in fr.start..(fr.start + fr.count) {
        let k = ti as usize * 3;
        if k + 2 >= mesh.indices.len() {
            break;
        }
        let (ia, ib, ic) = (mesh.indices[k], mesh.indices[k + 1], mesh.indices[k + 2]);
        let (a, b, c) = (pos(ia), pos(ib), pos(ic));
        let (Some(na), Some(nb), Some(nc)) = (nor(ia), nor(ib), nor(ic)) else { return None };
        // 重心座標（點投影到三角形平面）；越界的量當作離這個三角形的距離
        let (v0, v1, v2) = (b - a, c - a, p_local - a);
        let (d00, d01, d11) = (v0.dot(v0), v0.dot(v1), v1.dot(v1));
        let (d20, d21) = (v2.dot(v0), v2.dot(v1));
        let denom = d00 * d11 - d01 * d01;
        if denom.abs() <= 1e-20 {
            continue;
        }
        let v = (d11 * d20 - d01 * d21) / denom;
        let w = (d00 * d21 - d01 * d20) / denom;
        let u = 1.0 - v - w;
        let outside = (-u).max(-v).max(-w).max(0.0);
        if best.is_none_or(|(d, _)| outside < d) {
            best = Some((outside, na * u + nb * v + nc * w));
        }
    }
    let (_, n_local) = best?;
    // 法向用反轉置矩陣轉到世界座標（含縮放、鏡射）
    let n = model.inverse().transpose().transform_vector3(n_local).normalize_or_zero();
    (n != Vec3::ZERO).then_some(n)
}

/// 曲面貼齊用的錨點與貼合法向（世界座標）：回傳 `(錨點, 法向)`。
///
/// 規則和 123D Design 一致：曲面體的「中心」去對目標平面的中心，曲面本身切在平面上。
/// - 球面（球、半球圓頂）：以頂點與頂點法向擬合出球心與半徑。有固定朝向（半球圓頂）就用整個面的平均法向，
///   也就是頂點朝向目標面、軸線垂直；整顆球沒有朝向，就用點到位置的法向。錨點 = 球心 + 法向 * 半徑。
/// - 其他曲面（圓柱側面、圓錐側面）：用點到位置的法向，讓點到的那條母線整條貼在平面上；
///   中心取面的面積重心（在軸上），錨點 = 中心 + 法向 * h，`h` 是這個面的頂點在法向方向離中心最遠的距離。
/// 把錨點對到目標面中心，物體的中心就正對目標中心、且剛好貼在平面上。
pub fn curved_contact_anchor(mesh: &DisplayMesh, face: u32, model: Mat4, click_normal: Vec3) -> Option<(Vec3, Vec3)> {
    let info = inspect_face(mesh, face, model)?;
    let fr = mesh.faces.get(face as usize)?;
    let nmat = model.inverse().transpose();
    let mut area_sum = 0.0f32;
    let mut n_sum = Vec3::ZERO;
    // 每個頂點的（位置，法向）
    let mut pn: Vec<(Vec3, Vec3)> = Vec::new();
    for ti in fr.start..(fr.start + fr.count) {
        let k = ti as usize * 3;
        if k + 2 >= mesh.indices.len() {
            break;
        }
        let idx = [mesh.indices[k] as usize, mesh.indices[k + 1] as usize, mesh.indices[k + 2] as usize];
        let p = idx.map(|i| {
            model.transform_point3(Vec3::new(mesh.positions[i * 3], mesh.positions[i * 3 + 1], mesh.positions[i * 3 + 2]))
        });
        let area = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5;
        area_sum += area;
        for (j, i) in idx.iter().enumerate() {
            if i * 3 + 2 < mesh.normals.len() {
                let n = nmat
                    .transform_vector3(Vec3::new(mesh.normals[i * 3], mesh.normals[i * 3 + 1], mesh.normals[i * 3 + 2]))
                    .normalize_or_zero();
                n_sum += n * area;
                pn.push((p[j], n));
            }
        }
    }
    if area_sum <= 1e-9 || pn.is_empty() {
        return None;
    }
    let click = click_normal.normalize_or_zero();

    // 球面擬合：每個頂點 p = c + r * n，最小平方解；殘差很小才當作球面
    let cnt = pn.len() as f32;
    let p_mean = pn.iter().map(|(p, _)| *p).sum::<Vec3>() / cnt;
    let n_mean = pn.iter().map(|(_, n)| *n).sum::<Vec3>() / cnt;
    let den: f32 = pn.iter().map(|(_, n)| (*n - n_mean).length_squared()).sum();
    if den > 1e-6 {
        let num: f32 = pn.iter().map(|(p, n)| (*p - p_mean).dot(*n - n_mean)).sum();
        let r = num / den;
        if r > 1e-4 {
            let c = p_mean - n_mean * r;
            let resid = (pn.iter().map(|(p, n)| (*p - *n * r - c).length_squared()).sum::<f32>() / cnt).sqrt();
            if resid <= 0.01 * r {
                // 球面：有固定朝向（平均法向夠長）就用朝向，否則用點到位置的法向
                let avg = n_sum / (area_sum * 3.0);
                let n = if avg.length() >= 0.15 { avg.normalize() } else { click };
                if n != Vec3::ZERO {
                    return Some((c + n * r, n));
                }
            }
        }
    }

    // 其他曲面：用點到位置的法向（母線貼平）
    if click == Vec3::ZERO {
        return None;
    }
    let h = pn.iter().map(|(p, _)| (*p - info.center).dot(click)).fold(f32::NEG_INFINITY, f32::max);
    h.is_finite().then(|| (info.center + click * h.max(0.0), click))
}

/// 邊的折線頂點（世界座標，依序）。
pub fn edge_points(mesh: &DisplayMesh, edge_index: u32, model: Mat4) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::new();
    for (a, b) in edge_world_segments(mesh, edge_index, model) {
        if out.is_empty() {
            out.push(a);
        }
        out.push(b);
    }
    out
}

/// 圓形邊（整圓或圓弧）的圓心與所在平面法向；直線或非圓曲線回傳 `None`。
pub fn edge_circle(mesh: &DisplayMesh, edge_index: u32, model: Mat4) -> Option<(Vec3, Vec3)> {
    let pts = edge_points(mesh, edge_index, model);
    if pts.len() < 4 {
        return None;
    }
    let n = pts.len() - 1;
    let a = pts[0];
    let (b, c) = (pts[n / 3] - a, pts[n * 2 / 3] - a);
    let cross = b.cross(c);
    let d = 2.0 * cross.length_squared();
    if d <= 1e-6 * b.length_squared() * c.length_squared() {
        return None;
    }
    let center = a + (cross.cross(b) * c.length_squared() + c.cross(cross) * b.length_squared()) / d;
    let normal = cross.normalize();
    let r = (a - center).length();
    let tol = (r * 1e-3).max(1e-3);
    pts.iter()
        .all(|p| ((*p - center).length() - r).abs() <= tol && (*p - center).dot(normal).abs() <= tol)
        .then_some((center, normal))
}

/// 場景中可參與 3D 射線拾取的實體目標。
pub struct SolidPickTarget<'a> {
    pub solid_id: &'a str,
    pub top_id: &'a str,
    pub mesh: &'a DisplayMesh,
    pub model: Mat4,
}

/// 對場景中的所有實體進行最近射線拾取，並附帶該面是否平面與中心位置。
pub fn pick_scene_solid(
    orig: Vec3,
    dir: Vec3,
    targets: &[SolidPickTarget<'_>],
) -> Option<PickHit> {
    let mut best: Option<PickHit> = None;
    for t in targets {
        if let Some(mut hit) =
            crate::pick_solid_mesh(orig, dir, t.model.as_dmat4(), t.solid_id, t.top_id, t.mesh)
        {
            if best.as_ref().is_none_or(|b| hit.distance < b.distance) {
                if let Some(info) = inspect_face(t.mesh, hit.face_index, t.model) {
                    hit.normal = info.normal;
                    hit.planar = info.planar;
                    hit.face_center = info.center;
                    hit.face_min = info.min;
                    hit.face_max = info.max;
                }
                best = Some(hit);
            }
        }
    }
    best
}

/// B-rep 邊線拾取結果。
#[derive(Clone, Debug)]
pub struct EdgePick {
    pub solid_id: String,
    pub top_id: String,
    pub edge_index: u32,
    pub point: Vec3,
    pub px_dist: f32,
}

/// 螢幕座標到線段 `(a, b)`（3D 世界座標）的最近距離計算，回傳 `(像素距離, 線上最近點)`。
fn screen_dist_to_seg3(
    cam: &Camera,
    vw: f32,
    vh: f32,
    sx: f32,
    sy: f32,
    a: Vec3,
    b: Vec3,
) -> Option<(f32, Vec3)> {
    let sa = cam.world_to_screen(a, vw, vh)?;
    let sb = cam.world_to_screen(b, vw, vh)?;
    let abx = sb[0] - sa[0];
    let aby = sb[1] - sa[1];
    let len2 = abx * abx + aby * aby;
    let t = if len2 < 1e-6 {
        0.0
    } else {
        (((sx - sa[0]) * abx + (sy - sa[1]) * aby) / len2).clamp(0.0, 1.0)
    };
    let px = sa[0] + abx * t;
    let py = sa[1] + aby * t;
    let d = ((px - sx).powi(2) + (py - sy).powi(2)).sqrt();
    Some((d, a.lerp(b, t)))
}

/// 依螢幕座標與像素容許半徑拾取最近的 B-rep 邊線（優先對齊螢幕上最接近的邊，再取深度較近者）。
pub fn pick_edge(
    cam: &Camera,
    vw: f32,
    vh: f32,
    sx: f32,
    sy: f32,
    targets: &[SolidPickTarget<'_>],
    px_tol: f32,
) -> Option<EdgePick> {
    let mut best: Option<(f32, f32, EdgePick)> = None;
    for tgt in targets {
        let m = tgt.model;
        let edges = &tgt.mesh.edges;
        for (ei, er) in tgt.mesh.edge_ranges.iter().enumerate() {
            for si in er.start..(er.start + er.count) {
                let k = si as usize * 6;
                if k + 5 >= edges.len() {
                    break;
                }
                let a = m.transform_point3(Vec3::new(edges[k], edges[k + 1], edges[k + 2]));
                let b = m.transform_point3(Vec3::new(edges[k + 3], edges[k + 4], edges[k + 5]));
                let Some((pd, wpt)) = screen_dist_to_seg3(cam, vw, vh, sx, sy, a, b) else {
                    continue;
                };
                if pd > px_tol {
                    continue;
                }
                let depth = (wpt - cam.pos).length();
                let replace = match &best {
                    None => true,
                    Some((bd, bdepth, _)) => pd + 1.5 < *bd || ((pd - *bd).abs() <= 1.5 && depth < *bdepth),
                };
                if replace {
                    best = Some((
                        pd,
                        depth,
                        EdgePick {
                            solid_id: tgt.solid_id.to_owned(),
                            top_id: tgt.top_id.to_owned(),
                            edge_index: ei as u32,
                            point: wpt,
                            px_dist: pd,
                        },
                    ));
                }
            }
        }
    }
    best.map(|(_, _, p)| p)
}

/// 提取指定邊的所有世界座標線段端點對。
pub fn edge_world_segments(mesh: &DisplayMesh, edge_index: u32, model: Mat4) -> Vec<(Vec3, Vec3)> {
    let Some(er) = mesh.edge_ranges.get(edge_index as usize) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(er.count as usize);
    for si in er.start..(er.start + er.count) {
        let k = si as usize * 6;
        if k + 5 >= mesh.edges.len() {
            break;
        }
        let a = model.transform_point3(Vec3::new(mesh.edges[k], mesh.edges[k + 1], mesh.edges[k + 2]));
        let b = model.transform_point3(Vec3::new(mesh.edges[k + 3], mesh.edges[k + 4], mesh.edges[k + 5]));
        out.push((a, b));
    }
    out
}

/// 取得指定邊的兩個端點與中點（若為封閉邊，中點取各段平均）。
pub fn edge_world_ends(mesh: &DisplayMesh, edge_index: u32, model: Mat4) -> Option<(Vec3, Vec3, Vec3)> {
    let segs = edge_world_segments(mesh, edge_index, model);
    if segs.is_empty() {
        return None;
    }
    let start = segs[0].0;
    let end = segs[segs.len() - 1].1;
    let mid_idx = segs.len() / 2;
    let mid = segs[mid_idx].0.lerp(segs[mid_idx].1, 0.5);
    Some((start, end, mid))
}

/// 直線邊的兩端點（世界座標）；曲線、封閉邊或長度為零時回傳 `None`。
pub fn straight_edge_ends(mesh: &DisplayMesh, edge_index: u32, model: Mat4) -> Option<(Vec3, Vec3)> {
    let segs = edge_world_segments(mesh, edge_index, model);
    let (a, b) = (segs.first()?.0, segs.last()?.1);
    let len = (b - a).length();
    if len < 1e-4 {
        return None;
    }
    let dir = (b - a) / len;
    let tol = (len * 1e-4).max(1e-3);
    segs.iter().all(|(p, q)| [p, q].iter().all(|v| (**v - a).cross(dir).length() <= tol)).then_some((a, b))
}

/// 實體所有直線邊的中點（世界座標，去重）。曲線邊沒有明確的中點，不收。
pub fn solid_edge_midpoints(mesh: &DisplayMesh, model: Mat4) -> Vec<Vec3> {
    let mut seen: HashSet<(i64, i64, i64)> = HashSet::new();
    let q = |v: f32| (v * 1000.0).round() as i64;
    let mut out = Vec::new();
    for i in 0..mesh.edge_ranges.len() as u32 {
        let Some((a, b)) = straight_edge_ends(mesh, i, model) else { continue };
        let m = (a + b) * 0.5;
        if seen.insert((q(m.x), q(m.y), q(m.z))) {
            out.push(m);
        }
    }
    out
}

/// B-rep 拓撲端點（頂點）拾取結果。
#[derive(Clone, Debug)]
pub struct VertexPick {
    pub solid_id: String,
    pub top_id: String,
    pub point: Vec3,
    pub px_dist: f32,
}

/// 收集實體所有 B-rep 邊端點（去重後的世界座標頂點）。
pub fn solid_vertices(mesh: &DisplayMesh, model: Mat4) -> Vec<Vec3> {
    let mut seen: HashSet<(i64, i64, i64)> = HashSet::new();
    let mut out = Vec::new();
    let q = |v: f32| (v * 1000.0).round() as i64;
    for er in &mesh.edge_ranges {
        if er.count == 0 {
            continue;
        }
        let s0 = er.start as usize * 6;
        let s1 = (er.start + er.count - 1) as usize * 6;
        if s1 + 5 >= mesh.edges.len() {
            continue;
        }
        for idx in [s0, s1 + 3] {
            let p = model.transform_point3(Vec3::new(mesh.edges[idx], mesh.edges[idx + 1], mesh.edges[idx + 2]));
            let key = (q(p.x), q(p.y), q(p.z));
            if seen.insert(key) {
                out.push(p);
            }
        }
    }
    // 圓錐尖端、球極點這類奇異點的縫線邊常被省略，不會出現在邊端點裡，另外補進來
    for local in singular_points(mesh) {
        let p = model.transform_point3(local);
        let key = (q(p.x), q(p.y), q(p.z));
        if seen.insert(key) {
            out.push(p);
        }
    }
    out
}

thread_local! {
    /// 奇異點的快取：滑鼠每動一下都會拾取端點，不能每次都掃過全部三角形。
    /// 以網格緩衝區位址、長度與幾個取樣值當鍵，幾何一變（重新生成網格）就自然對不上。
    static SINGULAR_CACHE: RefCell<HashMap<(usize, usize, usize, u64), Vec<Vec3>>> = RefCell::new(HashMap::new());
}

/// 同一個面裡、位置相同但頂點法向差很大的點（圓錐尖端、球與半球的極點）。
/// 平滑曲面上同位置的頂點法向一致、平面與銳邊（法向不同但屬於不同的面）也不會誤判，
/// 所以分面比對。回傳網格本地座標。
fn singular_points(mesh: &DisplayMesh) -> Vec<Vec3> {
    let n = mesh.positions.len();
    let mut sum = 0u64;
    for k in 0..16 {
        let i = (n.max(1) - 1) * k / 15;
        sum = sum.wrapping_mul(1_000_003).wrapping_add(mesh.positions.get(i).map_or(0, |v| v.to_bits() as u64));
    }
    let key = (mesh.positions.as_ptr() as usize, n, mesh.indices.len(), sum);
    if let Some(hit) = SINGULAR_CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let found = compute_singular_points(mesh);
    SINGULAR_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 64 {
            c.clear();
        }
        c.insert(key, found.clone());
    });
    found
}

fn compute_singular_points(mesh: &DisplayMesh) -> Vec<Vec3> {
    let q = |v: f32| (v * 1000.0).round() as i64;
    let mut out: Vec<Vec3> = Vec::new();
    let mut found: HashSet<(i64, i64, i64)> = HashSet::new();
    for fr in &mesh.faces {
        let mut groups: HashMap<(i64, i64, i64), (Vec3, Vec3)> = HashMap::new();
        for ti in fr.start..(fr.start + fr.count) {
            let k = ti as usize * 3;
            if k + 2 >= mesh.indices.len() {
                break;
            }
            for off in 0..3 {
                let i = mesh.indices[k + off] as usize;
                if i * 3 + 2 >= mesh.positions.len() || i * 3 + 2 >= mesh.normals.len() {
                    continue;
                }
                let p = Vec3::new(mesh.positions[i * 3], mesh.positions[i * 3 + 1], mesh.positions[i * 3 + 2]);
                let nrm = Vec3::new(mesh.normals[i * 3], mesh.normals[i * 3 + 1], mesh.normals[i * 3 + 2]).normalize_or_zero();
                let key = (q(p.x), q(p.y), q(p.z));
                match groups.get(&key) {
                    None => {
                        groups.insert(key, (p, nrm));
                    }
                    Some((gp, g0)) if g0.dot(nrm) < 0.8 && found.insert(key) => out.push(*gp),
                    Some(_) => {}
                }
            }
        }
    }
    out
}

/// 依螢幕座標與像素容許半徑拾取最近的 B-rep 頂點（邊的端點）。
pub fn pick_vertex(
    cam: &Camera,
    vw: f32,
    vh: f32,
    sx: f32,
    sy: f32,
    targets: &[SolidPickTarget<'_>],
    px_tol: f32,
) -> Option<VertexPick> {
    let mut best: Option<(f32, f32, VertexPick)> = None;
    for tgt in targets {
        for p in solid_vertices(tgt.mesh, tgt.model) {
            let Some(sp) = cam.world_to_screen(p, vw, vh) else {
                continue;
            };
            let pd = ((sp[0] - sx).powi(2) + (sp[1] - sy).powi(2)).sqrt();
            if pd > px_tol {
                continue;
            }
            let depth = (p - cam.pos).length();
            let replace = match &best {
                None => true,
                Some((bd, bdepth, _)) => pd + 2.0 < *bd || ((pd - *bd).abs() <= 2.0 && depth < *bdepth),
            };
            if replace {
                best = Some((
                    pd,
                    depth,
                    VertexPick {
                        solid_id: tgt.solid_id.to_owned(),
                        top_id: tgt.top_id.to_owned(),
                        point: p,
                        px_dist: pd,
                    },
                ));
            }
        }
    }
    best.map(|(_, _, p)| p)
}

/// 計算選取面／邊集合的代表錨點（用於繪製特徵拖拉箭頭）。
pub fn selection_anchor(
    mesh: &DisplayMesh,
    model: Mat4,
    faces: &[u32],
    edges: &[u32],
) -> Option<(Vec3, Vec3)> {
    if let Some(&f0) = faces.first() {
        let mut sum_p = Vec3::ZERO;
        let mut sum_n = Vec3::ZERO;
        let mut cnt = 0.0f32;
        for &f in faces {
            if let Some(info) = inspect_face(mesh, f, model) {
                sum_p += info.center;
                sum_n += info.normal;
                cnt += 1.0;
            }
        }
        if cnt > 0.0 {
            return Some((sum_p / cnt, sum_n.normalize_or(Vec3::Z)));
        }
        if let Some(info) = inspect_face(mesh, f0, model) {
            return Some((info.center, info.normal));
        }
    }
    if let Some(&e0) = edges.first() {
        let mut sum_p = Vec3::ZERO;
        let mut cnt = 0.0f32;
        for &e in edges {
            if let Some((_, _, mid)) = edge_world_ends(mesh, e, model) {
                sum_p += mid;
                cnt += 1.0;
            }
        }
        if cnt > 0.0 {
            return Some((sum_p / cnt, Vec3::Z));
        }
        if let Some((_, _, mid)) = edge_world_ends(mesh, e0, model) {
            return Some((mid, Vec3::Z));
        }
    }
    None
}

/// 特徵拖拉箭頭的命中距離（像素）：箭身線段 14px 內、或箭尖 16px 內才算命中，
/// 回傳較小者；未命中回 `None`。
pub fn pick_feature_arrow_dist(
    cam: &Camera,
    vw: f32,
    vh: f32,
    sx: f32,
    sy: f32,
    origin: Vec3,
    dir: Vec3,
    len_world: f32,
) -> Option<f32> {
    let tip = origin + dir.normalize_or(Vec3::Z) * len_world.max(1.0);
    let mut best: Option<f32> = None;
    if let Some((pd, _)) = screen_dist_to_seg3(cam, vw, vh, sx, sy, origin, tip)
        && pd <= 14.0
    {
        best = Some(pd);
    }
    if let Some(sp) = cam.world_to_screen(tip, vw, vh) {
        let d = ((sp[0] - sx).powi(2) + (sp[1] - sy).powi(2)).sqrt();
        if d <= 16.0 {
            best = Some(best.map_or(d, |b| b.min(d)));
        }
    }
    best
}

/// 檢測滑鼠是否命中特徵拖拉箭頭（起點 `origin`、方向 `dir`、軸長對應螢幕距離）。
pub fn pick_feature_arrow(
    cam: &Camera,
    vw: f32,
    vh: f32,
    sx: f32,
    sy: f32,
    origin: Vec3,
    dir: Vec3,
    len_world: f32,
) -> bool {
    pick_feature_arrow_dist(cam, vw, vh, sx, sy, origin, dir, len_world).is_some()
}

/// 多支特徵箭頭（每支為 `(起點, 方向, 軸長)`）取命中距離最小者的索引；
/// 都沒命中回 `None`。微調邊緣三支箭頭共用起點，靠距離分出抓的是哪一軸。
pub fn pick_feature_arrows(
    cam: &Camera,
    vw: f32,
    vh: f32,
    sx: f32,
    sy: f32,
    arrows: &[(Vec3, Vec3, f32)],
) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, &(origin, dir, len_world)) in arrows.iter().enumerate() {
        if let Some(d) = pick_feature_arrow_dist(cam, vw, vh, sx, sy, origin, dir, len_world)
            && best.is_none_or(|(_, bd)| d < bd)
        {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

/// 從選定平面（點 + 法向）建立欄主序 `4x4` 右手座標矩陣（與 V16 `frameFromFace` 一致）。
pub fn frame_from_face(point: Vec3, normal: Vec3) -> [f64; 16] {
    let z = normal.as_dvec3().normalize_or(glam::DVec3::Z);
    let up = if z.z.abs() > 0.99 { glam::DVec3::Y } else { glam::DVec3::Z };
    let x = up.cross(z).normalize_or(glam::DVec3::X);
    let y = z.cross(x).normalize_or(glam::DVec3::Y);
    let p = point.as_dvec3();
    DMat4::from_cols(
        x.extend(0.0),
        y.extend(0.0),
        z.extend(0.0),
        p.extend(1.0),
    )
    .to_cols_array()
}

/// 將 3D 射線投射到草圖局部平面 `Z = 0`（以草圖世界矩陣 `world` 變換），回傳局部 2D 座標 `(x, y)`。
pub fn ray_to_sketch_local(orig: Vec3, dir: Vec3, world: DMat4) -> Option<Vec2> {
    let inv = world.inverse();
    let lo = inv.transform_point3(orig.as_dvec3());
    let ld = inv.transform_vector3(dir.as_dvec3());
    if ld.z.abs() < 1e-8 {
        return None;
    }
    let t = -lo.z / ld.z;
    if t <= 0.0 || !t.is_finite() {
        return None;
    }
    let hit = lo + ld * t;
    Some(Vec2::new(hit.x as f32, hit.y as f32))
}

/// 判斷 2D 點是否落在三角形陣列 `[x0, y0, x1, y1, x2, y2, ...]` 所表示的封閉區域內。
pub fn point_in_region_tris(p: Vec2, tris: &[f32]) -> bool {
    let area2 = |a: Vec2, b: Vec2, c: Vec2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let mut i = 0usize;
    while i + 5 < tris.len() {
        let a = Vec2::new(tris[i], tris[i + 1]);
        let b = Vec2::new(tris[i + 2], tris[i + 3]);
        let c = Vec2::new(tris[i + 4], tris[i + 5]);
        let d1 = area2(p, a, b);
        let d2 = area2(p, b, c);
        let d3 = area2(p, c, a);
        let has_neg = d1 < -1e-5 || d2 < -1e-5 || d3 < -1e-5;
        let has_pos = d1 > 1e-5 || d2 > 1e-5 || d3 > 1e-5;
        if !(has_neg && has_pos) {
            return true;
        }
        i += 6;
    }
    false
}

/// 場景中可拾取的草圖目標。
pub struct SketchPickTarget<'a> {
    pub sketch_id: &'a str,
    pub top_id: &'a str,
    pub world: DMat4,
    pub entities: &'a [SketchEntity],
    pub regions: &'a [SketchRegion],
}

/// 草圖拾取命中型別。
#[derive(Clone, Debug)]
pub enum SketchPickKind {
    Entity(String),
    Region(usize),
}

/// 草圖拾取結果。
#[derive(Clone, Debug)]
pub struct SketchPickHit {
    pub sketch_id: String,
    pub top_id: String,
    pub kind: SketchPickKind,
    pub local_point: Vec2,
    pub world_point: Vec3,
    pub distance: f32,
}

/// 對場上可見草圖執行 3D 射線拾取（優先命中線條邊緣，其次命中封閉填色區域）。
pub fn pick_sketch(
    orig: Vec3,
    dir: Vec3,
    cam_world_per_px_fn: impl Fn(Vec3) -> f32,
    targets: &[SketchPickTarget<'_>],
) -> Option<SketchPickHit> {
    let mut best_line: Option<SketchPickHit> = None;
    let mut best_reg: Option<SketchPickHit> = None;

    for tgt in targets {
        let Some(lp) = ray_to_sketch_local(orig, dir, tgt.world) else {
            continue;
        };
        let wp3 = tgt.world.transform_point3(glam::DVec3::new(lp.x as f64, lp.y as f64, 0.0));
        let wp = wp3.as_vec3();
        let dist = (wp - orig).length();
        let tol = (cam_world_per_px_fn(wp) * 8.0).max(0.8) as f64;
        let lp64 = [lp.x as f64, lp.y as f64];

        if let Some(e) = sketch::nearest_entity(tgt.entities, lp64, tol) {
            if best_line.as_ref().is_none_or(|b| dist < b.distance) {
                best_line = Some(SketchPickHit {
                    sketch_id: tgt.sketch_id.to_owned(),
                    top_id: tgt.top_id.to_owned(),
                    kind: SketchPickKind::Entity(sketch::entity_id(e).to_owned()),
                    local_point: lp,
                    world_point: wp,
                    distance: dist,
                });
                continue;
            }
        }

        for (ri, reg) in tgt.regions.iter().enumerate() {
            if point_in_region_tris(lp, &reg.tris) {
                if best_reg.as_ref().is_none_or(|b| dist < b.distance) {
                    best_reg = Some(SketchPickHit {
                        sketch_id: tgt.sketch_id.to_owned(),
                        top_id: tgt.top_id.to_owned(),
                        kind: SketchPickKind::Region(ri),
                        local_point: lp,
                        world_point: wp,
                        distance: dist,
                    });
                }
                break;
            }
        }
    }

    best_line.or(best_reg)
}

/// 2D 草圖模式中的智慧吸附命中結果。
#[derive(Clone, Debug)]
pub struct SketchSnapHit {
    pub local: [f64; 2],
    pub world: Vec3,
    pub kind: SketchSnapKind,
}

/// 在草圖局部平面上依序檢測端點／圓心／中點 → 線邊 → 原點／格線，最後回落為自由座標。
pub fn sketch_snap(
    entities: &[SketchEntity],
    world: DMat4,
    raw_local: [f64; 2],
    world_per_px: f32,
    snap_grid: f64,
) -> SketchSnapHit {
    let pt_tol = (world_per_px as f64 * 12.0).max(1.0);
    let edge_tol = (world_per_px as f64 * 9.0).max(0.7);
    let mut best_pt: Option<(f64, [f64; 2], SketchSnapKind)> = None;

    for sp in sketch::snap_points(entities) {
        let d = sketch::dist2(raw_local, sp.p);
        if d <= pt_tol && best_pt.as_ref().is_none_or(|(bd, _, _)| d < *bd) {
            best_pt = Some((d, sp.p, sp.kind));
        }
    }

    let (chosen, kind) = if let Some((_, p, k)) = best_pt {
        (p, k)
    } else {
        // 檢查局部原點 [0, 0]
        let d0 = sketch::len2(raw_local);
        if d0 <= pt_tol * 0.9 {
            ([0.0, 0.0], SketchSnapKind::End)
        } else if let Some(e) = sketch::nearest_entity(entities, raw_local, edge_tol) {
            (sketch::closest_point_on_entity(e, raw_local), SketchSnapKind::Edge)
        } else if snap_grid > 0.0 {
            let gx = (raw_local[0] / snap_grid).round() * snap_grid;
            let gy = (raw_local[1] / snap_grid).round() * snap_grid;
            let gp = [gx, gy];
            if sketch::dist2(raw_local, gp) <= pt_tol * 0.75 {
                (gp, SketchSnapKind::Grid)
            } else {
                (raw_local, SketchSnapKind::Free)
            }
        } else {
            (raw_local, SketchSnapKind::Free)
        }
    };

    let world_pt = world.transform_point3(glam::DVec3::new(chosen[0], chosen[1], 0.0)).as_vec3();
    SketchSnapHit { local: chosen, world: world_pt, kind }
}

/// 針對 `geom::DisplayMesh` 直接計算所有「未選中或選中面的邊框三角形」並不需外部狀態；此處額外提供邊與端點在世界座標下的批次展開工具。
pub fn face_triangle_positions(mesh: &DisplayMesh, faces: &[u32], model: Mat4) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for &fi in faces {
        let Some(fr) = mesh.faces.get(fi as usize) else {
            continue;
        };
        for ti in fr.start..(fr.start + fr.count) {
            let k = ti as usize * 3;
            if k + 2 >= mesh.indices.len() {
                break;
            }
            for j in 0..3 {
                let vi = mesh.indices[k + j] as usize * 3;
                let p = model.transform_point3(Vec3::new(
                    mesh.positions[vi],
                    mesh.positions[vi + 1],
                    mesh.positions[vi + 2],
                ));
                out.push([p.x, p.y, p.z]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::{BBox, FaceRange};

    fn make_unit_box_mesh() -> DisplayMesh {
        // 簡化 10x10x10 立方體底面 (z=0) 與頂面 (z=10) + 2 條邊以測試面／邊／端點拾取
        let positions = vec![
            0.0, 0.0, 10.0, 10.0, 0.0, 10.0, 10.0, 10.0, 10.0, 0.0, 10.0, 10.0, // face 0: 頂面 z=10
            0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0, 0.0, 10.0, 0.0,    // face 1: 底面 z=0
        ];
        let normals = vec![
            0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
            0.0, 0.0, -1.0, 0.0, 0.0, -1.0, 0.0, 0.0, -1.0, 0.0, 0.0, -1.0,
        ];
        let indices = vec![0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6];
        let faces = vec![FaceRange { start: 0, count: 2 }, FaceRange { start: 2, count: 2 }];
        let edges = vec![
            0.0, 0.0, 10.0, 10.0, 0.0, 10.0, // edge 0
            10.0, 0.0, 10.0, 10.0, 10.0, 10.0, // edge 1
        ];
        let edge_ranges = vec![FaceRange { start: 0, count: 1 }, FaceRange { start: 1, count: 1 }];
        DisplayMesh {
            positions,
            normals,
            uv: Vec::new(),
            indices,
            faces,
            edges,
            edge_ranges,
            volume: 1000.0,
            bbox: BBox { min: [0.0, 0.0, 0.0], max: [10.0, 10.0, 10.0] },
        }
    }

    #[test]
    fn mirrored_face_normal_points_outward_and_circle_edges_are_found() {
        let mesh = make_unit_box_mesh();
        let mirrored = Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0));
        let target = SolidPickTarget { solid_id: "s1", top_id: "s1", mesh: &mesh, model: mirrored };
        let hit = pick_scene_solid(Vec3::new(5.0, 5.0, -50.0), Vec3::new(0.0, 0.0, 1.0), &[target]).unwrap();
        assert!((hit.normal - Vec3::NEG_Z).length() < 1e-4, "{:?}", hit.normal);

        let ring = |k: u32| {
            let a = k as f32 / 24.0 * std::f32::consts::TAU;
            [3.0 + 5.0 * a.cos(), 4.0 + 5.0 * a.sin(), 2.0]
        };
        let mut mesh = make_unit_box_mesh();
        mesh.edges = (0..24).flat_map(|k| [ring(k), ring(k + 1)]).flatten().collect();
        mesh.edge_ranges = vec![FaceRange { start: 0, count: 24 }];
        let (c, n) = edge_circle(&mesh, 0, Mat4::IDENTITY).unwrap();
        assert!((c - Vec3::new(3.0, 4.0, 2.0)).length() < 1e-3 && n.z.abs() > 0.999);
        assert!(edge_circle(&mesh, 0, Mat4::from_scale(Vec3::new(2.0, 1.0, 1.0))).is_none()); // 橢圓
        assert!(edge_circle(&make_unit_box_mesh(), 0, Mat4::IDENTITY).is_none());
    }

    #[test]
    fn pick_face_edge_and_vertex_on_box() {
        let mesh = make_unit_box_mesh();
        let target = SolidPickTarget {
            solid_id: "s1",
            top_id: "s1",
            mesh: &mesh,
            model: Mat4::IDENTITY,
        };
        let hit = pick_scene_solid(
            Vec3::new(5.0, 5.0, 50.0),
            Vec3::new(0.0, 0.0, -1.0),
            &[target],
        )
        .expect("應拾取到頂面");
        assert_eq!(hit.face_index, 0);
        assert!(hit.planar);
        assert!((hit.face_center - Vec3::new(5.0, 5.0, 10.0)).length() < 1e-4);
        assert!((hit.face_min - Vec3::new(0.0, 0.0, 10.0)).length() < 1e-4);
        assert!((hit.face_max - Vec3::new(10.0, 10.0, 10.0)).length() < 1e-4);

        // 偏心點擊：命中點是射線落點，不是面中心（文字任意定位靠這個）
        let off = pick_scene_solid(
            Vec3::new(2.0, 8.0, 50.0),
            Vec3::new(0.0, 0.0, -1.0),
            &[SolidPickTarget { solid_id: "s1", top_id: "s1", mesh: &mesh, model: Mat4::IDENTITY }],
        )
        .unwrap();
        assert!((off.point - Vec3::new(2.0, 8.0, 10.0)).length() < 1e-4, "{:?}", off.point);
        assert!((off.face_center - Vec3::new(5.0, 5.0, 10.0)).length() < 1e-4);

        let mut cam = Camera::default();
        cam.pos = Vec3::new(5.0, -40.0, 40.0);
        cam.target = Vec3::new(5.0, 5.0, 5.0);
        let vw = 800.0;
        let vh = 600.0;
        let edge_mid_screen = cam.world_to_screen(Vec3::new(5.0, 0.0, 10.0), vw, vh).unwrap();
        let ep = pick_edge(
            &cam,
            vw,
            vh,
            edge_mid_screen[0],
            edge_mid_screen[1],
            &[SolidPickTarget { solid_id: "s1", top_id: "s1", mesh: &mesh, model: Mat4::IDENTITY }],
            12.0,
        )
        .expect("應拾取到邊 0");
        assert_eq!(ep.edge_index, 0);

        let v_screen = cam.world_to_screen(Vec3::new(10.0, 0.0, 10.0), vw, vh).unwrap();
        let vp = pick_vertex(
            &cam,
            vw,
            vh,
            v_screen[0] + 1.0,
            v_screen[1] - 1.0,
            &[SolidPickTarget { solid_id: "s1", top_id: "s1", mesh: &mesh, model: Mat4::IDENTITY }],
            12.0,
        )
        .expect("應拾取到頂點");
        assert!((vp.point - Vec3::new(10.0, 0.0, 10.0)).length() < 1e-3);
    }

    #[test]
    fn grouped_solid_hit_keeps_solid_and_top_ids() {
        let mesh = make_unit_box_mesh();
        let target = SolidPickTarget { solid_id: "child", top_id: "group", mesh: &mesh, model: Mat4::IDENTITY };
        let hit = pick_scene_solid(Vec3::new(5.0, 5.0, 50.0), Vec3::new(0.0, 0.0, -1.0), &[target]).unwrap();
        assert_eq!((hit.solid_id.as_str(), hit.top_id.as_str()), ("child", "group"));
    }

    #[test]
    fn only_straight_edges_can_be_an_axis() {
        let mut mesh = make_unit_box_mesh();
        let (a, b) = straight_edge_ends(&mesh, 0, Mat4::IDENTITY).expect("方塊的邊是直線");
        assert!((b - a).length() > 1.0);
        // 折線（模擬圓弧）不可當軸
        mesh.edges = vec![0.0, 0.0, 0.0, 5.0, 2.0, 0.0, 5.0, 2.0, 0.0, 10.0, 0.0, 0.0];
        mesh.edge_ranges = vec![geom::FaceRange { start: 0, count: 2 }];
        assert!(straight_edge_ends(&mesh, 0, Mat4::IDENTITY).is_none());
    }

    #[test]
    fn sketch_plane_alignment_and_snap() {
        let m = frame_from_face(Vec3::new(10.0, 20.0, 30.0), Vec3::Z);
        let dm = DMat4::from_cols_array(&m);
        let local = ray_to_sketch_local(
            Vec3::new(15.0, 25.0, 80.0),
            Vec3::new(0.0, 0.0, -1.0),
            dm,
        )
        .expect("應投射到草圖平面");
        assert!((local - Vec2::new(5.0, 5.0)).length() < 1e-4);

        let ents = vec![SketchEntity::Line { id: "e1".into(), a: [0.0, 0.0], b: [20.0, 0.0] }];
        let snap_end = sketch_snap(&ents, dm, [19.7, 0.2], 0.1, 5.0);
        assert_eq!(snap_end.kind, SketchSnapKind::End);
        assert!((snap_end.local[0] - 20.0).abs() < 1e-6);

        let snap_mid = sketch_snap(&ents, dm, [10.1, 0.3], 0.1, 5.0);
        assert_eq!(snap_mid.kind, SketchSnapKind::Mid);
        assert!((snap_mid.local[0] - 10.0).abs() < 1e-6);

        let tris = vec![0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0, 10.0];
        assert!(point_in_region_tris(Vec2::new(4.0, 6.0), &tris));
        assert!(!point_in_region_tris(Vec2::new(12.0, 6.0), &tris));
    }

    #[test]
    fn pick_feature_arrows_picks_nearest_axis_tip() {
        let mut cam = Camera::default();
        cam.pos = Vec3::new(60.0, -80.0, 60.0);
        cam.target = Vec3::ZERO;
        let (vw, vh) = (800.0, 600.0);
        let arrows = [
            (Vec3::ZERO, Vec3::X, 30.0),
            (Vec3::ZERO, Vec3::Y, 30.0),
            (Vec3::ZERO, Vec3::Z, 30.0),
        ];
        for (axis, &(_, dir, len)) in arrows.iter().enumerate() {
            let tip = dir * len;
            let sp = cam.world_to_screen(tip, vw, vh).unwrap();
            assert_eq!(
                pick_feature_arrows(&cam, vw, vh, sp[0], sp[1], &arrows),
                Some(axis),
                "軸 {axis} 的箭尖應拾取到自己"
            );
        }
        assert_eq!(pick_feature_arrows(&cam, vw, vh, 0.0, 0.0, &arrows), None);
        assert_eq!(pick_feature_arrows(&cam, vw, vh, 400.0, 300.0, &[]), None);
    }
}
