//! 智慧縮放的物體上疊加：長寬高尺寸線、各軸箭頭把手的版面與拾取，同 V16 `scaleOverlay.ts`。
//! 外框以物體局部座標表示，`frame` 為局部到世界的剛體變換（不含縮放）。

use crate::Camera;
use geom::BBox;
use glam::{DMat4, DVec3, Vec3};

/// 箭頭長度與拾取半徑（畫面像素）。
const ARROW_PX: f32 = 28.0;
const PICK_PX: f32 = 10.0;

fn corners(b: &BBox) -> (DVec3, DVec3) {
    (DVec3::from_array(b.min), DVec3::from_array(b.max))
}

/// 尺寸線端點與兩條延伸線的起點（局部座標）：X 沿前下緣、Y 沿右下緣、Z 沿右前直立緣。
pub fn dim_line(b: &BBox, axis: usize) -> ([DVec3; 2], [DVec3; 2]) {
    let (lo, hi) = corners(b);
    let off = ((hi - lo).max_element() * 0.12).max(2.0);
    match axis {
        0 => (
            [DVec3::new(lo.x, lo.y - off, lo.z), DVec3::new(hi.x, lo.y - off, lo.z)],
            [DVec3::new(lo.x, lo.y, lo.z), DVec3::new(hi.x, lo.y, lo.z)],
        ),
        1 => (
            [DVec3::new(hi.x + off, lo.y, lo.z), DVec3::new(hi.x + off, hi.y, lo.z)],
            [DVec3::new(hi.x, lo.y, lo.z), DVec3::new(hi.x, hi.y, lo.z)],
        ),
        _ => (
            [DVec3::new(hi.x + off, lo.y - off, lo.z), DVec3::new(hi.x + off, lo.y - off, hi.z)],
            [DVec3::new(hi.x, lo.y, lo.z), DVec3::new(hi.x, lo.y, hi.z)],
        ),
    }
}

/// 一支箭頭把手的身分：哪一軸、哪一側面（`positive` = max 面，
/// `false` = min 面）。草圖智慧縮放四邊都有箭頭，拖哪邊動哪邊。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandleId {
    pub axis: usize,
    pub positive: bool,
}

/// 把手在世界座標的起點（該側面中心）、向外方向與箭頭尖端。
/// 方向一律朝外（負向面朝 -軸），拖曳參數沿方向增加 = 尺寸變大，
/// 兩側共用同一套拖曳數學。
pub fn handle_side(cam: &Camera, frame: DMat4, b: &BBox, id: HandleId, vh: f32) -> (DVec3, DVec3, DVec3) {
    let (lo, hi) = corners(b);
    let mut c = (lo + hi) * 0.5;
    c[id.axis] = if id.positive { hi[id.axis] } else { lo[id.axis] };
    let origin = frame.transform_point3(c);
    let sign = if id.positive { 1.0 } else { -1.0 };
    let dir = frame.transform_vector3(DVec3::AXES[id.axis] * sign).normalize_or(DVec3::AXES[id.axis] * sign);
    let len = f64::from(cam.world_per_px(origin.as_vec3(), vh) * ARROW_PX);
    (origin, dir, origin + dir * len)
}

/// 正向面把手（實體智慧縮放沿用三支正向箭頭）。
pub fn handle(cam: &Camera, frame: DMat4, b: &BBox, axis: usize, vh: f32) -> (DVec3, DVec3, DVec3) {
    handle_side(cam, frame, b, HandleId { axis, positive: true }, vh)
}

fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 1e-6 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - dx * t).hypot(p[1] - a[1] - dy * t)
}

