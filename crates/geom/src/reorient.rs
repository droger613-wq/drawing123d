//! 把一個仿射矩陣併進幾何本身，讓物體的擺放可以回到「沒有旋轉」的姿態。
//! 矩陣一律欄主序（同 `glam::DMat4::to_cols_array`）、行列式須為正。

use crate::{BoolOp, Geom, Operand, Vec3, decode_mesh_b64, encode_mesh_b64, hash_text};

type M4 = [f64; 16];

fn point(m: &M4, p: Vec3) -> Vec3 {
    std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
}

fn mul(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|i| {
        let (c, r) = (i / 4, i % 4);
        (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum()
    })
}

/// 回傳等同於「先是 `geom`、再套 `m`」的幾何。
///
/// 自由曲面改控制點、網格改頂點，種類不變，原本的編輯工具照樣能用；
/// 布林把矩陣乘進各運算元；其餘特徵（圓角、薄殼…）引用底層的面／邊編號，
/// 不能改動內部，整棵包成單一運算元的聯集，核心建完形體後再套矩陣。
pub fn reoriented(geom: &Geom, m: &M4) -> Result<Geom, String> {
    Ok(match geom {
        Geom::Nurbs { surface, capped, .. } => {
            let mut s = surface.clone();
            s.points.iter_mut().for_each(|p| *p = point(m, *p));
            Geom::nurbs(s, *capped)
        }
        Geom::Mesh { data, name, uv, .. } => {
            let mut mesh = decode_mesh_b64(data)?;
            for p in mesh.positions.chunks_exact_mut(3) {
                let q = point(m, [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
                p.copy_from_slice(&q.map(|v| v as f32));
            }
            let data = encode_mesh_b64(&mesh);
            Geom::Mesh { hash: hash_text(&data), data, name: name.clone(), uv: uv.clone() }
        }
        Geom::Bool { op, groups } => Geom::Bool {
            op: *op,
            groups: groups
                .iter()
                .map(|g| g.iter().map(|o| Operand { geom: o.geom.clone(), m: mul(m, &o.m) }).collect())
                .collect(),
        },
        other => Geom::Bool {
            op: BoolOp::Union,
            groups: vec![vec![Operand { geom: other.clone(), m: *m }]],
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PrimKind, WeldedMesh, nurbs::NurbsSurfaceData};

    /// 繞 Z 轉 90 度：(x, y, z) → (-y, x, z)。
    const TURN: M4 = [0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

    #[test]
    fn freeform_and_mesh_keep_their_kind() {
        let surface = NurbsSurfaceData {
            split: false,
            degree_u: 1,
            degree_v: 1,
            knots_u: vec![0.0, 0.0, 1.0, 1.0],
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            count_u: 2,
            count_v: 2,
            points: vec![[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [5.0, 0.0, 0.0], [5.0, 2.0, 1.0]],
            weights: vec![1.0; 4],
        };
        let before = Geom::nurbs(surface, false);
        let after = reoriented(&before, &TURN).unwrap();
        assert_ne!(crate::geom_key(&before), crate::geom_key(&after), "網格快取鍵要跟著換");
        let Geom::Nurbs { surface, capped: false, .. } = after else { panic!("要維持自由曲面") };
        assert_eq!(surface.points[3], [-2.0, 5.0, 1.0]);

        let data = encode_mesh_b64(&WeldedMesh { positions: vec![1.0, 2.0, 3.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0], indices: vec![0, 1, 2] });
        let mesh = Geom::Mesh { hash: hash_text(&data), data, name: Some("scan".into()), uv: Some("AAAA".into()) };
        let Geom::Mesh { data, name, uv, .. } = reoriented(&mesh, &TURN).unwrap() else { panic!("要維持網格") };
        let out = decode_mesh_b64(&data).unwrap();
        assert_eq!(out.positions[..3], [-2.0, 1.0, 3.0]);
        assert_eq!(out.indices, [0, 1, 2]);
        assert_eq!((name.as_deref(), uv.as_deref()), (Some("scan"), Some("AAAA")));
    }

    #[test]
    fn display_mesh_follows_the_same_matrix() {
        let welded = WeldedMesh { positions: vec![0.0, 0.0, 0.0, 4.0, 0.0, 0.0, 0.0, 2.0, 0.0], indices: vec![0, 1, 2] };
        let mesh = crate::stl::mesh_display_data(&welded, 35.0);
        let turned = mesh.transformed(&TURN);
        assert_eq!((turned.bbox.min, turned.bbox.max), ([-2.0, 0.0, 0.0], [0.0, 4.0, 0.0]));
        assert_eq!(turned.normals[..3], [0.0, 0.0, 1.0]);
        assert_eq!((&turned.indices, &turned.faces), (&mesh.indices, &mesh.faces));
    }

    #[test]
    fn features_are_wrapped_and_booleans_move_their_operands() {
        let base = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        let fillet = Geom::Fillet { native_ids: false, base: Box::new(base), edges: vec![1], r: 1.0 };
        let wrapped = reoriented(&fillet, &TURN).unwrap();
        let Geom::Bool { op: BoolOp::Union, groups } = &wrapped else { panic!() };
        assert_eq!((&groups[0][0].geom, groups[0][0].m), (&fillet, TURN));
        // 再轉一次只更新矩陣，不會越包越深
        let Geom::Bool { groups, .. } = reoriented(&wrapped, &TURN).unwrap() else { panic!() };
        assert_eq!(groups[0][0].geom, fillet);
        assert_eq!(point(&groups[0][0].m, [1.0, 2.0, 3.0]), [-1.0, -2.0, 3.0]);
    }
}
