//! 平面的吸附點：角點（邊的端點＝線條交叉點）、面中心、邊中點、圓心。
//! 打孔、共用孔與面貼齊共用，讓使用者點面時可以對準面的特徵點，而不是只拿到射線打到的任意一點。
//! 純邏輯，不依賴 egui／wgpu，方便單元測試。

use crate::Camera;
use crate::subpick::{edge_circle, edge_points, inspect_face};
use geom::DisplayMesh;
use glam::{Mat4, Vec3};

/// 吸附點種類；畫面標記與提示文字依此區分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceSnapKind {
    /// 面輪廓的角點，也就是邊與邊相交的端點。
    Corner,
    /// 面的中心（面積重心）。
    Center,
    /// 圓或圓弧邊的圓心。
    ArcCenter,
    /// 直線邊的中點。
    Midpoint,
    /// 面上草圖線條的交叉點（例如矩形的兩條對角線相交處）。
    Crossing,
    /// 兩個物體接觸面（或接觸線）的中心、角點、邊中點與邊上任意位置。
    ContactCenter,
    ContactCorner,
    ContactMid,
    ContactEdge,
}

impl FaceSnapKind {
    /// 挑選時給的像素優勢：同樣靠近游標時，交叉點與角點、中心優先於中點。
    fn bonus_px(self) -> f32 {
        match self {
            Self::Crossing => 6.0,
            Self::Corner | Self::ContactCorner => 5.0,
            Self::Center | Self::ArcCenter | Self::ContactCenter => 4.0,
            Self::Midpoint | Self::ContactMid | Self::ContactEdge => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceSnapPoint {
    pub kind: FaceSnapKind,
    pub point: Vec3,
}

/// 點是否落在三角形內（含邊界，容許 `tol`）。三點與 `p` 假設共平面。
fn in_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3, tol: f32) -> bool {
    let n = (b - a).cross(c - a);
    let n_len = n.length();
    if n_len <= 1e-12 {
        return false;
    }
    let n = n / n_len;
    // 每條邊的有號距離都不能比 -tol 更負（法向決定「內側」方向）
    [(a, b), (b, c), (c, a)].iter().all(|(s, e)| {
        let edge = *e - *s;
        let len = edge.length();
        if len <= 1e-12 {
            return true;
        }
        n.cross(edge).dot(p - *s) / len >= -tol
    })
}

/// 取得某個面的吸附點（世界座標）。非平面回傳空陣列：曲面沒有可靠的「中心」。
///
/// 邊屬於這個面的判斷：整條邊都在面所在平面上、且邊的中段落在面的三角形內或邊界上。
/// 這樣可以把鄰面的邊濾掉，又不需要核心提供面與邊的對應表。
pub fn face_snap_points(mesh: &DisplayMesh, face: u32, model: Mat4) -> Vec<FaceSnapPoint> {
    let Some(info) = inspect_face(mesh, face, model) else {
        return Vec::new();
    };
    if !info.planar {
        return Vec::new();
    }
    let Some(fr) = mesh.faces.get(face as usize) else {
        return Vec::new();
    };
    let span = (info.max - info.min).length().max(1.0);
    let tol = (span * 1e-4).max(1e-3);

    let tri_pt = |i: u32| {
        let k = i as usize * 3;
        model.transform_point3(Vec3::new(mesh.positions[k], mesh.positions[k + 1], mesh.positions[k + 2]))
    };
    let mut tris: Vec<[Vec3; 3]> = Vec::new();
    for ti in fr.start..(fr.start + fr.count) {
        let k = ti as usize * 3;
        if k + 2 >= mesh.indices.len() {
            break;
        }
        tris.push([tri_pt(mesh.indices[k]), tri_pt(mesh.indices[k + 1]), tri_pt(mesh.indices[k + 2])]);
    }
    let on_face = |p: Vec3| tris.iter().any(|t| in_triangle(p, t[0], t[1], t[2], tol * 2.0));
    let on_plane = |p: Vec3| (p - info.center).dot(info.normal).abs() <= tol * 2.0;

    let mut out: Vec<FaceSnapPoint> = Vec::new();
    let mut push = |kind: FaceSnapKind, point: Vec3| {
        if !out.iter().any(|q| q.kind == kind && (q.point - point).length() <= tol * 2.0) {
            out.push(FaceSnapPoint { kind, point });
        }
    };

    for e in 0..mesh.edge_ranges.len() as u32 {
        let pts = edge_points(mesh, e, model);
        if pts.len() < 2 || !pts.iter().all(|p| on_plane(*p)) {
            continue;
        }
        let first = pts[0];
        let last = *pts.last().unwrap_or(&first);
        // 取折線中段的點判斷是否屬於這個面（避開端點被鄰面共用的情形）
        let mid_seg = (pts.len() - 1) / 2;
        let probe = pts[mid_seg].lerp(pts[mid_seg + 1], 0.5);
        if !on_face(probe) {
            continue;
        }
        let closed = (first - last).length() <= tol * 2.0;
        if let Some((center, _)) = edge_circle(mesh, e, model) {
            push(FaceSnapKind::ArcCenter, center);
            if !closed {
                push(FaceSnapKind::Corner, first);
                push(FaceSnapKind::Corner, last);
            }
            continue;
        }
        if !closed {
            push(FaceSnapKind::Corner, first);
            push(FaceSnapKind::Corner, last);
        }
        let len = (last - first).length();
        let dir = if len > 1e-6 { (last - first) / len } else { Vec3::ZERO };
        let straight = !closed && len > 1e-6 && pts.iter().all(|p| (*p - first).cross(dir).length() <= tol * 2.0);
        if straight {
            push(FaceSnapKind::Midpoint, first.lerp(last, 0.5));
        }
    }

    push(FaceSnapKind::Center, info.center);
    out
}

/// 草圖線條在世界座標下、且落在指定平面上的吸附點：線條交叉點、端點、線中點與圓心。
///
/// 打孔時，面上的草圖（例如矩形加對角線）不是實體的邊，`face_snap_points` 看不到它，
/// 所以另外由草圖圖元算出來，再併進同一組吸附點。`world` 是草圖的世界矩陣（含爆炸位移），
/// `plane_point`／`plane_normal` 是命中面的平面；不在這個平面上的草圖點會被丟掉。
pub fn sketch_snap_points(
    entities: &[geom::SketchEntity],
    world: glam::DMat4,
    plane_point: Vec3,
    plane_normal: Vec3,
    tol: f32,
) -> Vec<FaceSnapPoint> {
    use geom::SketchEntity as E;
    // 圖元太多時兩兩求交會變慢，超過就只取端點與圓心，不做交叉
    const MAX_FOR_CROSSING: usize = 400;
    let n = plane_normal.normalize_or_zero();
    if n == Vec3::ZERO {
        return Vec::new();
    }
    let to_world = |p: [f64; 2]| {
        let w = world.transform_point3(glam::DVec3::new(p[0], p[1], 0.0));
        Vec3::new(w.x as f32, w.y as f32, w.z as f32)
    };
    let on_plane = |p: Vec3| (p - plane_point).dot(n).abs() <= tol.max(1e-4);

    let mut out: Vec<FaceSnapPoint> = Vec::new();
    let mut push = |kind: FaceSnapKind, local: [f64; 2]| {
        let point = to_world(local);
        if !on_plane(point) || !point.is_finite() {
            return;
        }
        // 同一位置只留一個，優先保留先放進來的（交叉點先放）
        if out.iter().any(|q| (q.point - point).length() <= tol.max(1e-4) * 2.0) {
            return;
        }
        out.push(FaceSnapPoint { kind, point });
    };

    if entities.len() <= MAX_FOR_CROSSING {
        for i in 0..entities.len() {
            for j in (i + 1)..entities.len() {
                for p in geom::sketch::intersect_entities(&entities[i], &entities[j]) {
                    push(FaceSnapKind::Crossing, p);
                }
            }
        }
    }
    for e in entities {
        match e {
            E::Line { a, b, .. } => {
                push(FaceSnapKind::Corner, *a);
                push(FaceSnapKind::Corner, *b);
                push(FaceSnapKind::Midpoint, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]);
            }
            E::Circle { c, .. } | E::Ellipse { c, .. } => push(FaceSnapKind::ArcCenter, *c),
            E::Arc { c, r, a0, a1, .. } => {
                push(FaceSnapKind::ArcCenter, *c);
                push(FaceSnapKind::Corner, [c[0] + r * a0.cos(), c[1] + r * a0.sin()]);
                push(FaceSnapKind::Corner, [c[0] + r * a1.cos(), c[1] + r * a1.sin()]);
            }
            E::Spline { pts, .. } => {
                if let (Some(f), Some(l)) = (pts.first(), pts.last()) {
                    push(FaceSnapKind::Corner, *f);
                    push(FaceSnapKind::Corner, *l);
                }
            }
        }
    }
    out
}

/// 實體上所有「落在指定平面」的平面面的吸附點（世界座標）。
///
/// 草圖畫在實體的面上時，游標要能吸到那個面（以及同一平面上其他面）的角點、邊中點、圓心與面中心，
/// 和打孔的吸附一致。法向平行（正反面都算）且平面距離在 `tol` 內的面才會被收進來。
pub fn plane_snap_points(
    mesh: &DisplayMesh,
    model: Mat4,
    plane_point: Vec3,
    plane_normal: Vec3,
    tol: f32,
) -> Vec<FaceSnapPoint> {
    let n = plane_normal.normalize_or_zero();
    if n == Vec3::ZERO {
        return Vec::new();
    }
    let mut out: Vec<FaceSnapPoint> = Vec::new();
    for face in 0..mesh.faces.len() as u32 {
        let Some(info) = inspect_face(mesh, face, model) else { continue };
        if !info.planar || info.normal.dot(n).abs() < 0.9999 || (info.center - plane_point).dot(n).abs() > tol {
            continue;
        }
        for p in face_snap_points(mesh, face, model) {
            if !out.iter().any(|q| q.kind == p.kind && (q.point - p.point).length() <= tol) {
                out.push(p);
            }
        }
    }
    out
}

/// 在畫面游標半徑內挑最佳吸附點：以螢幕距離為主，角點與中心有一點像素優勢。
pub fn nearest_face_snap(
    points: &[FaceSnapPoint],
    camera: &Camera,
    vp_w: f32,
    vp_h: f32,
    cursor: [f32; 2],
    radius_px: f32,
) -> Option<FaceSnapPoint> {
    points
        .iter()
        .filter_map(|p| {
            let s = camera.world_to_screen(p.point, vp_w, vp_h)?;
            let d = (s[0] - cursor[0]).hypot(s[1] - cursor[1]);
            (d <= radius_px).then_some((*p, d - p.kind.bonus_px()))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, _)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::{BBox, FaceRange};

    /// 10x10 的頂面（z=10）加上它的四條邊與一個圓形孔邊；另有一個不屬於它的底面邊。
    fn top_face_mesh() -> DisplayMesh {
        let positions = vec![0.0, 0.0, 10.0, 10.0, 0.0, 10.0, 10.0, 10.0, 10.0, 0.0, 10.0, 10.0];
        let normals = vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
        let indices = vec![0, 1, 2, 0, 2, 3];
        let faces = vec![FaceRange { start: 0, count: 2 }];
        let mut edges: Vec<f32> = vec![
            0.0, 0.0, 10.0, 10.0, 0.0, 10.0, //
            10.0, 0.0, 10.0, 10.0, 10.0, 10.0, //
            10.0, 10.0, 10.0, 0.0, 10.0, 10.0, //
            0.0, 10.0, 10.0, 0.0, 0.0, 10.0, //
            0.0, 0.0, 0.0, 10.0, 0.0, 0.0, // 底面的邊，不屬於頂面
        ];
        let mut edge_ranges: Vec<FaceRange> = (0..5).map(|i| FaceRange { start: i, count: 1 }).collect();
        // 頂面中央一個半徑 2 的圓（24 段），圓心 (5, 5, 10)
        let ring = |k: u32| {
            let a = k as f32 / 24.0 * std::f32::consts::TAU;
            [5.0 + 2.0 * a.cos(), 5.0 + 2.0 * a.sin(), 10.0]
        };
        edges.extend((0..24).flat_map(|k| [ring(k), ring(k + 1)]).flatten());
        edge_ranges.push(FaceRange { start: 5, count: 24 });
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

    fn count(points: &[FaceSnapPoint], kind: FaceSnapKind) -> usize {
        points.iter().filter(|p| p.kind == kind).count()
    }

    #[test]
    fn face_has_corners_midpoints_center_and_circle_center() {
        let pts = face_snap_points(&top_face_mesh(), 0, Mat4::IDENTITY);
        assert_eq!(count(&pts, FaceSnapKind::Corner), 4);
        assert_eq!(count(&pts, FaceSnapKind::Midpoint), 4);
        assert_eq!(count(&pts, FaceSnapKind::Center), 1);
        assert_eq!(count(&pts, FaceSnapKind::ArcCenter), 1);
        let has = |kind, p: Vec3| pts.iter().any(|q| q.kind == kind && (q.point - p).length() < 1e-3);
        assert!(has(FaceSnapKind::Corner, Vec3::new(10.0, 10.0, 10.0)));
        assert!(has(FaceSnapKind::Midpoint, Vec3::new(5.0, 0.0, 10.0)));
        assert!(has(FaceSnapKind::Center, Vec3::new(5.0, 5.0, 10.0)));
        assert!(has(FaceSnapKind::ArcCenter, Vec3::new(5.0, 5.0, 10.0)));
        // 底面的邊不能混進來
        assert!(!pts.iter().any(|p| p.point.z < 9.0));
    }

    fn line(id: &str, a: [f64; 2], b: [f64; 2]) -> geom::SketchEntity {
        geom::SketchEntity::Line { id: id.to_owned(), a, b }
    }

    #[test]
    fn sketch_diagonals_give_a_crossing_point_on_the_face_plane() {
        // 草圖放在 z=10 的面上，平移 (100, 50)；兩條對角線在局部 (-5,-5) 交叉
        let world = glam::DMat4::from_translation(glam::DVec3::new(100.0, 50.0, 10.0));
        let ents = vec![
            line("a", [-10.0, -10.0], [0.0, 0.0]),
            line("b", [-10.0, 0.0], [0.0, -10.0]),
        ];
        let pts = sketch_snap_points(&ents, world, Vec3::new(100.0, 50.0, 10.0), Vec3::Z, 1e-3);
        let cross: Vec<_> = pts.iter().filter(|p| p.kind == FaceSnapKind::Crossing).collect();
        assert_eq!(cross.len(), 1);
        assert!((cross[0].point - Vec3::new(95.0, 45.0, 10.0)).length() < 1e-4);
        // 端點仍可吸附
        assert!(pts.iter().any(|p| p.kind == FaceSnapKind::Corner && (p.point - Vec3::new(90.0, 40.0, 10.0)).length() < 1e-4));
    }

    #[test]
    fn sketch_points_off_the_face_plane_are_dropped() {
        let world = glam::DMat4::from_translation(glam::DVec3::new(0.0, 0.0, 30.0));
        let ents = vec![line("a", [0.0, 0.0], [10.0, 10.0]), line("b", [0.0, 10.0], [10.0, 0.0])];
        let pts = sketch_snap_points(&ents, world, Vec3::new(0.0, 0.0, 10.0), Vec3::Z, 1e-3);
        assert!(pts.is_empty());
    }

    #[test]
    fn snap_points_follow_the_model_matrix() {
        let model = Mat4::from_translation(Vec3::new(100.0, 0.0, 0.0));
        let pts = face_snap_points(&top_face_mesh(), 0, model);
        assert!(pts.iter().any(|p| p.kind == FaceSnapKind::Corner && (p.point - Vec3::new(100.0, 0.0, 10.0)).length() < 1e-3));
    }

    #[test]
    fn nearest_prefers_corner_over_midpoint_when_equally_close() {
        let cam = Camera::default();
        let pts = [
            FaceSnapPoint { kind: FaceSnapKind::Midpoint, point: Vec3::new(5.0, 0.0, 10.0) },
            FaceSnapPoint { kind: FaceSnapKind::Corner, point: Vec3::new(10.0, 0.0, 10.0) },
        ];
        let corner = cam.world_to_screen(pts[1].point, 800.0, 600.0).unwrap();
        let hit = nearest_face_snap(&pts, &cam, 800.0, 600.0, [corner[0] + 1.0, corner[1]], 14.0).unwrap();
        assert_eq!(hit.kind, FaceSnapKind::Corner);
        // 游標遠離所有點就不吸附
        assert!(nearest_face_snap(&pts, &cam, 800.0, 600.0, [corner[0] + 300.0, corner[1]], 14.0).is_none());
    }

    #[test]
    fn plane_snap_points_collects_faces_on_the_plane_only() {
        let mesh = top_face_mesh();
        let id = Mat4::IDENTITY;
        let on = plane_snap_points(&mesh, id, Vec3::new(5.0, 5.0, 10.0), Vec3::Z, 0.01);
        assert_eq!(count(&on, FaceSnapKind::Corner), 4);
        assert_eq!(count(&on, FaceSnapKind::ArcCenter), 1);
        // 反向法向也算同一個平面
        let flipped = plane_snap_points(&mesh, id, Vec3::new(5.0, 5.0, 10.0), -Vec3::Z, 0.01);
        assert_eq!(flipped.len(), on.len());
        // 平面高度不同或方向不平行就沒有點
        assert!(plane_snap_points(&mesh, id, Vec3::new(5.0, 5.0, 0.0), Vec3::Z, 0.01).is_empty());
        assert!(plane_snap_points(&mesh, id, Vec3::new(5.0, 5.0, 10.0), Vec3::X, 0.01).is_empty());
    }
}
