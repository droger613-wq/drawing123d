//! 相機裁切面與縮放範圍：依視距與場景大小推算，建築尺度（數百公尺）的模型
//! 才不會被固定遠裁面整個裁掉，也不會卡在縮放上限外動不了。
use crate::Camera;
use glam::Vec3;

/// 近裁面占視距的比例。深度解析度幾乎只看近裁面，視距大時要跟著放大，
/// 否則所有深度擠在 1 附近，邊線的固定深度偏移會讓背面的線透出來。
const NEAR_RATIO: f32 = 0.01;
/// 遠裁面至少是視距的幾倍（場景範圍未知時的保底）。
const FAR_RATIO: f32 = 100.0;
/// 正交時裁切面在場景前後各多留幾倍視距。
const FLAT_MARGIN: f32 = 3.0;
const ZOOM_MIN: f32 = 2.0;
/// 小模型的縮放上限；大場景再依場景半徑放寬。
const ZOOM_MAX: f32 = 15000.0;
const ZOOM_MAX_SCENE_RATIO: f32 = 20.0;

/// 場景包圍球（世界座標）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneSphere {
    pub center: Vec3,
    pub radius: f32,
}

impl SceneSphere {
    /// 由世界座標點雲的外框建立；沒有有效點時回 `None`。
    pub fn from_points(points: impl IntoIterator<Item = Vec3>) -> Option<Self> {
        let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for p in points.into_iter().filter(|p| p.is_finite()) {
            min = min.min(p);
            max = max.max(p);
        }
        min.is_finite().then(|| Self {
            center: (min + max) * 0.5,
            radius: (max - min).length() * 0.5,
        })
    }
}

impl Camera {
    fn view_distance(&self) -> f32 {
        (self.pos - self.target).length()
    }

    /// 本幀實際使用的（近, 遠）裁切面；`near`／`far` 欄位是小模型的基準值。
    pub fn clip_planes(&self) -> (f32, f32) {
        let dist = self.view_distance();
        if self.flat {
            return self.flat_planes(dist);
        }
        let near = self.near.max(dist * NEAR_RATIO);
        let scene_far = self
            .scene
            .map_or(0.0, |s| ((self.pos - s.center).length() + s.radius) * 1.05);
        let far = self.far.max(dist * FAR_RATIO).max(scene_far);
        (near, far)
    }

    /// 正交時鏡頭後面的東西也看得到，近裁面放到場景後面；兩頭多留幾倍視距給地面格線。
    fn flat_planes(&self, dist: f32) -> (f32, f32) {
        let margin = dist.max(1.0) * FLAT_MARGIN;
        let (mut near, mut far) = (0.0f32, dist);
        if let Some(s) = self.scene {
            let depth = (s.center - self.pos).dot((self.target - self.pos).normalize_or(Vec3::Y));
            (near, far) = (near.min(depth - s.radius), far.max(depth + s.radius));
        }
        (near - margin, far + margin)
    }

