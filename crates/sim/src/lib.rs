//! P1 碰撞預覽的幾何查詢（0.33.0）：封裝 Parry（parry3d-f64）。
//!
//! 公開介面只用 `f64`、頂點陣列與 column-major `[f64; 16]` 世界矩陣，
//! Parry／glamx 型別不外洩到上層（規劃 MOTION_PHYSICS_PLAN 第 8 節）。
//! 單位一律 mm、秒。形狀是三角網格；縮放烘進頂點，姿態只留平移＋旋轉。

pub mod physics;

use glam::{DMat4, DQuat, DVec3};
use parry3d_f64::math::{Pose, Vector};
use parry3d_f64::query::{self, NonlinearRigidMotion};
use parry3d_f64::shape::{SharedShape, TriMesh};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// 碰撞形狀策略（移植自 feature/collision-physics 的 ShapeMode）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ShapeMode {
    /// 三角網格（預設）：照外形，孔、槽與薄壁不會被填滿。
    #[default]
    Mesh,
    /// 單一凸包：最快，但會填滿孔與槽，可能誤報。
    Hull,
    /// 多個凸形組合（體素分解）：可表示部分凹形，細小間隙仍可能被填滿。
    Convex,
}

impl ShapeMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "mesh" => Some(Self::Mesh),
            "hull" => Some(Self::Hull),
            "convex" => Some(Self::Convex),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Mesh => "mesh",
            Self::Hull => "hull",
            Self::Convex => "convex",
        }
    }
}

/// 中途取消與進度回報（配對數）。
#[derive(Debug, Default)]
pub struct Control {
    pub cancel: AtomicBool,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
}

