//! 會動的物件用的碰撞形狀。引擎需要凸形才有體積、接觸才穩：
//! 本來就凸的（方塊、球、圓柱）直接用外形，凹的才拆成多塊凸形。
//! 球和圓柱改用真正的圓球與圓柱，不然會卡在網格的小平面上滾不動。
//! 拆解一個要約 0.5 秒，拆完每步也慢得多。

use crate::{MeshShape, ShapeMode};
use glam::{DMat3, DVec3};
use rapier3d_f64::geometry::SharedShape;
use rapier3d_f64::math::{Pose, Rotation, Vector};

/// 外形填滿凹處後體積多不到這個比例，就當作本來就是凸的。
const CONVEX_TOLERANCE: f64 = 1e-3;
/// 每個頂點到球心的距離都差不到這個比例，才可能是球。
const BALL_TOLERANCE: f64 = 2e-3;
/// 網格體積至少佔圓球這麼多；方塊的頂點也都離中心一樣遠，但只佔 37%。
const BALL_FILL: f64 = 0.85;
/// 圓柱兩端的頂點高度差不到這個比例。
const END_TOLERANCE: f64 = 1e-3;
/// 網格體積至少佔圓柱這麼多；約 21 邊以上才算圓的，六角、十二角柱維持原樣。
const CYLINDER_FILL: f64 = 0.985;

/// 已經建好的形狀；外形與縮放相同的物件共用一份。
#[derive(Default)]
pub(super) struct Shapes(Vec<(MeshShape, DVec3, SharedShape)>);

impl Shapes {
    /// `scale` 含 mm 換 m。
    pub(super) fn get(&mut self, mesh: &MeshShape, scale: DVec3) -> Result<SharedShape, String> {
        let same = |m: &MeshShape| m.mode == mesh.mode && m.indices == mesh.indices && m.positions == mesh.positions;
        if let Some((.., made)) = self.0.iter().find(|(m, s, _)| *s == scale && same(m)) {
            return Ok(made.clone());
        }
        let whole = if mesh.mode == ShapeMode::Convex { convex_as_is(mesh, scale) } else { None };
        let made = match whole {
            Some(s) => s,
            None => mesh.shape(scale)?,
        };
        self.0.push((mesh.clone(), scale, made.clone()));
        Ok(made)
    }
}

fn convex_as_is(mesh: &MeshShape, scale: DVec3) -> Option<SharedShape> {
    let hull = mesh.clone().with_mode(ShapeMode::Hull).shape(scale).ok()?;
    let filled = hull.mass_properties(1.0).mass();
    let real = volume(mesh) * (scale.x * scale.y * scale.z).abs();
    if filled <= 0.0 || (filled - real).abs() > filled * CONVEX_TOLERANCE {
        return None;
    }
    let round = ball(mesh, scale, filled).or_else(|| cylinder(mesh, scale, &hull, filled));
    Some(round.unwrap_or(hull))
}

/// 頂點都在兩端的圓周上才算圓柱。
fn cylinder(mesh: &MeshShape, scale: DVec3, hull: &SharedShape, filled: f64) -> Option<SharedShape> {
    let points: Vec<DVec3> = mesh.positions.iter().map(|p| DVec3::from_array(*p) * scale).collect();
    let com = hull.mass_properties(1.0).local_com;
    let center = DVec3::new(com.x, com.y, com.z);
    let axis = mesh.indices.iter().find_map(|t| {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let n = (b - a).cross(c - a).try_normalize()?;
        let half = (a - center).dot(n).abs();
        // 端面的法線才會讓每一點都剛好在兩端
        points.iter().all(|p| ((*p - center).dot(n).abs() - half).abs() <= half * END_TOLERANCE).then_some((n, half))
    });
    let (axis, half) = axis?;
    let out = |p: &DVec3| (*p - center).reject_from_normalized(axis).length();
    let radius = points.iter().map(out).fold(0.0, f64::max);
    let whole = std::f64::consts::PI * radius * radius * half * 2.0;
    if half <= 0.0 || !points.iter().all(|p| out(p) >= radius * (1.0 - BALL_TOLERANCE)) || filled < whole * CYLINDER_FILL {
        return None;
    }
    let turn = Rotation::from_rotation_arc(Vector::Y, Vector::new(axis.x, axis.y, axis.z));
    let at = Pose::from_parts(Vector::new(center.x, center.y, center.z), turn);
    Some(SharedShape::compound(vec![(at, SharedShape::cylinder(half, radius))]))
}

