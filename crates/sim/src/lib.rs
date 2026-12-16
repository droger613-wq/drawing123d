//! P1 碰撞預覽的幾何查詢（0.33.0）：封裝 Parry（parry3d-f64）。
//!
//! 公開介面只用 `f64`、頂點陣列與 column-major `[f64; 16]` 世界矩陣，
//! Parry／glamx 型別不外洩到上層（規劃 MOTION_PHYSICS_PLAN 第 8 節）。
//! 單位一律 mm、秒。形狀是三角網格；縮放烘進頂點，姿態只留平移＋旋轉。

use glam::{DMat4, DQuat, DVec3};
use parry3d_f64::math::{Pose, Vector};
use parry3d_f64::query::{self, NonlinearRigidMotion};
use parry3d_f64::shape::TriMesh;

/// 一個實體的碰撞形狀：局部座標三角網格（mm）。
#[derive(Clone, Debug)]
pub struct MeshShape {
    pub positions: Vec<[f64; 3]>,
    pub indices: Vec<[u32; 3]>,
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
        Self { positions, indices }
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

    fn trimesh(&self, scale: DVec3) -> Result<TriMesh, String> {
        if self.is_empty() {
            return Err("empty mesh".into());
        }
        let verts: Vec<Vector> = self
            .positions
            .iter()
            .map(|p| Vector::new(p[0] * scale.x, p[1] * scale.y, p[2] * scale.z))
            .collect();
        TriMesh::new(verts, self.indices.clone()).map_err(|e| format!("trimesh: {e:?}"))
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
    (Pose::from_parts(Vector::new(t.x, t.y, t.z), parry_quat(q)), s)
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
    let ga = a.trimesh(sa)?;
    let gb = b.trimesh(sb)?;
    query::distance(&pa, &ga, &pb, &gb)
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
    let ga = a.trimesh(sa)?;
    let gb = b.trimesh(sb)?;
    query::intersection_test(&pa, &ga, &pb, &gb)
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
    /// 起始姿態就已重疊／接觸。
    pub initial_overlap: bool,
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
    if a.is_empty() || b.is_empty() {
        return Err("empty mesh".into());
    }
    if !(t1 > t0) {
        return Err("empty time interval".into());
    }
    let (ma, mb) = pose_at(t0);
    if intersects_at(a, &ma, b, &mb)? || distance_at(a, &ma, b, &mb)? <= tol_mm {
        return Ok(Some(Contact {
            time: t0,
            point: midpoint(&ma, &mb),
            initial_overlap: true,
            method: "bisect",
        }));
    }
    let mut budget = 4096usize;
    search(a, b, pose_at, t0, t1, tol_mm, &mut budget)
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
) -> Result<Option<Contact>, String> {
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
    if let Some(c) = search(a, b, pose_at, ta, tm, tol_mm, budget)? {
        return Ok(Some(c));
    }
    search(a, b, pose_at, tm, tb, tol_mm, budget)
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
    let ga = a.trimesh(sa).ok()?;
    let gb = b.trimesh(sb).ok()?;
    let hit =
        query::cast_shapes_nonlinear(&motion_a, &ga, &motion_b, &gb, 0.0, dt, true).ok()??;
    let time = ta + hit.time_of_impact.clamp(0.0, dt);
    Some(Contact {
        time,
        point: [hit.witness1.x, hit.witness1.y, hit.witness1.z],
        initial_overlap: false,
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
        MeshShape { positions, indices }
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
        // 門：長 100 的薄板繞 z 軸（鉸鏈在原點）1 秒轉 90°；牆在 x=60..70。
        // 板尖半徑 100，接觸牆面 x=60 時角度約 acos(60/100)=53.13° → t≈0.59s。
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
        assert!((deg - 53.13).abs() < 2.0, "deg={deg} t={}", c.time);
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
    }
}
