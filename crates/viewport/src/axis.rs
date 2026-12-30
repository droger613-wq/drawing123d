//! 互動用：找出圓柱、圓錐面的軸線，以及把點到的邊或面變成可以沿著走的路徑或表面。

use crate::subpick::edge_points;
use geom::DisplayMesh;
use geom::interact::{Round, TrackShape};
use glam::{DMat2, DVec2, DVec3, Mat4, Vec3};

/// 方向正負不影響自由度，取看起來朝上（其次朝右、朝後）的那一邊。
pub fn upward(d: Vec3) -> Vec3 {
    let d = d.normalize_or(Vec3::Z);
    let lead = [d.z, d.x, d.y].into_iter().find(|v| v.abs() > 1e-3).unwrap_or(1.0);
    if lead < 0.0 { -d } else { d }
}

/// 圓柱或圓錐面的軸線：（軸上位於面中間的點, 方向）。平面、球面與自由曲面回 `None`。
pub fn round_face(mesh: &DisplayMesh, face: u32, model: Mat4) -> Option<(Vec3, Vec3)> {
    let tris = triangles(mesh, face, model);
    let n0 = tris.first()?.1;
    let far = |f: &dyn Fn(DVec3) -> f64| tris.iter().map(|t| t.1).max_by(|a, b| f(*a).total_cmp(&f(*b)));
    let a = far(&|n| (n - n0).length())? - n0;
    if a.length() < 0.05 {
        return None;
    }
    let mut z = far(&|n| (n - n0).cross(a).length()).map(|n| (n - n0).cross(a))?;
    if z.length() < 1e-3 {
        // 只有兩種法向（切得很粗的圓柱）
        z = n0.cross(a);
    }
    let z = z.try_normalize()?;
    let slope = n0.dot(z);
    if slope.abs() > 0.98 || tris.iter().any(|(_, n)| (n.dot(z) - slope).abs() > 0.02) {
        return None;
    }
    let (x, y) = z.any_orthonormal_pair();
    let flat = |v: DVec3| DVec2::new(v.dot(x), v.dot(y));
    let c = lines_center(tris.iter().map(|(p, n)| (flat(*p), flat(*n))))?;
    let round = tris.iter().all(|(p, n)| {
        let r = flat(*p) - c;
        r.perp_dot(flat(*n).normalize_or_zero()).abs() <= 0.2 * r.length() + 1e-4
    });
    if !round {
        return None;
    }
    let along = |f: fn(f64, f64) -> f64, s: f64| tris.iter().map(|(p, _)| p.dot(z)).fold(s, f);
    let mid = (along(f64::min, f64::INFINITY) + along(f64::max, f64::NEG_INFINITY)) * 0.5;
    Some(((x * c.x + y * c.y + z * mid).as_vec3(), z.as_vec3()))
}

/// 沿著一條邊走。
pub fn edge_shape(mesh: &DisplayMesh, edge: u32, model: Mat4) -> Option<TrackShape> {
    let points = edge_points(mesh, edge, model);
    (points.len() > 1).then(|| TrackShape::Path(points.iter().map(|p| p.as_dvec3().to_array()).collect()))
}

/// 貼著一片面走；圓柱與圓錐附上軸線。
pub fn face_shape(mesh: &DisplayMesh, face: u32, model: Mat4) -> Option<TrackShape> {
    let triangles = corners(mesh, face, model);
    if triangles.is_empty() {
        return None;
    }
    let line = round_face(mesh, face, model).map(|(c, z)| (c.as_dvec3(), z.as_dvec3().normalize_or(DVec3::Z)));
    let round = line.filter(|(_, z)| self::triangles(mesh, face, model).iter().all(|(_, n)| n.dot(*z).abs() < 0.02));
    let round = round.map(|(c, z)| {
        let half = triangles.iter().flatten().map(|p| (*p - c).dot(z).abs()).fold(0.0, f64::max);
        Round { center: c.to_array(), half }
    });
    Some(TrackShape::Surface {
        triangles: triangles.iter().map(|t| t.map(|p| p.to_array())).collect(),
        axis: line.map(|(_, z)| z.to_array()),
        round,
    })
}

/// 面上每個三角形的（中心, 法向）。
fn triangles(mesh: &DisplayMesh, face: u32, model: Mat4) -> Vec<(DVec3, DVec3)> {
    corners(mesh, face, model)
        .into_iter()
        .filter_map(|[a, b, c]| Some(((a + b + c) / 3.0, (b - a).cross(c - a).try_normalize()?)))
        .collect()
}