/// 拾取畫面上 `(x, y)` 處的箭頭把手；厚度為 0 的軸沒有把手。
/// `opposite` 為真時每軸兩側都有把手（草圖四邊箭頭），
/// 否則只有正向面（實體三支）。
pub fn pick_handle_side(cam: &Camera, frame: DMat4, b: &BBox, vw: f32, vh: f32, x: f32, y: f32, opposite: bool) -> Option<HandleId> {
    let sides: &[bool] = if opposite { &[true, false] } else { &[true] };
    (0..3)
        .filter(|&a| b.max[a] - b.min[a] > 1e-6)
        .flat_map(|a| sides.iter().map(move |&positive| HandleId { axis: a, positive }))
        .filter_map(|id| {
            let (origin, _, tip) = handle_side(cam, frame, b, id, vh);
            let s0 = cam.world_to_screen(origin.as_vec3(), vw, vh)?;
            let s1 = cam.world_to_screen(tip.as_vec3(), vw, vh)?;
            // 偏向箭頭尖端：箭頭的根部常彼此靠近
            Some((id, segment_distance([x, y], s0, s1), (x - s1[0]).hypot(y - s1[1])))
        })
        .filter(|(_, d, _)| *d <= PICK_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
        .map(|(id, _, _)| id)
}

/// 只拾正向面把手，回傳軸（舊呼叫端相容）。
pub fn pick_handle(cam: &Camera, frame: DMat4, b: &BBox, vw: f32, vh: f32, x: f32, y: f32) -> Option<usize> {
    pick_handle_side(cam, frame, b, vw, vh, x, y, false).map(|id| id.axis)
}

/// 滑鼠射線最靠近軸線處的軸參數；視線幾乎平行於軸時回傳 `None`。
pub fn axis_param(origin: DVec3, dir: DVec3, ray_origin: Vec3, ray_dir: Vec3) -> Option<f64> {
    let (ro, rd) = (ray_origin.as_dvec3(), ray_dir.as_dvec3().normalize_or_zero());
    let w = origin - ro;
    let b = dir.dot(rd);
    let denom = 1.0 - b * b;
    (denom > 1e-6).then(|| (b * rd.dot(w) - dir.dot(w)) / denom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DQuat;

    #[test]
    fn handles_are_pickable_and_drag_follows_the_axis() {
        let cam = Camera::default();
        let (vw, vh) = (1100.0, 700.0);
        let frame = DMat4::from_rotation_translation(DQuat::from_rotation_z(0.4), DVec3::new(100.0, 90.0, 0.0));
        let b = BBox { min: [-20.0, -20.0, 0.0], max: [20.0, 20.0, 30.0] };
        for a in 0..3 {
            let (origin, dir, tip) = handle(&cam, frame, &b, a, vh);
            let s = cam.world_to_screen(tip.as_vec3(), vw, vh).unwrap();
            assert_eq!(pick_handle(&cam, frame, &b, vw, vh, s[0], s[1]), Some(a));
            // 指向軸上 12 mm 處的射線，軸參數就是 12
            let target = cam.world_to_screen((origin + dir * 12.0).as_vec3(), vw, vh).unwrap();
            let (ro, rd) = cam.ray_from_screen(target[0], target[1], vw, vh);
            assert!((axis_param(origin, dir, ro, rd).unwrap() - 12.0).abs() < 0.05, "軸 {a}");
        }
        assert_eq!(pick_handle(&cam, frame, &b, vw, vh, 3.0, 3.0), None);
        assert_eq!(axis_param(DVec3::ZERO, DVec3::Z, Vec3::new(1.0, 0.0, 9.0), Vec3::NEG_Z), None);
    }

    #[test]
    fn opposite_handles_are_pickable_only_when_enabled() {
        // 草圖四邊箭頭：X／Y 的負向面把手起點在 min 面、方向朝外，
        // 尖端拾得到且身分帶 positive=false；沒開 opposite 時拾不到。
        let cam = Camera::default();
        let (vw, vh) = (1100.0, 700.0);
        let frame = DMat4::from_translation(DVec3::new(100.0, 90.0, 0.0));
        let b = BBox { min: [-38.5, -17.5, 0.0], max: [38.5, 17.5, 0.0] };
        for axis in 0..2 {
            let id = HandleId { axis, positive: false };
            let (origin, dir, tip) = handle_side(&cam, frame, &b, id, vh);
            assert_eq!(origin[axis], [61.5, 72.5][axis], "軸 {axis} 起點要在 min 面");
            assert!(dir[axis] < 0.0, "軸 {axis} 方向要朝外（負向）");
            let s = cam.world_to_screen(tip.as_vec3(), vw, vh).unwrap();
            assert_eq!(pick_handle_side(&cam, frame, &b, vw, vh, s[0], s[1], true), Some(id));
            assert_ne!(
                pick_handle_side(&cam, frame, &b, vw, vh, s[0], s[1], false),
                Some(id),
                "沒開 opposite 不該拾到負向把手"
            );
            // 沿向外方向拖 10mm，軸參數就是 +10（尺寸變大，兩側同數學）。
            let target = cam.world_to_screen((origin + dir * 10.0).as_vec3(), vw, vh).unwrap();
            let (ro, rd) = cam.ray_from_screen(target[0], target[1], vw, vh);
            assert!((axis_param(origin, dir, ro, rd).unwrap() - 10.0).abs() < 0.05, "軸 {axis}");
        }
        // Z 厚度 0：開了 opposite 也不生 Z 把手（草圖只有寬／高四支）。
        let (_, _, tip) = handle_side(&cam, frame, &b, HandleId { axis: 2, positive: false }, vh);
        let s = cam.world_to_screen(tip.as_vec3(), vw, vh).unwrap();
        assert_ne!(
            pick_handle_side(&cam, frame, &b, vw, vh, s[0], s[1], true).map(|id| id.axis),
            Some(2)
        );
    }
}
