//! 把建好的物理場景轉成純資料，給匯出的 HTML 重建同一個場景（`tools/glb-viewer/src/physics.js`）。
//! 凹的物件在這裡先拆好，瀏覽器不必再算。單位同引擎：公尺、公斤、弧度；起始位置例外，用 mm 的世界矩陣。

use super::{Live, MM, PhysBody, PhysBodyKind, body_density};
use crate::ShapeMode;
use rapier3d_f64::dynamics::{ImpulseJoint, JointAxesMask, JointAxis};
use rapier3d_f64::geometry::SharedShape;
use rapier3d_f64::math::{Pose, Vector};

/// 引擎用這麼大的力表示沒有上限；單精度也放不下。
const NO_LIMIT: f64 = 1e30;

/// 碰撞形狀的一塊，物件自己的座標（已含縮放）。
#[derive(Clone, Debug, PartialEq)]
pub enum ShapePart {
    Ball { at: [f64; 3], radius: f64 },
    /// 圓柱原本沿 Y，再照四元數 `turn` 轉。
    /// `radius`、`half` 不含倒角 `border`。
    Cylinder { at: [f64; 3], turn: [f64; 4], radius: f64, half: f64, border: f64 },
    /// 包住這些點的凸形。
    Solid { points: Vec<[f64; 3]> },
    /// 三角網格，只有固定物件會用。
    Surface { points: Vec<[f64; 3]>, triangles: Vec<[u32; 3]> },
}

#[derive(Clone, Debug)]
pub struct ViewerBody {
    pub start: [f64; 16],
    pub kind: PhysBodyKind,
    pub density: f64,
    pub friction: f64,
    pub restitution: f64,
    /// 單位長度的反彈方向。
    pub bounce: Option<[f64; 3]>,
    pub bounce_speed: f64,
    pub linvel: [f64; 3],
    pub angvel: [f64; 3],
    /// 固定時用的形狀；一開始就會動的沒有。
    pub still: Option<usize>,
    /// 會動時用的形狀；永遠不會動的，或做不出來的沒有。
    pub solid: Option<usize>,
}

/// 錨點（xyz）與方向（四元數 xyzw），物件自己的座標；X 是關節的軸。
pub type JointFrame = [f64; 7];