    /// 縮放後的視距是否可接受。已在範圍外時，往範圍內的方向一律放行，
    /// 自動取景或刪除大模型後才不會卡住。
    pub(crate) fn zoom_allowed(&self, next_len: f32) -> bool {
        let max = self.scene.map_or(ZOOM_MAX, |s| {
            let reach = (self.target - s.center).length() + s.radius * ZOOM_MAX_SCENE_RATIO;
            ZOOM_MAX.max(reach)
        });
        if next_len < self.view_distance() {
            next_len >= ZOOM_MIN
        } else {
            next_len <= max
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::BBox;

    #[test]
    fn a_flat_view_keeps_sizes_and_sees_behind_the_camera() {
        let sphere = SceneSphere { center: Vec3::ZERO, radius: 400.0 };
        let solid = Camera { pos: Vec3::new(0.0, -200.0, 0.0), target: Vec3::ZERO, scene: Some(sphere), ..Camera::default() };
        let flat = Camera { flat: true, ..solid.clone() };
        let at = |c: &Camera, p: Vec3| c.world_to_screen(p, 800.0, 600.0).unwrap();
        // 看著的位置上，大小和立體時相同；遠近都一樣大
        let edge = Vec3::new(40.0, 0.0, 25.0);
        let same = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
        assert!(same(at(&flat, edge), at(&solid, edge)));
        for y in [-390.0, 390.0] {
            let p = edge + Vec3::Y * y;
            assert!(same(at(&flat, p), at(&flat, edge)));
            let depth = flat.view_proj(1.6).project_point3(p).z;
            assert!((0.0..=1.0).contains(&depth), "{y}：{depth}");
        }
        assert!(flat.view_proj(1.6).project_point3(Vec3::Y).z > flat.view_proj(1.6).project_point3(Vec3::ZERO).z);
        // 點到哪裡就從那裡直直射進去
        let [x, y] = at(&flat, edge);
        let (from, dir) = flat.ray_from_screen(x, y, 800.0, 600.0);
        assert!(dir.abs_diff_eq(Vec3::Y, 1e-6) && from.y < -400.0);
        assert!((from.x - edge.x).abs() < 0.01 && (from.z - edge.z).abs() < 0.01);
        assert_eq!(flat.world_per_px(Vec3::Y * 300.0, 600.0), solid.world_per_px(Vec3::ZERO, 600.0));
    }

    /// 雪梨歌劇院 SKP 的實際外框（約 127 × 140 × 61 m）。
    fn building() -> (BBox, SceneSphere) {
        let (min, max) = ([-81607.0, -38645.0, 0.0], [45568.0, 101004.0, 61117.0]);
        let v = |p: [f64; 3]| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        let sphere = SceneSphere::from_points([v(min), v(max)]).unwrap();
        (BBox { min, max }, sphere)
    }

    fn fitted() -> (Camera, SceneSphere) {
        let (bbox, sphere) = building();
        let mut cam = Camera { scene: Some(sphere), ..Camera::default() };
        cam.fit_bbox(&bbox, 1.6);
        (cam, sphere)
    }

    fn ndc_z(cam: &Camera, p: Vec3) -> f32 {
        cam.view_proj(1.6).project_point3(p).z
    }

    #[test]
    fn building_scale_scene_stays_inside_clip_range() {
        let (mut cam, s) = fitted();
        let fwd = (cam.target - cam.pos).normalize();
        for p in [s.center - fwd * s.radius, s.center, s.center + fwd * s.radius] {
            let z = ndc_z(&cam, p);
            assert!((0.0..1.0).contains(&z), "z={z}");
        }
        // 拉近看細部時，模型遠端也不可被裁掉
        cam.pos = cam.target - fwd * 1000.0;
        assert!(ndc_z(&cam, s.center + fwd * s.radius) < 1.0);
    }

    #[test]
    fn edge_depth_bias_stays_small_relative_to_distance() {
        // 邊線往前偏 0.00025 NDC；換算不可超過視距 5%，否則背面的線會透出
        let (cam, _) = fitted();
        let fwd = (cam.target - cam.pos).normalize();
        let d = (cam.target - cam.pos).length();
        assert!(ndc_z(&cam, cam.target + fwd * d * 0.05) - ndc_z(&cam, cam.target) > 0.00025);
    }

    #[test]
    fn building_scale_scene_can_zoom_both_ways() {
        let (mut cam, _) = fitted();
        let start = cam.view_distance();
        cam.zoom(100.0);
        assert!(cam.view_distance() < start);
        cam.zoom(-200.0);
        assert!(cam.view_distance() > start);
    }

    #[test]
    fn far_camera_can_always_zoom_back_in() {
        // 大模型刪掉後場景為空，視距遠超過小模型上限
        let (mut cam, _) = fitted();
        cam.scene = None;
        let start = cam.view_distance();
        cam.zoom(-100.0);
        assert_eq!(cam.view_distance(), start, "範圍外不可再拉遠");
        cam.zoom(100.0);
        assert!(cam.view_distance() < start);
    }

    #[test]
    fn small_scene_keeps_zoom_limits_and_near_plane() {
        let mut cam = Camera::default();
        for _ in 0..200 {
            cam.zoom(-400.0);
        }
        assert!(cam.view_distance() <= ZOOM_MAX);
        for _ in 0..200 {
            cam.zoom(400.0);
        }
        assert!(cam.view_distance() >= ZOOM_MIN);
        assert_eq!(cam.clip_planes(), (0.5, 20000.0));
    }

    #[test]
    fn screen_ray_is_accurate_at_building_scale() {
        let (cam, s) = fitted();
        let p = s.center + Vec3::new(20000.0, -15000.0, 9000.0);
        let [x, y] = cam.world_to_screen(p, 1600.0, 1000.0).unwrap();
        let (orig, dir) = cam.ray_from_screen(x, y, 1600.0, 1000.0);
        let miss = (p - orig).cross(dir).length();
        assert!(miss < 10.0, "miss={miss} mm");
    }
}