/// 面上每個三角形的三個角，世界座標。
pub(crate) fn corners(mesh: &DisplayMesh, face: u32, model: Mat4) -> Vec<[DVec3; 3]> {
    let Some(range) = mesh.faces.get(face as usize) else { return Vec::new() };
    let point = |i: &u32| {
        let p = mesh.positions.get(*i as usize * 3..*i as usize * 3 + 3)?;
        Some(model.transform_point3(Vec3::new(p[0], p[1], p[2])).as_dvec3())
    };
    let (from, to) = (range.start as usize * 3, (range.start + range.count) as usize * 3);
    mesh.indices
        .get(from..to.min(mesh.indices.len()))
        .unwrap_or(&[])
        .chunks_exact(3)
        .filter_map(|t| Some([point(&t[0])?, point(&t[1])?, point(&t[2])?]))
        .collect()
}

/// 離所有直線（點＋方向）最近的點。
fn lines_center(lines: impl Iterator<Item = (DVec2, DVec2)>) -> Option<DVec2> {
    let (mut m, mut b) = (DMat2::ZERO, DVec2::ZERO);
    for (p, n) in lines {
        let n = n.try_normalize()?;
        let k = DMat2::IDENTITY - DMat2::from_cols(n * n.x, n * n.y);
        m += k;
        b += k * p;
    }
    (m.determinant().abs() > 1e-9).then(|| m.inverse() * b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::{BBox, FaceRange};

    /// 側面由 `n` 片組成的圓柱或圓錐（`top` 為上方半徑），只取 `arc` 弧度。
    fn side(n: usize, bottom: f32, top: f32, arc: f32) -> DisplayMesh {
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for i in 0..=n {
            let a = arc * i as f32 / n as f32;
            for (r, z) in [(bottom, 0.0), (top, 20.0)] {
                positions.extend([r * a.cos(), r * a.sin(), z]);
            }
        }
        for i in 0..n as u32 {
            let k = i * 2;
            indices.extend([k, k + 2, k + 1, k + 1, k + 2, k + 3]);
        }
        let faces = vec![FaceRange { start: 0, count: n as u32 * 2 }];
        DisplayMesh {
            normals: vec![0.0; positions.len()],
            positions,
            uv: Vec::new(),
            indices,
            faces,
            edges: Vec::new(),
            edge_ranges: Vec::new(),
            volume: 0.0,
            bbox: BBox { min: [0.0; 3], max: [1.0; 3] },
        }
    }

    #[test]
    fn finds_the_axis_of_cylinders_and_cones() {
        let model = Mat4::from_translation(Vec3::new(30.0, 0.0, 5.0)) * Mat4::from_rotation_x(0.6);
        for mesh in [side(24, 8.0, 8.0, std::f32::consts::TAU), side(6, 8.0, 8.0, 1.0), side(24, 8.0, 3.0, std::f32::consts::TAU)] {
            let (c, z) = round_face(&mesh, 0, model).unwrap();
            let want = model.transform_vector3(Vec3::Z);
            assert!(z.dot(want).abs() > 0.9999, "{z:?}");
            let off = c - model.transform_point3(Vec3::ZERO);
            assert!(off.cross(want).length() < 0.05, "{c:?}");
        }
    }

    #[test]
    fn flat_faces_have_no_axis() {
        assert!(round_face(&side(1, 8.0, 8.0, 0.3), 0, Mat4::IDENTITY).is_none());
    }

    #[test]
    fn only_cylinders_are_round_and_flat_faces_have_no_axis_line() {
        let shape = |bottom, top, arc| face_shape(&side(24, bottom, top, arc), 0, Mat4::IDENTITY).unwrap();
        let TrackShape::Surface { triangles, axis, round } = shape(8.0, 8.0, std::f32::consts::TAU) else { panic!() };
        assert_eq!((triangles.len(), axis.is_some()), (48, true));
        assert!((round.unwrap().half - 10.0).abs() < 1e-3);
        let TrackShape::Surface { axis, round, .. } = shape(8.0, 3.0, std::f32::consts::TAU) else { panic!() };
        assert!(axis.is_some() && round.is_none());
    }

    #[test]
    fn axis_points_up() {
        assert_eq!(upward(Vec3::NEG_Z), Vec3::Z);
        assert_eq!(upward(Vec3::NEG_X), Vec3::X);
    }
}