fn ball(mesh: &MeshShape, scale: DVec3, filled: f64) -> Option<SharedShape> {
    let points: Vec<DVec3> = mesh.positions.iter().map(|p| DVec3::from_array(*p) * scale).collect();
    let n = points.len() as f64;
    let mean = points.iter().sum::<DVec3>() / n;
    // 最小平方找球心：2·Σqqᵀ·c = Σ|q|²q，q 是相對平均點的位置
    let outer = |q: DVec3| DMat3::from_cols(q * q.x, q * q.y, q * q.z);
    let (mut a, mut b) = (DMat3::ZERO, DVec3::ZERO);
    for q in points.iter().map(|p| *p - mean) {
        a += outer(q) * 2.0;
        b += q * q.length_squared();
    }
    let center = mean + a.inverse() * b;
    let radius = points.iter().map(|p| p.distance(center)).sum::<f64>() / n;
    let round = |p: &DVec3| (p.distance(center) - radius).abs() <= radius * BALL_TOLERANCE;
    let whole = 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3);
    if !center.is_finite() || !points.iter().all(round) || filled < whole * BALL_FILL {
        return None;
    }
    let at = Pose::from_translation(Vector::new(center.x, center.y, center.z));
    Some(SharedShape::compound(vec![(at, SharedShape::ball(radius))]))
}

/// 封閉網格的體積；沒封閉的算出來會對不上外形，自然走拆解。
fn volume(mesh: &MeshShape) -> f64 {
    let at = |i: u32| DVec3::from_array(mesh.positions[i as usize]);
    let Some(o) = mesh.positions.first().map(|p| DVec3::from_array(*p)) else {
        return 0.0;
    };
    let six = |t: &[u32; 3]| (at(t[0]) - o).dot((at(t[1]) - o).cross(at(t[2]) - o));
    (mesh.indices.iter().map(six).sum::<f64>() / 6.0).abs()
}

#[cfg(test)]
mod tests {
    use super::super::rolling::tests::prism;
    use super::super::tests::cube;
    use super::super::{Live, MM, PhysBody, PhysBodyKind, PhysSettings};
    use super::*;

    /// 兩個方塊疊成的 L 形（各自封閉）。
    fn l_shape() -> MeshShape {
        let mut out = cube(100.0);
        let n = out.positions.len() as u32;
        let more = cube(100.0);
        out.positions.extend(more.positions.iter().map(|p| [p[0] + 100.0, p[1], p[2]]));
        out.indices.extend(more.indices.iter().map(|t| t.map(|i| i + n)));
        let more = cube(100.0);
        out.positions.extend(more.positions.iter().map(|p| [p[0], p[1], p[2] + 100.0]));
        out.indices.extend(more.indices.iter().map(|t| t.map(|i| i + 2 * n)));
        out
    }

    #[test]
    fn only_hollow_shapes_are_split() {
        let mut shapes = Shapes::default();
        let scale = DVec3::new(1.0, 2.0, 0.5) * MM;
        let whole = shapes.get(&cube(100.0).with_mode(ShapeMode::Convex), scale).unwrap();
        assert!(whole.as_convex_polyhedron().is_some());
        let split = shapes.get(&l_shape().with_mode(ShapeMode::Convex), scale).unwrap();
        assert!(split.as_compound().is_some());
    }

