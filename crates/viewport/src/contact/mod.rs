//! 兩個物體的接觸處：平面貼著平面是一塊區域，圓柱靠著平面或另一個圓柱是一條線，
//! 軸插在同樣大小的孔裡則取共同的軸線。放互動節點時吸附用，純邏輯。
//!
//! 球面與自由曲面不處理。

mod region;
mod round;
#[cfg(test)]
mod tests;

use crate::Camera;
use crate::facesnap::{FaceSnapKind, FaceSnapPoint};
use crate::subpick::{SolidPickTarget, inspect_face};
use glam::{DVec3, Vec3};
use region::Flat;
use round::Cylinder;

/// 兩個面相距在這以內就當成貼著（mm）；手動擺放和角度取整會差到百分之幾。
const TOUCH: f64 = 0.05;
/// 邊讓給附近特徵點的距離（畫面像素）：游標離特徵點比離邊遠這麼多時才吸到邊。
const EDGE_PX: f32 = 9.0;
/// 三角形太多的面（掃描檔）不算，避免卡住畫面。
const MAX_TRIS: u32 = 4000;

/// 一處接觸。
#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub center: Vec3,
    /// 平面接觸是面的法向，線接觸是線的方向。
    pub axis: Vec3,
    /// 只碰到一條線。
    pub line: bool,
    pub corners: Vec<Vec3>,
    pub mids: Vec<Vec3>,
    /// 接觸面的輪廓，或接觸線本身。
    pub edges: Vec<[Vec3; 2]>,
}

/// 游標吸到的接觸點。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactSnap {
    pub at: FaceSnapPoint,
    pub axis: Vec3,
    /// 吸在邊上時，那條邊的方向。
    pub along: Option<Vec3>,
    pub line: bool,
}

enum Shape {
    Flat(Flat),
    Round(Cylinder),
}

struct Face {
    shape: Shape,
    lo: DVec3,
    hi: DVec3,
}

/// 面上的三角形，世界座標，繞向朝外。
fn triangles(t: &SolidPickTarget<'_>, face: u32) -> Vec<[DVec3; 3]> {
    let mut out = crate::axis::corners(t.mesh, face, t.model);
    if t.model.determinant() < 0.0 {
        out.iter_mut().for_each(|t| t.swap(1, 2));
    }
    out
}

fn faces(targets: &[&SolidPickTarget<'_>]) -> Vec<Face> {
    let mut out = Vec::new();
    for t in targets {
        for i in 0..t.mesh.faces.len() as u32 {
            if t.mesh.faces[i as usize].count > MAX_TRIS {
                continue;
            }
            let Some(info) = inspect_face(t.mesh, i, t.model) else { continue };
            let tris = triangles(t, i);
            let shape = if info.planar {
                Flat::new(&tris).map(Shape::Flat)
            } else {
                Cylinder::new(t, i, &tris).map(Shape::Round)
            };
            let pad = DVec3::splat(TOUCH);
            let (lo, hi) = (info.min.as_dvec3() - pad, info.max.as_dvec3() + pad);
            out.extend(shape.map(|shape| Face { shape, lo, hi }));
        }
    }
    out
}

/// `mine` 和 `others` 之間所有的接觸處。
pub fn contacts(mine: &[&SolidPickTarget<'_>], others: &[&SolidPickTarget<'_>]) -> Vec<Contact> {
    let (mine, others) = (faces(mine), faces(others));
    let mut out: Vec<Contact> = Vec::new();
    for a in &mine {
        for b in others.iter().filter(|b| a.lo.cmple(b.hi).all() && b.lo.cmple(a.hi).all()) {
            let found: Vec<Contact> = match (&a.shape, &b.shape) {
                (Shape::Flat(a), Shape::Flat(b)) => region::overlap(a, b).into_iter().collect(),
                (Shape::Round(a), Shape::Round(b)) => round::two_rounds(a, b).into_iter().collect(),
                (Shape::Round(r), Shape::Flat(f)) | (Shape::Flat(f), Shape::Round(r)) => round::on_flat(r, f),
            };
            for c in found {
                // 圓角和相連平面的交界會各算到一次
                let same = |o: &Contact| o.line == c.line && (o.center - c.center).length() < 0.1;
                if !out.iter().any(same) {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// 線段組成的線接觸。
fn line_contact(a: DVec3, b: DVec3) -> Contact {
    let (a, b) = (a.as_vec3(), b.as_vec3());
    Contact {
        center: (a + b) * 0.5,
        axis: (b - a).normalize_or(Vec3::Z),
        line: true,
        corners: vec![a, b],
        mids: Vec::new(),
        edges: vec![[a, b]],
    }
}

/// 游標半徑內最近的接觸點：中心、角點與邊中點優先，其次是邊上任意位置。
pub fn nearest(contacts: &[Contact], camera: &Camera, w: f32, h: f32, cursor: [f32; 2], radius: f32) -> Option<ContactSnap> {
    let px = |p: Vec3| {
        let s = camera.world_to_screen(p, w, h)?;
        Some((s[0] - cursor[0]).hypot(s[1] - cursor[1]))
    };
    let mut best: Option<(f32, ContactSnap)> = None;
    let mut offer = |c: &Contact, kind: FaceSnapKind, point: Vec3, along: Option<Vec3>, handicap: f32| {
        let Some(d) = px(point).filter(|d| *d <= radius) else { return };
        let score = d + handicap;
        if best.as_ref().is_none_or(|b| score < b.0) {
            let at = FaceSnapPoint { kind, point };
            best = Some((score, ContactSnap { at, axis: c.axis, along, line: c.line }));
        }
    };
    let (orig, dir) = camera.ray_from_screen(cursor[0], cursor[1], w, h);
    for c in contacts {
        offer(c, FaceSnapKind::ContactCenter, c.center, None, -4.0);
        let side = |p: Vec3| c.edges.iter().find(|[a, b]| near_segment(p, *a, *b)).map(|[a, b]| (*b - *a).normalize_or_zero());
        for p in &c.corners {
            offer(c, FaceSnapKind::ContactCorner, *p, side(*p), 0.0);
        }
        for p in &c.mids {
            offer(c, FaceSnapKind::ContactMid, *p, side(*p), 0.0);
        }
        for [a, b] in &c.edges {
            if let Some(p) = on_segment(orig, dir, *a, *b) {
                offer(c, FaceSnapKind::ContactEdge, p, Some((*b - *a).normalize_or_zero()), EDGE_PX);
            }
        }
    }
    best.map(|(_, s)| s)
}

fn near_segment(p: Vec3, a: Vec3, b: Vec3) -> bool {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
    (a + ab * t - p).length() < 0.01
}

/// 線段上離視線最近的點。
fn on_segment(orig: Vec3, dir: Vec3, a: Vec3, b: Vec3) -> Option<Vec3> {
    let len = (b - a).length();
    let n = (b - a).try_normalize()?;
    let t = crate::gizmo::gizmo_line_param(orig, dir, a, n)?;
    Some(a + n * t.clamp(0.0, len))
}
