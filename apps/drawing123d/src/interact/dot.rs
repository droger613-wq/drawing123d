//! 可移動、可旋轉的放置圓點：三支箭頭沿軸移動、三個圓環繞軸旋轉、中心點自由拖動。
//!
//! 和一般移動把手不同，這裡的軸是節點自己的方向，轉過之後箭頭跟著轉。

use glam::{DMat3, DMat4, DQuat, DVec3, Vec2, Vec3};
use viewport::Camera;
use viewport::snap::snap_value;
use viewport::gizmo::{gizmo_line_param, gizmo_plane_point, wrap_angle_delta_deg};
use viewport_egui::{PointMarker, ThickLineSegment};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handle {
    Center,
    Move(usize),
    Rotate(usize),
}

pub(crate) const AXIS_COLORS: [[f32; 4]; 3] =
    [[0.86, 0.20, 0.18, 1.0], [0.13, 0.62, 0.25, 1.0], [0.15, 0.38, 0.88, 1.0]];
const HOVER: [f32; 4] = [1.0, 0.72, 0.05, 1.0];
const SHAFT: f32 = 1.0;
const RING: f32 = 0.66;
const RING_STEPS: usize = 48;
/// 環面幾乎側對視線時算不出角度。
const MIN_FACING: f32 = 0.08;

/// 畫面大小；座標以視口左上角為原點。
#[derive(Clone, Copy)]
pub(crate) struct Screen<'a> {
    pub(crate) camera: &'a Camera,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

fn origin(frame: &DMat4) -> Vec3 {
    frame.w_axis.truncate().as_vec3()
}

fn axis(frame: &DMat4, i: usize) -> Vec3 {
    frame.col(i).truncate().as_vec3().normalize_or_zero()
}

/// 繞 `n` 的圓，回傳首尾相接的點。
fn ring(center: Vec3, n: Vec3, radius: f32) -> Vec<Vec3> {
    let u = n.any_orthonormal_vector();
    let v = n.cross(u);
    (0..=RING_STEPS)
        .map(|i| {
            let a = i as f32 / RING_STEPS as f32 * std::f32::consts::TAU;
            center + (u * a.cos() + v * a.sin()) * radius
        })
        .collect()
}

fn segment_px(s: &Screen<'_>, at: [f32; 2], a: Vec3, b: Vec3) -> Option<f32> {
    let a = glam::Vec2::from(s.camera.world_to_screen(a, s.w, s.h)?);
    let b = glam::Vec2::from(s.camera.world_to_screen(b, s.w, s.h)?);
    let (p, ab) = (glam::Vec2::from(at), b - a);
    let t = if ab.length_squared() < 1e-6 { 0.0 } else { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) };
    Some((a + ab * t - p).length())
}

/// 游標下的圓環。
pub(crate) fn hit_ring(s: &Screen<'_>, at: [f32; 2], frame: &DMat4, scale: f32) -> Option<usize> {
    let near = (0..3).filter_map(|i| Some((i, ring_px(s, at, frame, scale, i)?))).filter(|(_, d)| *d <= 10.0);
    near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

fn ring_px(s: &Screen<'_>, at: [f32; 2], frame: &DMat4, scale: f32, i: usize) -> Option<f32> {
    let pts = ring(origin(frame), axis(frame, i), scale * RING);
    pts.windows(2).filter_map(|p| segment_px(s, at, p[0], p[1])).reduce(f32::min)
}

/// 游標下的把手；中心點優先，其次箭頭，最後圓環。
pub(crate) fn hit(s: &Screen<'_>, at: [f32; 2], frame: &DMat4, scale: f32) -> Option<Handle> {
    let c = origin(frame);
    if segment_px(s, at, c, c)? <= 11.0 {
        return Some(Handle::Center);
    }
    let nearest = |items: Vec<(Handle, f32)>, tol: f32| {
        items.into_iter().filter(|(_, d)| *d <= tol).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(h, _)| h)
    };
    let shafts = (0..3)
        .filter_map(|i| {
            let d = axis(frame, i) * scale;
            Some((Handle::Move(i), segment_px(s, at, c + d * 0.15, c + d * SHAFT)?))
        })
        .collect();
    let rings = (0..3)
        .filter_map(|i| Some((Handle::Rotate(i), ring_px(s, at, frame, scale, i)?)))
        .collect();
    nearest(shafts, 8.0).or_else(|| nearest(rings, 7.0))
}

fn line(a: Vec3, b: Vec3, color: [f32; 4], width_px: f32) -> ThickLineSegment {
    ThickLineSegment { a, b, color, width_px, depth_test: false }
}

