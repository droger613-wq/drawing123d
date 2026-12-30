//! 入口與觸發區在 3D 畫面上的標示，以及拖動中間的圓點搬位置。

use super::dot::{Screen, arrow, center, circle};
use geom::Vec3 as Point;
use geom::interact::{Entry, Places, Zone};
use glam::{Vec2, Vec3};
use viewport::Camera;
use viewport::gizmo::{gizmo_plane_point, gizmo_scale};
use viewport_egui::{PointMarker, SketchFillOverlay, ThickLineSegment};

const ENTRY: [f32; 4] = [0.10, 0.58, 0.27, 1.0];
const ZONE: [f32; 4] = [0.10, 0.42, 0.85, 1.0];
const HOVER: [f32; 4] = [1.0, 0.72, 0.05, 1.0];
/// 手指按得到的範圍（像素）。
const REACH: f32 = 22.0;

/// 拖動中的入口或觸發區。
#[derive(Clone)]
pub(crate) struct PlaceDrag {
    pub(crate) id: String,
    /// 現在拖到哪裡。
    pub(crate) at: Point,
    /// 按下的位置離圓點多遠。
    grab: Vec3,
}

/// 清單裡的每個圓點。
fn dots(places: &Places) -> impl Iterator<Item = (&str, Point)> {
    let entries = places.entries.iter().map(|e| (e.id.as_str(), e.at));
    entries.chain(places.zones.iter().map(|z| (z.id.as_str(), z.at)))
}

fn vec(p: Point) -> Vec3 {
    Vec3::from_array(p.map(|v| v as f32))
}

/// 游標下的入口或觸發區。
pub(crate) fn hit(s: &Screen<'_>, at: [f32; 2], places: &Places) -> Option<String> {
    let far = |p: Point| Some((Vec2::from(s.camera.world_to_screen(vec(p), s.w, s.h)?) - Vec2::from(at)).length());
    let near = dots(places).filter_map(|(id, p)| Some((id, far(p)?))).filter(|(_, d)| *d <= REACH);
    near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id.to_owned())
}

impl PlaceDrag {
    pub(crate) fn begin(id: String, places: &Places, orig: Vec3, dir: Vec3) -> Option<Self> {
        let at = dots(places).find(|(i, _)| *i == id)?.1;
        let on = gizmo_plane_point(orig, dir, vec(at), Vec3::Z).unwrap_or(vec(at));
        Some(Self { id, at, grab: vec(at) - on })
    }

    /// 在水平面上搬動，高度不變；`grid` 是 0 時不取整。
    pub(crate) fn update(&mut self, orig: Vec3, dir: Vec3, grid: f64) {
        let Some(on) = gizmo_plane_point(orig, dir, vec(self.at), Vec3::Z) else { return };
        let to = on + self.grab;
        for (k, v) in [to.x, to.y].into_iter().enumerate() {
            let v = f64::from(v);
            self.at[k] = if grid > 0.0 { (v / grid).round() * grid } else { (v * 1e3).round() / 1e3 };
        }
    }

    pub(crate) fn apply(&self, places: &mut Places) {
        places.entries.iter_mut().filter(|e| e.id == self.id).for_each(|e| e.at = self.at);
        places.zones.iter_mut().filter(|z| z.id == self.id).for_each(|z| z.at = self.at);
    }
}

pub(crate) struct Marks<'a> {
    pub(crate) camera: &'a Camera,
    pub(crate) h: f32,
    pub(crate) selected: Option<&'a str>,
    pub(crate) hover: Option<&'a str>,
    pub(crate) fills: &'a mut Vec<SketchFillOverlay>,
    pub(crate) lines: &'a mut Vec<ThickLineSegment>,
    pub(crate) points: &'a mut Vec<PointMarker>,
}

impl Marks<'_> {
    pub(crate) fn draw(&mut self, places: &Places) {
        places.entries.iter().for_each(|e| self.entry(e));
        places.zones.iter().for_each(|z| self.zone(z));
    }

    fn dot(&mut self, id: &str, at: Vec3, color: [f32; 4]) {
        let on = self.hover == Some(id);
        center(self.points, at, if on { HOVER } else { color }, if on { 18.0 } else { 14.0 });
    }

    fn width(&self, id: &str) -> f32 {
        if self.selected == Some(id) { 4.0 } else { 2.0 }
    }

    /// 地上一個圈，箭頭指向物件的正面（模型的 -Y）。
    fn entry(&mut self, e: &Entry) {
        let at = vec(e.at);
        let size = gizmo_scale(self.camera, at, self.h) * 0.6;
        let (sin, cos) = (e.turn as f32).to_radians().sin_cos();
        let view = (self.camera.pos - at).normalize_or_zero();
        let width = self.width(&e.id);
        circle(self.lines, at, Vec3::Z, size * 0.5, ENTRY, width);
        arrow(self.lines, view, at, Vec3::new(sin, -cos, 0.0) * size, ENTRY, width + 1.0);
        self.dot(&e.id, at, ENTRY);
    }

    fn zone(&mut self, z: &Zone) {
        let corners = z.corners().map(vec);
        let width = self.width(&z.id);
        for i in 0..8_usize {
            for k in 0..3 {
                if i >> k & 1 == 0 {
                    let (a, b) = (corners[i], corners[i | 1 << k]);
                    self.lines.push(ThickLineSegment { a, b, color: ZONE, width_px: width, depth_test: true });
                }
            }
        }
        let mut tris = Vec::with_capacity(36);
        for k in 0..3 {
            let (u, v) = (1 << ((k + 1) % 3), 1 << ((k + 2) % 3));
            for side in [0, 1 << k] {
                for i in [0, u, u | v, 0, u | v, v] {
                    tris.push(corners[side | i].to_array());
                }
            }
        }
        let [r, g, b, _] = ZONE;
        self.fills.push(SketchFillOverlay { tris, color: [r, g, b, if self.selected == Some(z.id.as_str()) { 0.28 } else { 0.16 }] });
        self.dot(&z.id, vec(z.at), ZONE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_keeps_the_height_and_the_grip() {
        let zone = Zone { id: "z".into(), name: String::new(), at: [10.0, 20.0, 5.0], size: [10.0; 3], turn: 0.0 };
        let mut places = Places { zones: vec![zone], ..Default::default() };
        let down = |x, y| (Vec3::new(x, y, 100.0), Vec3::NEG_Z);
        let (orig, dir) = down(12.0, 20.0);
        let mut drag = PlaceDrag::begin("z".into(), &places, orig, dir).unwrap();
        let (orig, dir) = down(33.0, 44.0);
        drag.update(orig, dir, 0.0);
        assert_eq!(drag.at, [31.0, 44.0, 5.0]);
        drag.update(orig, dir, 5.0);
        assert_eq!(drag.at, [30.0, 45.0, 5.0]);
        drag.apply(&mut places);
        assert_eq!(places.zones[0].at, [30.0, 45.0, 5.0]);
        assert!(PlaceDrag::begin("沒有".into(), &places, orig, dir).is_none());
    }
}