    /// 底部在原點的球網格。
    fn globe(r: f64) -> MeshShape {
        let (rows, cols) = (24_u32, 48_u32);
        let mut positions = Vec::new();
        for i in 0..=rows {
            for j in 0..cols {
                let (u, v) = (i as f64 / rows as f64, j as f64 / cols as f64);
                let ((s, c), (sv, cv)) = ((u * std::f64::consts::PI).sin_cos(), (v * std::f64::consts::TAU).sin_cos());
                positions.push([r * s * cv, r * s * sv, r - r * c]);
            }
        }
        let mut indices = Vec::new();
        for i in 0..rows {
            for j in 0..cols {
                let (a, b) = (i * cols + j, i * cols + (j + 1) % cols);
                indices.extend([[a, b, b + cols], [a, b + cols, a + cols]]);
            }
        }
        MeshShape { positions, indices, mode: ShapeMode::Mesh }
    }

    #[test]
    fn a_ball_rolls_straight_and_stops() {
        let mut b = PhysBody::new(globe(10.0), glam::DMat4::IDENTITY.to_cols_array(), PhysBodyKind::Dynamic);
        b.density = Some(1000.0);
        b.linvel = [60.0, 0.0, 0.0];
        let settings = PhysSettings { ground_height_mm: Some(0.0), ..Default::default() };
        let mut l = Live::new(vec![b], &[], &settings).unwrap();
        (0..60).for_each(|_| drop(l.advance(1.0 / 60.0)));
        let c = glam::DMat4::from_cols_array(&l.world(0)).transform_point3(DVec3::new(0.0, 0.0, 10.0));
        // 由滑轉滾後速度剩 5/7，再被滾動阻力停下來
        assert!((c.x - 27.0).abs() < 4.0 && c.y.abs() < 1.0 && (c.z - 10.0).abs() < 0.5, "{c}");
    }

    #[test]
    fn a_stretched_ball_stays_a_solid() {
        let mesh = globe(10.0).with_mode(ShapeMode::Convex);
        let s = Shapes::default().get(&mesh, DVec3::new(1.0, 1.5, 1.0) * MM).unwrap();
        assert!(s.as_convex_polyhedron().is_some());
        let s = Shapes::default().get(&mesh, DVec3::splat(MM)).unwrap();
        assert!(s.as_compound().is_some_and(|c| c.shapes()[0].1.as_ball().is_some()));
    }

    #[test]
    fn only_round_prisms_become_cylinders() {
        let mut shapes = Shapes::default();
        let one = |s: SharedShape| s.as_compound().map(|c| c.shapes()[0].1.as_cylinder().map(|c| (c.radius, c.half_height)));
        for (sides, scale, round) in [(62, DVec3::ONE, true), (62, DVec3::new(1.0, 1.2, 1.0), false), (12, DVec3::ONE, false)] {
            for h in [2.0, 20.0, 900.0] {
                let mesh = prism(sides, 12.0, h).with_mode(ShapeMode::Convex);
                let found = one(shapes.get(&mesh, scale).unwrap()).flatten();
                assert_eq!(found.is_some(), round, "{sides} 邊、高 {h}：{found:?}");
                assert!(found.is_none_or(|(r, half)| (r - 12.0).abs() < 0.01 && (half - h / 2.0).abs() < 0.01), "{found:?}");
            }
        }
    }

    #[test]
    fn equal_shapes_are_shared() {
        let mut shapes = Shapes::default();
        let one = DVec3::splat(MM);
        let mesh = cube(100.0).with_mode(ShapeMode::Convex);
        shapes.get(&mesh, one).unwrap();
        shapes.get(&mesh, one).unwrap();
        assert_eq!(shapes.0.len(), 1);
        shapes.get(&mesh, one * 2.0).unwrap();
        assert_eq!(shapes.0.len(), 2);
    }
}