/// 從 `c` 指向 `dir` 的箭頭；箭頭頭部轉向鏡頭才看得清楚。
pub(crate) fn arrow(out: &mut Vec<ThickLineSegment>, view: Vec3, c: Vec3, dir: Vec3, color: [f32; 4], width: f32) {
    let tip = c + dir;
    out.push(line(c, tip, color, width));
    let side = dir.cross(view).normalize_or_zero() * dir.length() * 0.07;
    let back = tip - dir * 0.16;
    out.push(line(tip, back + side, color, width));
    out.push(line(tip, back - side, color, width));
}

pub(crate) fn circle(out: &mut Vec<ThickLineSegment>, c: Vec3, n: Vec3, r: f32, color: [f32; 4], width: f32) {
    out.extend(ring(c, n, r).windows(2).map(|p| line(p[0], p[1], color, width)));
}

pub(crate) fn center(out: &mut Vec<PointMarker>, pos: Vec3, color: [f32; 4], size_px: f32) {
    out.push(PointMarker { pos, color, size_px, depth_test: false });
}

/// 只畫三個圓環。
pub(crate) fn draw_rings(frame: &DMat4, scale: f32, hot: Option<usize>, lines: &mut Vec<ThickLineSegment>) {
    for i in 0..3 {
        let (color, width) = if hot == Some(i) { (HOVER, 6.0) } else { (AXIS_COLORS[i], 4.0) };
        circle(lines, origin(frame), axis(frame, i), scale * RING, color, width);
    }
}

/// 畫出整個圓點；`hover` 是游標下或正在拖的把手。
pub(crate) fn draw(
    camera: &Camera,
    frame: &DMat4,
    scale: f32,
    hover: Option<Handle>,
    lines: &mut Vec<ThickLineSegment>,
    marks: &mut Vec<PointMarker>,
) {
    let c = origin(frame);
    let view = (camera.pos - c).normalize_or_zero();
    for i in 0..3 {
        let pick = |h: Handle| if hover == Some(h) { (HOVER, 5.0) } else { (AXIS_COLORS[i], 3.0) };
        let (color, width) = pick(Handle::Rotate(i));
        circle(lines, c, axis(frame, i), scale * RING, color, width);
        let (color, width) = pick(Handle::Move(i));
        arrow(lines, view, c, axis(frame, i) * scale * SHAFT, color, width);
    }
    let on = hover == Some(Handle::Center);
    center(marks, c, if on { HOVER } else { [0.95, 0.45, 0.10, 1.0] }, if on { 18.0 } else { 15.0 });
}

/// 拖動中的把手，記住按下時的座標系。
#[derive(Clone, Debug)]
pub(crate) struct DotDrag {
    pub(crate) handle: Handle,
    start: DMat4,
    /// 移動：按下時沿軸的位置；旋轉：上一幀的角度。
    last: f64,
    /// 旋轉累計角度（度）。
    turned: f64,
}

impl DotDrag {
    pub(crate) fn begin(handle: Handle, frame: DMat4, orig: Vec3, dir: Vec3) -> Option<Self> {
        let mut out = Self { handle, start: frame, last: 0.0, turned: 0.0 };
        out.last = match handle {
            Handle::Center => 0.0,
            Handle::Move(i) => f64::from(gizmo_line_param(orig, dir, origin(&frame), axis(&frame, i))?),
            Handle::Rotate(i) => out.angle(i, orig, dir)?,
        };
        Some(out)
    }

    /// 射線在圓環平面上的角度（度）。
    fn angle(&self, i: usize, orig: Vec3, dir: Vec3) -> Option<f64> {
        let (c, n) = (origin(&self.start), axis(&self.start, i));
        if dir.normalize_or_zero().dot(n).abs() < MIN_FACING {
            return None;
        }
        let rel = gizmo_plane_point(orig, dir, c, n)? - c;
        let (u, v) = (axis(&self.start, (i + 1) % 3), axis(&self.start, (i + 2) % 3));
        Some(f64::from(rel.dot(v).atan2(rel.dot(u)).to_degrees()))
    }

    /// 箭頭或圓環拖動後的座標系；`step` 是（移動 mm, 旋轉度）的吸附間距。
    pub(crate) fn update(&mut self, orig: Vec3, dir: Vec3, step: Option<(f64, f64)>) -> Option<DMat4> {
        let snap = |v: f64, s: Option<f64>| match s {
            Some(s) if s > 0.0 => (v / s).round() * s,
            _ => v,
        };
        match self.handle {
            Handle::Center => None,
            Handle::Move(i) => {
                let n = axis(&self.start, i);
                let t = f64::from(gizmo_line_param(orig, dir, origin(&self.start), n)?);
                let d = snap(t - self.last, step.map(|s| s.0));
                Some(DMat4::from_translation(n.as_dvec3() * d) * self.start)
            }
            Handle::Rotate(i) => {
                let now = self.angle(i, orig, dir)?;
                self.turned += wrap_angle_delta_deg(now - self.last);
                self.last = now;
                let a = snap(self.turned, step.map(|s| s.1)).to_radians();
                Some(self.start * DMat4::from_quat(DQuat::from_axis_angle(DVec3::AXES[i], a)))
            }
        }
    }

