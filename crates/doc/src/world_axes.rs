//! 自由曲面／掃描網格的智慧縮放改照世界 XYZ 量。
//!
//! 這類物體的局部軸只是建立當時的方向，轉過之後對使用者沒有意義（基本形體
//! 不同：方塊的長寬高就是局部軸）。旋轉後再沿世界軸做非等比縮放會產生切變，
//! 位置／旋轉／縮放存不下，所以確認時先把目前方向併進幾何，再套倍率。

use crate::holes::{transform_hole, transform_shared_hole};
use crate::{Doc, SceneNode};
use geom::anim::AnimTarget;
use geom::Vec3;
use glam::{DMat4, DQuat, DVec3};

fn rotation(q: geom::Quat) -> DQuat {
    DQuat::from_xyzw(q[0], q[1], q[2], q[3]).normalize()
}

impl Doc {
    /// 智慧縮放是否該照世界 XYZ 量：含自由曲面或網格、而且轉過的單一實體。
    /// 沒轉過的兩種軸向相同，不必改幾何。動畫控制中的物體回 `false`：
    /// 段落存的是目前的局部姿態，改了幾何方向動畫會跑掉。
    pub fn scales_on_world_axes(&self, id: &str) -> bool {
        let Some(SceneNode::Solid(s)) = self.get(id) else {
            return false;
        };
        let q = rotation(s.t.q);
        if q.x.hypot(q.y).hypot(q.z) < 1e-9 || !(s.geom.has_nurbs() || s.geom.has_mesh()) {
            return false;
        }
        // 非等比縮放過的物體若帶孔，併入後孔的直徑無法保持原樣
        let stretched = s.t.s.iter().any(|v| (v.abs() - 1.0).abs() > 1e-9);
        if stretched && !(s.holes.is_empty() && s.shared_holes.is_empty()) {
            return false;
        }
        let me = AnimTarget::node(id);
        // 節點的方向也是相對物體旋轉存的
        if self.interact.node_for(&me).is_some() {
            return false;
        }
        !self.anim_clips.iter().any(|c| {
            c.start_pose(&me).is_some() || c.actions.iter().any(|a| a.all_targets().contains(&me))
        })
    }

    /// 沿世界軸以物體原點為基準套用 `x' = factor * x + offset`；
    /// 不適用時（見 `scales_on_world_axes`）回錯且不改文件。
    pub fn resize_world(&mut self, id: &str, factor: Vec3, offset: Vec3) -> Result<(), String> {
        if !self.scales_on_world_axes(id) {
            return Err("這個物體不能沿世界軸修改尺寸".into());
        }
        let Some(SceneNode::Solid(s)) = self.get_mut(id) else {
            return Err("找不到要修改尺寸的物體".into());
        };
        // 鏡射留在擺放的縮放裡，併進幾何的矩陣保持正行列式，面的朝向才不會翻
        let mirror = if s.t.s.iter().product::<f64>() < 0.0 { -1.0 } else { 1.0 };
        let keep = DVec3::new(mirror, 1.0, 1.0);
        let m = DMat4::from_scale(keep)
            * DMat4::from_quat(rotation(s.t.q))
            * DMat4::from_scale(DVec3::from_array(s.t.s));
        s.geom = geom::reorient::reoriented(&s.geom, &m.to_cols_array())?;
        s.holes.iter_mut().for_each(|h| *h = transform_hole(h, m));
        s.shared_holes.iter_mut().for_each(|h| *h = transform_shared_hole(h, m));
        s.t.q = [0.0, 0.0, 0.0, 1.0];
        s.t.s = keep.to_array();
        self.resize(id, factor, offset);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DEFAULT_COLOR, SolidNode, t_to_mat};
    use geom::anim::{AnimClip, StartPose};
    use geom::nurbs::NurbsSurfaceData;
    use geom::{Geom, PrimKind, Transform};

    fn surface() -> Geom {
        Geom::nurbs(
            NurbsSurfaceData {
                split: false,
                degree_u: 1,
                degree_v: 1,
                knots_u: vec![0.0, 0.0, 1.0, 1.0],
                knots_v: vec![0.0, 0.0, 1.0, 1.0],
                count_u: 2,
                count_v: 2,
                points: vec![[0.0, 0.0, 0.0], [0.0, 20.0, 3.0], [50.0, 0.0, 1.0], [50.0, 20.0, 9.0]],
                weights: vec![1.0; 4],
            },
            false,
        )
    }

    fn doc_with(geom: Geom, s: Vec3) -> Doc {
        let q = DQuat::from_euler(glam::EulerRot::XYZ, 0.7, -0.4, 1.1);
        let solid = SolidNode {
            build: None,
            mark: Default::default(),
            id: "a".into(),
            name: "a".into(),
            auto: None,
            t: Transform { p: [10.0, 20.0, 30.0], q: q.to_array(), s },
            geom,
            color: DEFAULT_COLOR.into(),
            mat: None,
            paints: Vec::new(),
            hidden: false,
            holes: Vec::new(),
            shared_holes: Vec::new(),
            skin: None,
            props: Vec::new(),
        };
        Doc { nodes: vec![SceneNode::Solid(solid)], ..Doc::default() }
    }

    fn world_points(d: &Doc) -> Vec<DVec3> {
        let Some(SceneNode::Solid(s)) = d.get("a") else { panic!() };
        let Geom::Nurbs { surface, .. } = &s.geom else { panic!() };
        let m = t_to_mat(&s.t);
        surface.points.iter().map(|p| m.transform_point3(DVec3::from_array(*p))).collect()
    }

    #[test]
    fn rotated_surface_stretches_along_world_axes() {
        // 一般、拉伸過、鏡射過的都要沿世界 X 拉長，Y／Z 完全不動
        for s in [[1.0; 3], [1.0, 2.0, 0.5], [-1.0, 1.0, 1.0]] {
            let mut d = doc_with(surface(), s);
            assert!(d.scales_on_world_axes("a"));
            let before = world_points(&d);
            d.resize_world("a", [2.0, 1.0, 1.0], [5.0, 0.0, 0.0]).unwrap();
            for (a, b) in before.iter().zip(world_points(&d)) {
                let want = DVec3::new(10.0 + 2.0 * (a.x - 10.0) + 5.0, a.y, a.z);
                assert!((b - want).length() < 1e-9, "縮放 {s:?}：{b:?} 應為 {want:?}");
            }
            // 之後軸向已對齊，走原本的縮放就好
            assert!(!d.scales_on_world_axes("a"));
        }
    }

    #[test]
    fn primitives_and_animated_objects_keep_their_own_axes() {
        let prim = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        let mut d = doc_with(prim, [1.0; 3]);
        assert!(!d.scales_on_world_axes("a"));
        assert!(d.resize_world("a", [2.0, 1.0, 1.0], [0.0; 3]).is_err());

        let mut d = doc_with(surface(), [1.0; 3]);
        d.anim_clips.push(AnimClip {
            id: "c".into(),
            name: "c".into(),
            actions: Vec::new(),
            start_poses: vec![StartPose { target: AnimTarget::node("a"), local: DMat4::IDENTITY.to_cols_array() }],
            play: Default::default(),
        });
        assert!(!d.scales_on_world_axes("a"));
    }
}
