//! 會動的物件用的碰撞形狀。引擎需要凸形才有體積、接觸才穩：
//! 本來就凸的（方塊、球、圓柱）直接用外形，凹的才拆成多塊凸形。
//! 拆解一個要約 0.5 秒，拆完每步也慢得多。

use crate::{MeshShape, ShapeMode};
use glam::DVec3;
use rapier3d_f64::geometry::SharedShape;

/// 外形填滿凹處後體積多不到這個比例，就當作本來就是凸的。
const CONVEX_TOLERANCE: f64 = 1e-3;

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
    (filled > 0.0 && (filled - real).abs() <= filled * CONVEX_TOLERANCE).then_some(hull)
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
    use super::super::MM;
    use super::super::tests::cube;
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