    /// 中心點拖到 `p`，方向不變。
    pub(crate) fn moved_to(&self, p: Vec3) -> DMat4 {
        at(&self.start, p)
    }

    /// 中心點只沿節點的一個軸走直線：取畫面上最接近游標拖動方向的軸。
    ///
    /// `target` 是吸到的點，停在直線上正對它的位置；沒有時依 `grid` 取整。
    pub(crate) fn straight(&self, s: &Screen<'_>, cursor: [f32; 2], target: Option<Vec3>, grid: f64) -> Option<DMat4> {
        let c = origin(&self.start);
        let c2 = Vec2::from(s.camera.world_to_screen(c, s.w, s.h)?);
        let pull = Vec2::from(cursor) - c2;
        let reach = s.camera.world_per_px(c, s.h) * 60.0;
        let along = |i: &usize| {
            let tip = s.camera.world_to_screen(c + axis(&self.start, *i) * reach, s.w, s.h)?;
            let d = Vec2::from(tip) - c2;
            // 幾乎正對視線的軸拖不準
            (d.length() > 6.0).then(|| pull.dot(d.normalize()).abs())
        };
        let (i, _) = (0..3).filter_map(|i| Some((i, along(&i)?))).max_by(|a, b| a.1.total_cmp(&b.1))?;
        let n = axis(&self.start, i);
        let d = match target {
            Some(p) => f64::from((p - c).dot(n)),
            None => {
                let (orig, dir) = s.camera.ray_from_screen(cursor[0], cursor[1], s.w, s.h);
                snap_value(f64::from(gizmo_line_param(orig, dir, c, n)?), grid)
            }
        };
        Some(DMat4::from_translation(n.as_dvec3() * d) * self.start)
    }

    /// 沒有拖到任何物件時，在正對鏡頭的平面上移動。
    pub(crate) fn plane_point(&self, orig: Vec3, dir: Vec3, forward: Vec3) -> Option<Vec3> {
        gizmo_plane_point(orig, dir, origin(&self.start), forward)
    }
}

/// 換位置，方向不變。
pub(crate) fn at(frame: &DMat4, p: Vec3) -> DMat4 {
    let mut out = *frame;
    out.w_axis = p.as_dvec3().extend(1.0);
    out
}

/// 位置在 `p`、Z 軸對齊 `z` 的座標系；盡量少轉，原本的 X 方向大致保留。
pub(crate) fn aligned(frame: &DMat4, p: Vec3, z: Vec3) -> DMat4 {
    let z = z.as_dvec3().normalize_or(DVec3::Z);
    let old = frame.x_axis.truncate();
    let mut x = old - z * old.dot(z);
    if x.length() < 1e-3 {
        x = z.any_orthogonal_vector();
    }
    let x = x.normalize();
    at(&DMat4::from_mat3(DMat3::from_cols(x, z.cross(x), z)), p)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: Vec3 = Vec3::NEG_Z;

    #[test]
    fn arrows_follow_the_node_direction() {
        let frame = DMat4::from_rotation_z(std::f64::consts::FRAC_PI_2);
        let mut d = DotDrag::begin(Handle::Move(0), frame, Vec3::new(0.0, 1.0, 50.0), DOWN).unwrap();
        let out = d.update(Vec3::new(0.0, 7.2, 50.0), DOWN, Some((1.0, 1.0))).unwrap();
        assert!((out.w_axis.truncate() - DVec3::new(0.0, 6.0, 0.0)).length() < 1e-4, "{out:?}");
    }

    #[test]
    fn rings_turn_about_the_own_axis_and_keep_the_origin() {
        let frame = DMat4::from_translation(DVec3::new(5.0, 0.0, 0.0));
        let ray = |a: f32| Vec3::new(5.0 + 10.0 * a.cos(), 10.0 * a.sin(), 50.0);
        let mut d = DotDrag::begin(Handle::Rotate(2), frame, ray(0.0), DOWN).unwrap();
        let mut out = frame;
        for i in 1..=9 {
            out = d.update(ray((i as f32 * 10.0).to_radians()), DOWN, None).unwrap();
        }
        assert!((out.x_axis.truncate() - DVec3::Y).length() < 1e-4, "{out:?}");
        assert!((out.w_axis.truncate() - DVec3::new(5.0, 0.0, 0.0)).length() < 1e-6);
    }

    #[test]
    fn aligning_gives_a_right_handed_frame() {
        for z in [Vec3::X, Vec3::Y, Vec3::NEG_Z, Vec3::new(1.0, 2.0, 3.0)] {
            let f = aligned(&DMat4::IDENTITY, Vec3::ONE, z);
            assert!((f.determinant() - 1.0).abs() < 1e-9);
            assert!((f.z_axis.truncate().as_vec3() - z.normalize()).length() < 1e-5);
        }
    }
}