impl Control {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// 一個實體的碰撞形狀：局部座標三角網格（mm）。
#[derive(Clone, Debug, Default)]
pub struct MeshShape {
    pub positions: Vec<[f64; 3]>,
    pub indices: Vec<[u32; 3]>,
    pub mode: ShapeMode,
}

impl MeshShape {
    /// 從 f32 位置陣列（xyz 連續）與索引陣列建立；退化三角形會被剔除。
    pub fn from_flat(positions: &[f32], indices: &[u32]) -> Self {
        let positions: Vec<[f64; 3]> = positions
            .chunks_exact(3)
            .map(|p| [p[0] as f64, p[1] as f64, p[2] as f64])
            .collect();
        let n = positions.len() as u32;
        let indices: Vec<[u32; 3]> = indices
            .chunks_exact(3)
            .map(|t| [t[0], t[1], t[2]])
            .filter(|t| t.iter().all(|&i| i < n) && t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
            .collect();
        Self {
            positions,
            indices,
            mode: ShapeMode::Mesh,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() || self.indices.is_empty()
    }

    /// 局部包圍盒（min, max）。
    pub fn bbox(&self) -> ([f64; 3], [f64; 3]) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in &self.positions {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        (lo, hi)
    }

    /// 頂點離局部原點的最大距離（運動位移上界估計用）。
    fn radius(&self) -> f64 {
        self.positions
            .iter()
            .map(|p| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt())
            .fold(0.0, f64::max)
    }

    pub fn with_mode(mut self, mode: ShapeMode) -> Self {
        self.mode = mode;
        self
    }

    fn shape(&self, scale: DVec3) -> Result<SharedShape, String> {
        if self.is_empty() {
            return Err("empty mesh".into());
        }
        let verts: Vec<Vector> = self
            .positions
            .iter()
            .map(|p| Vector::new(p[0] * scale.x, p[1] * scale.y, p[2] * scale.z))
            .collect();
        // 鏡射（負縮放）翻三角形朝向，維持法線朝外。
        let mirrored = scale.x * scale.y * scale.z < 0.0;
        let idx: Vec<[u32; 3]> = self
            .indices
            .iter()
            .map(|t| if mirrored { [t[0], t[2], t[1]] } else { *t })
            .collect();
        match self.mode {
            ShapeMode::Mesh => TriMesh::new(verts, idx)
                .map(SharedShape::new)
                .map_err(|e| format!("trimesh: {e:?}")),
            ShapeMode::Hull => {
                SharedShape::convex_hull(&verts).ok_or_else(|| "convex hull failed".to_string())
            }
            ShapeMode::Convex => Ok(SharedShape::convex_decomposition(&verts, &idx)),
        }
    }

    /// 表面取樣點（頂點＋三角形細分格點），起始重疊深度判斷用；
    /// 只用頂點時邊對齊的重疊找不到深入的點。
    fn surface_samples(&self, scale: DVec3) -> Vec<Vector> {
        const CAP: usize = 20_000;
        let verts: Vec<Vector> = self
            .positions
            .iter()
            .map(|p| Vector::new(p[0] * scale.x, p[1] * scale.y, p[2] * scale.z))
            .collect();
        let (lo, hi) = self.bbox();
        let diag = ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2))
            .sqrt()
            .max(1e-9);
        let divs = |t: &[u32; 3], spacing: f64| -> usize {
            let [a, b, c] = t.map(|i| verts[i as usize]);
            let l = (b - a).length().max((c - b).length()).max((a - c).length());
            ((l / spacing).ceil() as usize).clamp(1, 64)
        };
        let mut spacing = diag / 32.0;
        loop {
            let mut n = verts.len();
            for t in &self.indices {
                let k = divs(t, spacing);
                n += (k + 1) * (k + 2) / 2;
            }
            if n <= CAP || spacing > diag {
                break;
            }
            spacing *= 1.5;
        }
        let mut out = verts.clone();
        for t in &self.indices {
            let k = divs(t, spacing);
            let [a, b, c] = t.map(|i| verts[i as usize]);
            for i in 0..=k {
                for j in 0..=(k - i) {
                    let (u, v) = (i as f64 / k as f64, j as f64 / k as f64);
                    out.push(a + (b - a) * u + (c - a) * v);
                }
            }
        }
        if out.len() > CAP {
            let step = out.len().div_ceil(CAP);
            out = out.into_iter().step_by(step).collect();
        }
        out
    }
}

/// 把世界矩陣拆成（平移, 旋轉, 縮放）。含斜切時縮放取軸長近似。
fn decompose(m: &[f64; 16]) -> (DVec3, DQuat, DVec3) {
    let mat = DMat4::from_cols_array(m);
    let (s, q, t) = mat.to_scale_rotation_translation();
    (t, q.normalize(), s)
}

/// 專案 glam（0.34）與 parry glamx 內含的 glam（0.33）是不同 crate 版本，
/// DQuat 型別不互通；以分量重建 glamx 的 DQuat 再交給 Parry。
fn parry_quat(q: DQuat) -> parry3d_f64::glamx::DQuat {
    parry3d_f64::glamx::DQuat::from_xyzw(q.x, q.y, q.z, q.w)
}

fn pose_of(m: &[f64; 16]) -> (Pose, DVec3) {
    let (t, q, s) = decompose(m);
    (
        Pose::from_parts(Vector::new(t.x, t.y, t.z), parry_quat(q)),
        s,
    )
}

/// 兩形狀在指定世界姿態下的最小距離（mm）；接觸或穿插回 0。
pub fn distance_at(
    a: &MeshShape,
    ma: &[f64; 16],
    b: &MeshShape,
    mb: &[f64; 16],
) -> Result<f64, String> {
    let (pa, sa) = pose_of(ma);
    let (pb, sb) = pose_of(mb);
    let ga = a.shape(sa)?;
    let gb = b.shape(sb)?;
    query::distance(&pa, ga.as_ref(), &pb, gb.as_ref())
        .map(|d| d.distance)
        .map_err(|_| "distance query unsupported for this shape pair".to_string())
}

/// 兩形狀在指定世界姿態下是否相交（含接觸）。
pub fn intersects_at(
    a: &MeshShape,
    ma: &[f64; 16],
    b: &MeshShape,
    mb: &[f64; 16],
) -> Result<bool, String> {
    let (pa, sa) = pose_of(ma);
    let (pb, sb) = pose_of(mb);
    let ga = a.shape(sa)?;
    let gb = b.shape(sb)?;
    query::intersection_test(&pa, ga.as_ref(), &pb, gb.as_ref())
        .map(|r| r.intersecting)
        .map_err(|_| "intersection query unsupported for this shape pair".to_string())
}

/// 首次接觸結果。
#[derive(Clone, Debug)]
pub struct Contact {
    /// 接觸時間（秒，呼叫端給的時間軸）。
    pub time: f64,
    /// 接觸點（世界座標 mm，近似）。
    pub point: [f64; 3],
    /// 起始姿態就已體積重疊（深度超過容差）。
    pub initial_overlap: bool,
    /// 起始姿態已貼合（距離在容差內、無體積重疊；可能是允許的配合面）。
    /// 與 initial_overlap 區分：貼合不算碰撞，運動中分開後再碰到才算接觸。
    pub initial_touch: bool,
    /// 起始重疊的估計深度（mm）。
    pub depth_mm: Option<f64>,
    /// 判定方式："cast"（Parry 連續掃掠）或 "bisect"（區間細分＋相交測試）。
    pub method: &'static str,
}

/// 運動區間內的首次接觸。
///
/// `pose_at(t)` 回傳兩形狀在時間 `t` 的世界矩陣。做法：遞迴細分區間，
/// 用 Parry 距離＋位移上界剪掉不可能接觸的區間（避免薄板穿越漏檢），
/// 葉區間先試 Parry 非線性掃掠（cast_shapes_nonlinear），不支援時退回
/// 相交測試二分。`tol_mm` 是接觸容差：距離 ≤ tol 視為接觸。
/// 回 `Err` 表示查詢無法判定（形狀不支援等），呼叫端不得報為無碰撞。
pub fn first_contact<F: Fn(f64) -> ([f64; 16], [f64; 16])>(
    a: &MeshShape,
    b: &MeshShape,
    pose_at: &F,
    t0: f64,
    t1: f64,
    tol_mm: f64,
) -> Result<Option<Contact>, String> {
    first_contact_ctl(a, b, pose_at, t0, t1, tol_mm, None)
}

/// 起始狀態分類：體積重疊（深度 > 容差）／貼合（距離 ≤ 容差）／分離。
/// 深度以表面取樣點深入另一形狀的距離估計（涵蓋完全包覆）。
pub fn initial_state(
    a: &MeshShape,
    ma: &[f64; 16],
    b: &MeshShape,
    mb: &[f64; 16],
    tol_mm: f64,
) -> Result<Option<(bool, f64)>, String> {
    // 回 (是否重疊, 深度)；None 表示分離。
    let (pa, sa) = pose_of(ma);
    let (pb, sb) = pose_of(mb);
    let ga = a.shape(sa)?;
    let gb = b.shape(sb)?;
    let mut depth = 0.0f64;
    for (shape, samples, pose_s, other, pose_o) in [
        (a, a.surface_samples(sa), &pa, gb.as_ref(), &pb),
        (b, b.surface_samples(sb), &pb, ga.as_ref(), &pa),
    ] {
        let _ = shape;
        for v in &samples {
            let p = *pose_s * *v;
            let proj = other.project_point(pose_o, p, true);
            if proj.is_inside {
                let surf = other.project_point(pose_o, p, false);
                depth = depth.max((surf.point - p).length());
            }
        }
    }
    if depth > tol_mm {
        return Ok(Some((true, depth)));
    }
    // 凸形可直接取穿透深度（取樣可能漏掉薄穿透）。
    if a.mode != ShapeMode::Mesh && b.mode != ShapeMode::Mesh {
        if let Ok(Some(c)) = query::contact(&pa, ga.as_ref(), &pb, gb.as_ref(), tol_mm) {
            if c.dist < -tol_mm {
                return Ok(Some((true, -c.dist)));
            }
        }
    }
    let dist = query::distance(&pa, ga.as_ref(), &pb, gb.as_ref())
        .map(|d| d.distance)
        .map_err(|_| "distance query unsupported for this shape pair".to_string())?;
    if dist <= tol_mm || depth > 0.0 {
        Ok(Some((false, depth)))
    } else {
        Ok(None)
    }
}

pub fn first_contact_ctl<F: Fn(f64) -> ([f64; 16], [f64; 16])>(
    a: &MeshShape,
    b: &MeshShape,
    pose_at: &F,
    t0: f64,
    t1: f64,
    tol_mm: f64,
    ctl: Option<&Control>,
) -> Result<Option<Contact>, String> {
    if a.is_empty() || b.is_empty() {
        return Err("empty mesh".into());
    }
    if !(t1 > t0) {
        return Err("empty time interval".into());
    }
    let (ma, mb) = pose_at(t0);
    match initial_state(a, &ma, b, &mb, tol_mm)? {
        Some((true, depth)) => {
            return Ok(Some(Contact {
                time: t0,
                point: midpoint(&ma, &mb),
                initial_overlap: true,
                initial_touch: false,
                depth_mm: Some(depth),
                method: "initial",
            }));
        }
        Some((false, _)) => {
            // 起始貼合（允許的配合面）：先找分開的時刻，之後再碰到才算接觸；
            // 若全程貼合、或貼合直接發展成重疊，分別回報。
            return initial_touch_search(a, b, pose_at, t0, t1, tol_mm, ctl);
        }
        None => {}
    }
    let mut budget = 4096usize;
    search(a, b, pose_at, t0, t1, tol_mm, &mut budget, ctl)
}

/// 起始貼合時掃描狀態變化：貼合→重疊（接觸）、貼合→分離→再接觸（接觸）、
/// 全程貼合（回 initial_touch，不算碰撞）。
fn initial_touch_search<F: Fn(f64) -> ([f64; 16], [f64; 16])>(
    a: &MeshShape,
    b: &MeshShape,
    pose_at: &F,
    t0: f64,
    t1: f64,
    tol_mm: f64,
    ctl: Option<&Control>,
) -> Result<Option<Contact>, String> {
    const N: usize = 200;
    let mut separated_at: Option<f64> = None;
    for i in 1..=N {
        if ctl.is_some_and(|c| c.cancelled()) {
            return Err("cancelled".into());
        }
        let t = t0 + (t1 - t0) * i as f64 / N as f64;
        let (ma, mb) = pose_at(t);
        match initial_state(a, &ma, b, &mb, tol_mm)? {
            Some((true, depth)) => {
                if separated_at.is_none() {
                    // 貼合直接變重疊：接觸時間在前一取樣點與 t 之間，二分收斂。
                    let prev = t0 + (t1 - t0) * (i - 1) as f64 / N as f64;
                    let mut c = bisect(a, b, pose_at, prev, t, tol_mm)?;
                    if let Some(c) = &mut c {
                        c.depth_mm = Some(depth);
                    }
                    return Ok(c);
                }
                // 已分開後又重疊，交給一般搜尋從分離時刻找首次接觸。
                break;
            }
            Some((false, _)) => {
                if separated_at.is_some() {
                    break;
                }
            }
            None => {
                if separated_at.is_none() {
                    separated_at = Some(t);
                }
            }
        }
        if i == N && separated_at.is_none() {
            let (ma, mb) = pose_at(t0);
            return Ok(Some(Contact {
                time: t0,
                point: midpoint(&ma, &mb),
                initial_overlap: false,
                initial_touch: true,
                depth_mm: None,
                method: "initial",
            }));
        }
    }
    match separated_at {
        Some(ts) => {
            let mut budget = 4096usize;
            search(a, b, pose_at, ts, t1, tol_mm, &mut budget, ctl)
        }
        None => Ok(None),
    }
}

fn midpoint(ma: &[f64; 16], mb: &[f64; 16]) -> [f64; 3] {
    [
        (ma[12] + mb[12]) / 2.0,
        (ma[13] + mb[13]) / 2.0,
        (ma[14] + mb[14]) / 2.0,
    ]
}

/// 區間 [ta, tb] 內兩形狀任一點的最大位移上界（平移＋旋轉弧長）。
fn displacement_bound(
    a: &MeshShape,
    ma0: &[f64; 16],
    ma1: &[f64; 16],
    b: &MeshShape,
    mb0: &[f64; 16],
    mb1: &[f64; 16],
) -> f64 {
    fn one(shape: &MeshShape, m0: &[f64; 16], m1: &[f64; 16]) -> f64 {
        let (t0, q0, s0) = decompose(m0);
        let (t1, q1, s1) = decompose(m1);
        let angle = q0.angle_between(q1).abs();
        let scale = s0.abs().max_element().max(s1.abs().max_element());
        (t1 - t0).length() + shape.radius() * scale * angle
    }
    one(a, ma0, ma1) + one(b, mb0, mb1)
}

fn search<F: Fn(f64) -> ([f64; 16], [f64; 16])>(
    a: &MeshShape,
    b: &MeshShape,
    pose_at: &F,
    ta: f64,
    tb: f64,
    tol_mm: f64,
    budget: &mut usize,
    ctl: Option<&Control>,
) -> Result<Option<Contact>, String> {
    if ctl.is_some_and(|c| c.cancelled()) {
        return Err("cancelled".into());
    }
    if *budget == 0 {
        return Err("collision search budget exhausted; interval unverified".into());
    }
    *budget -= 1;
    let (ma0, mb0) = pose_at(ta);
    let (ma1, mb1) = pose_at(tb);
    let dist = distance_at(a, &ma0, b, &mb0)?;
    let bound = displacement_bound(a, &ma0, &ma1, b, &mb0, &mb1);
    if dist > bound + tol_mm {
        return Ok(None);
    }
    // 葉區間：夠短就用掃掠／二分定出接觸時間。
    if tb - ta <= 1e-4 || bound <= tol_mm.max(1e-6) {
        return leaf(a, b, pose_at, ta, tb, tol_mm);
    }
    let tm = (ta + tb) / 2.0;
    if let Some(c) = search(a, b, pose_at, ta, tm, tol_mm, budget, ctl)? {
        return Ok(Some(c));
    }
    search(a, b, pose_at, tm, tb, tol_mm, budget, ctl)
}

fn leaf<F: Fn(f64) -> ([f64; 16], [f64; 16])>(
    a: &MeshShape,
    b: &MeshShape,
    pose_at: &F,
    ta: f64,
    tb: f64,
    tol_mm: f64,
) -> Result<Option<Contact>, String> {
    // 先試 Parry 連續掃掠：由區間兩端姿態推常速度剛體運動。
    if let Some(c) = cast_leaf(a, b, pose_at, ta, tb) {
        return Ok(Some(c));
    }
    // 退回二分：找最早相交／距離 ≤ tol 的時刻。
    let hit = |t: f64| -> Result<bool, String> {
        let (ma, mb) = pose_at(t);
        Ok(intersects_at(a, &ma, b, &mb)? || distance_at(a, &ma, b, &mb)? <= tol_mm)
    };
    if !hit(tb)? {
        // 區間中途可能擦過又分開：中點也查一次，查不到就誠實回無（葉區間已很短）。
        let tm = (ta + tb) / 2.0;
        if !hit(tm)? {
            return Ok(None);
        }
        return bisect(a, b, pose_at, ta, tm, tol_mm);
    }
    bisect(a, b, pose_at, ta, tb, tol_mm)
}

fn bisect<F: Fn(f64) -> ([f64; 16], [f64; 16])>(
    a: &MeshShape,
    b: &MeshShape,
    pose_at: &F,
    mut lo: f64,
    mut hi: f64,
    tol_mm: f64,
) -> Result<Option<Contact>, String> {
    for _ in 0..40 {
        if hi - lo <= 1e-5 {
            break;
        }
        let mid = (lo + hi) / 2.0;
        let (ma, mb) = pose_at(mid);
        if intersects_at(a, &ma, b, &mb)? || distance_at(a, &ma, b, &mb)? <= tol_mm {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let (ma, mb) = pose_at(hi);
    Ok(Some(Contact {
        time: hi,
        point: midpoint(&ma, &mb),
        initial_overlap: false,
        initial_touch: false,
        depth_mm: None,
        method: "bisect",
    }))
}

/// Parry 非線性掃掠葉區間；不支援的形狀配對回 `None` 交給二分。
fn cast_leaf<F: Fn(f64) -> ([f64; 16], [f64; 16])>(
    a: &MeshShape,
    b: &MeshShape,
    pose_at: &F,
    ta: f64,
    tb: f64,
) -> Option<Contact> {
    let dt = tb - ta;
    if dt <= 0.0 {
        return None;
    }
    let motion = |m0: &[f64; 16], m1: &[f64; 16]| -> (NonlinearRigidMotion, DVec3) {
        let (t0, q0, s0) = decompose(m0);
        let (t1, q1, _) = decompose(m1);
        let dq = (q1 * q0.inverse()).normalize();
        let (axis, angle) = dq.to_axis_angle();
        let angvel = if angle.is_finite() {
            axis * (angle / dt)
        } else {
            DVec3::ZERO
        };
        let linvel = (t1 - t0) / dt;
        (
            NonlinearRigidMotion::new(
                Pose::from_parts(Vector::new(t0.x, t0.y, t0.z), parry_quat(q0)),
                Vector::ZERO,
                Vector::new(linvel.x, linvel.y, linvel.z),
                Vector::new(angvel.x, angvel.y, angvel.z),
            ),
            s0,
        )
    };
    let (ma0, mb0) = pose_at(ta);
    let (ma1, mb1) = pose_at(tb);
    let (motion_a, sa) = motion(&ma0, &ma1);
    let (motion_b, sb) = motion(&mb0, &mb1);
    let ga = a.shape(sa).ok()?;
    let gb = b.shape(sb).ok()?;
    let hit = query::cast_shapes_nonlinear(
        &motion_a,
        ga.as_ref(),
        &motion_b,
        gb.as_ref(),
        0.0,
        dt,
        true,
    )
    .ok()??;
    let time = ta + hit.time_of_impact.clamp(0.0, dt);
    Some(Contact {
        time,
        point: [hit.witness1.x, hit.witness1.y, hit.witness1.z],
        initial_overlap: false,
        initial_touch: false,
        depth_mm: None,
        method: "cast",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(size: f64) -> MeshShape {
        let h = size / 2.0;
        let mut positions = Vec::new();
        for z in [-h, h] {
            for y in [-h, h] {
                for x in [-h, h] {
                    positions.push([x, y, z]);
                }
            }
        }
        // 頂點序：z,y,x 二進位；六面各兩三角形（朝外與否不影響距離／相交）。
        let quads = [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ];
        let mut indices = Vec::new();
        for q in quads {
            indices.push([q[0], q[1], q[2]]);
            indices.push([q[0], q[2], q[3]]);
        }
        MeshShape {
            positions,
            indices,
            mode: ShapeMode::Mesh,
        }
    }

    fn translate(x: f64, y: f64, z: f64) -> [f64; 16] {
        DMat4::from_translation(DVec3::new(x, y, z)).to_cols_array()
    }

    #[test]
    fn distance_and_intersection() {
        let a = cube(10.0);
        let b = cube(10.0);
        let d = distance_at(
            &a,
            &translate(0.0, 0.0, 0.0),
            &b,
            &translate(30.0, 0.0, 0.0),
        )
        .unwrap();
        assert!((d - 20.0).abs() < 1e-6, "d={d}");
        assert!(
            !intersects_at(
                &a,
                &translate(0.0, 0.0, 0.0),
                &b,
                &translate(30.0, 0.0, 0.0)
            )
            .unwrap()
        );
        assert!(
            intersects_at(&a, &translate(0.0, 0.0, 0.0), &b, &translate(5.0, 0.0, 0.0)).unwrap()
        );
    }

    #[test]
    fn first_contact_translation() {
        // a 從 x=0 以 10mm/s 往 +x，b 固定 x=30（邊長 10）：接觸在 x=20 → t=2s。
        let a = cube(10.0);
        let b = cube(10.0);
        let pose = |t: f64| (translate(10.0 * t, 0.0, 0.0), translate(30.0, 0.0, 0.0));
        let c = first_contact(&a, &b, &pose, 0.0, 5.0, 0.0)
            .unwrap()
            .expect("contact");
        assert!((c.time - 2.0).abs() < 0.01, "t={}", c.time);
        assert!(!c.initial_overlap);
    }

    #[test]
    fn first_contact_rotation_door() {
        // 門：長 100、厚 2 的薄板繞 z 軸（鉸鏈在原點）1 秒轉 90°；
        // 牆是邊長 10 的方塊，中心 (65,25,25)，即 x=60..70、y=20..30。
        // 首次接觸是門的迎面（局部 y=1 平面）掃到牆角 (70,20)：
        // -70·sinθ + 20·cosθ = 1 → θ≈15.158° → t≈0.168s。
        // （不是板尖撞 x=60 平面；牆 y 只到 20..30，迎面先碰到牆角。）
        let door = MeshShape {
            positions: vec![
                [0.0, -1.0, 0.0],
                [100.0, -1.0, 0.0],
                [100.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 50.0],
                [100.0, -1.0, 50.0],
                [100.0, 1.0, 50.0],
                [0.0, 1.0, 50.0],
            ],
            indices: cube(2.0).indices,
            mode: ShapeMode::Mesh,
        };
        let wall = cube(10.0);
        let pose = |t: f64| {
            let ang = std::f64::consts::FRAC_PI_2 * t;
            (
                DMat4::from_rotation_z(ang).to_cols_array(),
                translate(65.0, 25.0, 25.0),
            )
        };
        let c = first_contact(&door, &wall, &pose, 0.0, 1.0, 0.0)
            .unwrap()
            .expect("contact");
        let deg = c.time * 90.0;
        // 規劃要求首次接觸角度誤差 <0.5°。
        assert!((deg - 15.158).abs() < 0.5, "deg={deg} t={}", c.time);
    }

    #[test]
    fn no_contact_and_initial_overlap() {
        let a = cube(10.0);
        let b = cube(10.0);
        let pose = |t: f64| (translate(0.0, 10.0 * t, 0.0), translate(100.0, 0.0, 0.0));
        assert!(
            first_contact(&a, &b, &pose, 0.0, 2.0, 0.0)
                .unwrap()
                .is_none()
        );
        let pose2 = |_t: f64| (translate(0.0, 0.0, 0.0), translate(5.0, 0.0, 0.0));
        let c = first_contact(&a, &b, &pose2, 0.0, 1.0, 0.0)
            .unwrap()
            .unwrap();
        assert!(c.initial_overlap && c.time == 0.0);
        assert!(c.depth_mm.unwrap() > 0.0);
    }

    #[test]
    fn initial_touch_is_not_overlap() {
        // 兩方塊面貼面（a 在 0、b 在 x=10，邊長 10）：貼合不是重疊。
        let a = cube(10.0);
        let b = cube(10.0);
        let pose = |_t: f64| (translate(0.0, 0.0, 0.0), translate(10.0, 0.0, 0.0));
        let c = first_contact(&a, &b, &pose, 0.0, 1.0, 0.01)
            .unwrap()
            .unwrap();
        assert!(c.initial_touch && !c.initial_overlap);
        // 貼合後分開再撞回來：算運動中的接觸。
        let pose2 = |t: f64| {
            let x = if t < 0.5 {
                -20.0 * t
            } else {
                -10.0 + 40.0 * (t - 0.5)
            };
            (translate(x, 0.0, 0.0), translate(10.0, 0.0, 0.0))
        };
        let c2 = first_contact(&a, &b, &pose2, 0.0, 1.0, 0.01)
            .unwrap()
            .unwrap();
        assert!(!c2.initial_touch && !c2.initial_overlap, "{c2:?}");
        assert!((c2.time - 0.75).abs() < 0.05, "t={}", c2.time);
    }

    #[test]
    fn shape_modes_and_cancel() {
        for mode in [ShapeMode::Mesh, ShapeMode::Hull, ShapeMode::Convex] {
            let a = cube(10.0).with_mode(mode);
            let b = cube(10.0).with_mode(mode);
            let d = distance_at(
                &a,
                &translate(0.0, 0.0, 0.0),
                &b,
                &translate(30.0, 0.0, 0.0),
            )
            .unwrap();
            assert!((d - 20.0).abs() < 1e-6, "{mode:?} d={d}");
            assert_eq!(ShapeMode::parse(mode.name()), Some(mode));
        }
        let ctl = Control::default();
        ctl.cancel.store(true, Ordering::Relaxed);
        let a = cube(10.0);
        let b = cube(10.0);
        let pose = |t: f64| (translate(10.0 * t, 0.0, 0.0), translate(30.0, 0.0, 0.0));
        assert_eq!(
            first_contact_ctl(&a, &b, &pose, 0.0, 5.0, 0.0, Some(&ctl)).unwrap_err(),
            "cancelled"
        );
    }
}
