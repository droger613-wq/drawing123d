//! 對齊輔助圖示的版面與拾取：整體外框旁的 9 個黑點，位置對齊 V16 `alignOverlay.ts`。

use crate::Camera;
use geom::align::AlignHandle;
use geom::BBox;
use glam::{DVec3, Vec3};

/// 黑點離外框的距離（畫面像素）。
const STEM_PX: f32 = 22.0;
const PICK_PX: f32 = 12.0;

/// 依相機距離換算黑點引線的世界長度。
pub fn stem_length(cam: &Camera, total: &BBox, vh: f32) -> f64 {
    let center = (DVec3::from_array(total.min) + DVec3::from_array(total.max)) * 0.5;
    f64::from(cam.world_per_px(center.as_vec3(), vh) * STEM_PX)
}

/// 引線起點（外框上）與黑點位置。
pub fn handle_segment(total: &BBox, handle: AlignHandle, stem: f64) -> (Vec3, Vec3) {
    let t = handle.mode.coord(total, handle.axis);
    let (anchor, dir) = match handle.axis {
        0 => (DVec3::new(t, total.min[1], total.min[2]), DVec3::NEG_Y),
        1 => (DVec3::new(total.min[0], t, total.min[2]), DVec3::NEG_X),
        _ => (DVec3::new(total.max[0], total.max[1], t), DVec3::X),
    };
    (anchor.as_vec3(), (anchor + dir * stem).as_vec3())
}

/// 拾取畫面上最接近 `(x, y)` 的黑點。
pub fn pick_handle(cam: &Camera, vw: f32, vh: f32, x: f32, y: f32, total: &BBox) -> Option<AlignHandle> {
    let stem = stem_length(cam, total, vh);
    AlignHandle::all()
        .filter_map(|h| {
            let tip = handle_segment(total, h, stem).1;
            let s = cam.world_to_screen(tip, vw, vh)?;
            Some((h, (s[0] - x).hypot(s[1] - y)))
        })
        .filter(|(_, d)| *d <= PICK_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(h, _)| h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_align_dot_is_pickable_from_default_view() {
        let cam = Camera::default();
        let total = BBox { min: [60.0, 60.0, 0.0], max: [140.0, 130.0, 40.0] };
        let stem = stem_length(&cam, &total, 700.0);
        for h in AlignHandle::all() {
            let tip = handle_segment(&total, h, stem).1;
            let s = cam.world_to_screen(tip, 1100.0, 700.0).unwrap();
            assert_eq!(pick_handle(&cam, 1100.0, 700.0, s[0], s[1], &total), Some(h));
        }
        assert_eq!(pick_handle(&cam, 1100.0, 700.0, 2.0, 2.0, &total), None);
    }
}