#[derive(Clone, Debug)]
pub struct ViewerJoint {
    pub hinge: bool,
    pub a: usize,
    /// 沒有就是接在世界上。
    pub b: Option<usize>,
    pub frames: [JointFrame; 2],
    pub limits: Option<[f64; 2]>,
    pub motor: Option<ViewerMotor>,
    pub contacts: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ViewerMotor {
    pub position: f64,
    pub velocity: f64,
    pub stiffness: f64,
    pub damping: f64,
    pub max_force: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct ViewerScene {
    /// 相同的形狀只有一份。
    pub shapes: Vec<Vec<ShapePart>>,
    pub bodies: Vec<ViewerBody>,
    pub joints: Vec<ViewerJoint>,
}

impl Live {
    /// `may_move` 是途中可能會動的物件；其他固定物件只給網格。
    pub fn viewer_scene(&mut self, may_move: &[bool]) -> ViewerScene {
        let mut used = Vec::new();
        let bodies = (0..self.len()).map(|i| self.viewer_body(i, may_move[i], &mut used)).collect();
        let joints = self.scene.world.impulse_joints.iter().filter_map(|(_, j)| self.viewer_joint(j)).collect();
        let shapes = used.iter().map(|s| parts(s)).collect();
        ViewerScene { shapes, bodies, joints }
    }

    fn viewer_body(&mut self, i: usize, may_move: bool, used: &mut Vec<SharedShape>) -> ViewerBody {
        let b = self.bodies[i].clone();
        let scale = self.scene.scales[i];
        let fixed = b.kind == PhysBodyKind::Fixed;
        let mut shape = |mode: ShapeMode| {
            let mode = if b.shape.mode == ShapeMode::Mesh { mode } else { b.shape.mode };
            let made = self.scene.world.shapes.get(&b.shape.clone().with_mode(mode), scale * MM).ok()?;
            // 相同的物件拿到的是同一份
            let same = used.iter().position(|s| std::ptr::eq(address(s), address(&made)));
            Some(same.unwrap_or_else(|| {
                used.push(made);
                used.len() - 1
            }))
        };
        let still = if fixed { shape(ShapeMode::Mesh) } else { None };
        let fit = self.scene.wheels[i].as_ref().map(|f| (f.shape.clone(), f.density));
        let solid = if !fixed || may_move {
            match &fit {
                Some((made, _)) => {
                    used.push(made.clone());
                    Some(used.len() - 1)
                }
                None => shape(ShapeMode::Convex),
            }
        } else {
            None
        };
        let wheel = fit.map_or(1.0, |(_, d)| d);
        let moving = PhysBody { kind: PhysBodyKind::Dynamic, ..b.clone() };
        ViewerBody {
            start: b.world,
            kind: b.kind,
            density: body_density(i, &moving, scale).unwrap_or(0.0) * wheel,
            friction: b.friction.max(0.0),
            restitution: b.restitution.clamp(0.0, 1.0),
            bounce: b.bounce_dir.and_then(unit),
            bounce_speed: b.bounce_speed,
            linvel: b.linvel,
            angvel: b.angvel,
            still,
            solid,
        }
    }

    fn viewer_joint(&self, j: &ImpulseJoint) -> Option<ViewerJoint> {
        let body = |h| self.scene.handles.iter().position(|x| *x == h);
        let hinge = j.data.locked_axes.contains(JointAxesMask::LIN_X);
        let axis = if hinge { JointAxis::AngX } else { JointAxis::LinX };
        Some(ViewerJoint {
            hinge,
            a: body(j.body1())?,
            b: body(j.body2()),
            frames: [frame(&j.data.local_frame1), frame(&j.data.local_frame2)],
            limits: j.data.limits(axis).map(|l| [l.min, l.max]),
            motor: j.data.motor(axis).map(|m| ViewerMotor {
                position: m.target_pos,
                velocity: m.target_vel,
                stiffness: m.stiffness,
                damping: m.damping,
                max_force: (m.max_force < NO_LIMIT).then_some(m.max_force),
            }),
            contacts: j.data.contacts_enabled,
        })
    }
}

fn address(s: &SharedShape) -> *const u8 {
    std::sync::Arc::as_ptr(&s.0).cast()
}

fn unit(d: [f64; 3]) -> Option<[f64; 3]> {
    let len = d.iter().map(|x| x * x).sum::<f64>().sqrt();
    (len.is_finite() && len > 1e-12).then(|| d.map(|x| x / len))
}

fn xyz(v: Vector) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn frame(p: &Pose) -> JointFrame {
    let (t, q) = (p.translation, p.rotation);
    [t.x, t.y, t.z, q.x, q.y, q.z, q.w]
}

fn parts(shape: &SharedShape) -> Vec<ShapePart> {
    match shape.as_compound() {
        Some(c) => c.shapes().iter().filter_map(|(at, s)| part(at, s)).collect(),
        None => part(&Pose::IDENTITY, shape).into_iter().collect(),
    }
}

fn part(at: &Pose, shape: &SharedShape) -> Option<ShapePart> {
    let points = |list: &[Vector]| list.iter().map(|p| xyz(*at * *p)).collect();
    if let Some(b) = shape.as_ball() {
        return Some(ShapePart::Ball { at: xyz(at.translation), radius: b.radius });
    }
    let round = shape.as_round_cylinder().map(|r| (&r.inner_shape, r.border_radius));
    if let Some((c, border)) = round.or_else(|| shape.as_cylinder().map(|c| (c, 0.0))) {
        let q = at.rotation;
        return Some(ShapePart::Cylinder { at: xyz(at.translation), turn: [q.x, q.y, q.z, q.w], radius: c.radius, half: c.half_height, border });
    }
    if let Some(s) = shape.as_convex_polyhedron() {
        return Some(ShapePart::Solid { points: points(s.points()) });
    }
    let mesh = shape.as_trimesh()?;
    Some(ShapePart::Surface { points: points(mesh.vertices()), triangles: mesh.indices().to_vec() })
}

#[cfg(test)]
#[path = "viewer_tests.rs"]
mod tests;
