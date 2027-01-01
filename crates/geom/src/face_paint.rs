//! 實體其中一面自己的材質，以及貼圖在面上的位置。
//!
//! 面的編號會隨著實體改變而重排，所以記的是面上的一點和朝向，要用的時候
//! 再到當時的網格裡找；實體變高、變寬或復原後都找得回來。

use crate::{DisplayMesh, MaterialSpec, Vec3};
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

/// 貼圖在面上的位置（面座標，mm 與度）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TexturePlace {
    #[serde(default)]
    pub offset: [f64; 2],
    #[serde(default)]
    pub angle: f64,
    /// 貼圖放大的倍率。
    #[serde(default = "one")]
    pub scale: f64,
}

fn one() -> f64 {
    1.0
}

impl Default for TexturePlace {
    fn default() -> Self {
        Self { offset: [0.0; 2], angle: 0.0, scale: 1.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FacePaint {
    /// 面上的一點與朝外的方向（實體局部座標）。
    pub point: Vec3,
    pub normal: Vec3,
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mat: Option<MaterialSpec>,
    #[serde(default)]
    pub place: TexturePlace,
}

/// 面座標的兩個方向：直立的面 v 朝上，水平的面 u 是 X。
pub fn face_axes(normal: Vec3) -> (Vec3, Vec3) {
    let n = DVec3::from_array(normal).normalize_or(DVec3::Z);
    let up = if n.z.abs() > 0.999 { DVec3::Y } else { DVec3::Z };
    let u = up.cross(n).normalize();
    (u.to_array(), n.cross(u).to_array())
}

impl FacePaint {
    /// 面上一點的貼圖座標；`tile` 是一張貼圖的大小（mm）。
    pub fn uv(&self, p: Vec3, tile: f64) -> [f32; 2] {
        let (u, v) = face_axes(self.normal);
        let p = DVec3::from_array(p);
        let at = DVec2::new(p.dot(DVec3::from_array(u)), p.dot(DVec3::from_array(v))) - DVec2::from_array(self.place.offset);
        let at = DVec2::from_angle(-self.place.angle.to_radians()).rotate(at) / (tile * self.place.scale).max(1e-6);
        // 貼圖的 v 由上往下
        [at.x as f32, -at.y as f32]
    }
}

/// 沒有面座標時，依朝向從三個軸投影的貼圖座標。
pub fn box_uv(p: Vec3, normal: Vec3, tile: f64) -> [f32; 2] {
    let n = normal.map(f64::abs);
    let (u, v) = if n[2] >= n[0] && n[2] >= n[1] { (p[0], p[1]) } else if n[0] >= n[1] { (p[1], p[2]) } else { (p[0], p[2]) };
    [(u / tile) as f32, (-v / tile) as f32]
}

/// 點到三角形的最近點。
fn nearest_in(t: &[DVec3; 3], p: DVec3) -> DVec3 {
    let [a, b, c] = *t;
    let n = (b - a).cross(c - a);
    if n.length_squared() > 0.0 {
        let q = p - n * ((p - a).dot(n) / n.length_squared());
        let inside = |x: DVec3, y: DVec3| (y - x).cross(q - x).dot(n) >= 0.0;
        if inside(a, b) && inside(b, c) && inside(c, a) {
            return q;
        }
    }
    let on = |x: DVec3, y: DVec3| x + (y - x) * ((p - x).dot(y - x) / (y - x).length_squared().max(1e-30)).clamp(0.0, 1.0);
    [on(a, b), on(b, c), on(c, a)].into_iter().min_by(|x, y| x.distance_squared(p).total_cmp(&y.distance_squared(p))).unwrap_or(a)
}

/// 點到三角形有多遠。
pub fn distance(t: &[DVec3; 3], p: DVec3) -> f64 {
    nearest_in(t, p).distance(p)
}

fn triangles(mesh: &DisplayMesh, face: usize) -> impl Iterator<Item = [DVec3; 3]> + '_ {
    let at = |i: u32| DVec3::from_array(std::array::from_fn(|k| f64::from(mesh.positions[i as usize * 3 + k])));
    let r = mesh.faces[face];
    mesh.indices[r.start as usize * 3..(r.start + r.count) as usize * 3].chunks_exact(3).map(move |t| [at(t[0]), at(t[1]), at(t[2])])
}

/// 找出塗過的那一面：朝向要相同，沿著那個方向移動過的面也認得，離得最近的優先。
pub fn face_of(mesh: &DisplayMesh, paint: &FacePaint) -> Option<u32> {
    let (p, n) = (DVec3::from_array(paint.point), DVec3::from_array(paint.normal).normalize_or_zero());
    let mut best: Option<(f64, f64, u32)> = None;
    for face in 0..mesh.faces.len() {
        for t in triangles(mesh, face) {
            if (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero().dot(n) < 0.95 {
                continue;
            }
            let d = nearest_in(&t, p) - p;
            let rise = d.dot(n);
            // 側向離開的才算不在面上；高低差只用來比較
            let side = (d - n * rise).length();
            let side = if side < 1e-3 { 0.0 } else { side };
            let key = (side, rise.abs(), face as u32);
            if best.is_none_or(|b| (key.0, key.1) < (b.0, b.1)) {
                best = Some(key);
            }
        }
    }
    let size = (DVec3::from_array(mesh.bbox.max) - DVec3::from_array(mesh.bbox.min)).length();
    // 面縮小到點的旁邊還算，離得太遠就是那一面不見了
    best.filter(|b| b.0 <= size * 0.5).map(|b| b.2)
}

/// 塗上 `new`；同一面原本的拿掉。
pub fn with_paint(mesh: &DisplayMesh, old: &[FacePaint], new: FacePaint) -> Vec<FacePaint> {
    let face = face_of(mesh, &new);
    let other = |p: &&FacePaint| face.is_none() || face_of(mesh, p) != face;
    old.iter().filter(other).cloned().chain(std::iter::once(new.clone())).collect()
}

/// 每一面用第幾個塗色；同一面後塗的蓋掉先塗的。
pub fn painted_faces(mesh: &DisplayMesh, paints: &[FacePaint]) -> Vec<Option<usize>> {
    let mut out = vec![None; mesh.faces.len()];
    for (i, paint) in paints.iter().enumerate() {
        if let Some(face) = face_of(mesh, paint) {
            out[face as usize] = Some(i);
        }
    }
    out
}

/// 只留下指定的面；`uv` 有給就換成它算出的貼圖座標。不含邊線。
pub fn only_faces(mesh: &DisplayMesh, keep: impl Fn(usize) -> bool, uv: Option<&dyn Fn(Vec3) -> [f32; 2]>) -> DisplayMesh {
    let mut out = DisplayMesh {
        positions: Vec::new(),
        normals: Vec::new(),
        uv: Vec::new(),
        indices: Vec::new(),
        faces: Vec::new(),
        edges: Vec::new(),
        edge_ranges: Vec::new(),
        volume: 0.0,
        bbox: mesh.bbox,
    };
    let mut moved = vec![u32::MAX; mesh.positions.len() / 3];
    for (_, r) in mesh.faces.iter().enumerate().filter(|(i, _)| keep(*i)) {
        let start = (out.indices.len() / 3) as u32;
        for &i in &mesh.indices[r.start as usize * 3..(r.start + r.count) as usize * 3] {
            let at = i as usize;
            if moved[at] == u32::MAX {
                moved[at] = (out.positions.len() / 3) as u32;
                let p = &mesh.positions[at * 3..at * 3 + 3];
                out.positions.extend_from_slice(p);
                out.normals.extend_from_slice(&mesh.normals[at * 3..at * 3 + 3]);
                match uv {
                    Some(f) => out.uv.extend(f([p[0], p[1], p[2]].map(f64::from))),
                    None => out.uv.extend(mesh.uv.get(at * 2..at * 2 + 2).unwrap_or_default()),
                }
            }
            out.indices.push(moved[at]);
        }
        out.faces.push(crate::FaceRange { start, count: r.count });
    }
    out
}

#[cfg(test)]
#[path = "face_paint_tests.rs"]
mod tests;
