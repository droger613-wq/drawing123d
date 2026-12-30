//! 鏡頭控制球：中間是視角方塊，四周是按住就一直動的立體按鍵。
//!
//! 按鍵沿著鏡頭的三個軸擺在真正的立體位置，再投影到畫面上：「前」在後方比較小，「後」在前方比較大。
//! 轉動直接拖曳方塊，所以沒有轉動的按鍵；左右傾斜方塊轉不出來，需要時才打開兩顆。

use crate::blocks::pad::{Touched, Zone};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use geom::interact::RigPush;
use glam::Vec3;
use std::f32::consts::FRAC_1_SQRT_2;

/// 從哪個角度看（弧度）。
const YAW: f32 = 0.65;
const TILT: f32 = 0.5;
/// 以下長度都是控制球大小的倍數。眼睛離中心多遠，決定近大遠小的程度。
const EYE: f32 = 4.2;
/// 按鍵多長、多寬（一半）、多厚，以及從哪裡開始收成尖端。
const LONG: f32 = 0.5;
const HALF: f32 = 0.19;
const THICK: f32 = 0.1;
const SHOULDER: f32 = 0.3;
/// 名稱放在按鍵的哪裡。
const LABEL: f32 = 0.42;
/// 手指離按鍵邊緣多近也算按到。
const LOOSE: f32 = 0.035;
/// 中間方塊的框，以及整個控制球（一半）。
const CUBE: f32 = 0.4;
const REACH: f32 = 1.12;

const RED: Color32 = Color32::from_rgb(219, 58, 50);
const BLUE: Color32 = Color32::from_rgb(42, 98, 223);
const GREEN: Color32 = Color32::from_rgb(33, 158, 64);
const SLATE: Color32 = Color32::from_rgb(84, 105, 128);
const PRESSED: Color32 = Color32::from_rgb(245, 163, 0);

struct Key {
    /// 朝哪個方向；x 往右、y 往上、z 朝自己。
    way: Vec3,
    /// 從離中心多遠開始。
    from: f32,
    scale: f32,
    color: Color32,
    push: RigPush,
}

const STILL: RigPush = RigPush { right: 0.0, up: 0.0, ahead: 0.0, roll: 0.0 };
const D: f32 = FRAC_1_SQRT_2;

const fn key(way: Vec3, from: f32, color: Color32, push: RigPush) -> Key {
    Key { way, from, scale: 1.0, color, push }
}

const fn lean(way: Vec3, roll: f64) -> Key {
    Key { way, from: 0.72, scale: 0.78, color: SLATE, push: RigPush { roll, ..STILL } }
}

/// 名稱的順序相同：右、左、上、下、前、後，再來是傾斜用的左傾、右傾。
const KEYS: [Key; 8] = [
    key(Vec3::X, 0.46, RED, RigPush { right: 1.0, ..STILL }),
    key(Vec3::NEG_X, 0.5, RED, RigPush { right: -1.0, ..STILL }),
    key(Vec3::Y, 0.46, BLUE, RigPush { up: 1.0, ..STILL }),
    key(Vec3::NEG_Y, 0.5, BLUE, RigPush { up: -1.0, ..STILL }),
    key(Vec3::NEG_Z, 0.78, GREEN, RigPush { ahead: 1.0, ..STILL }),
    key(Vec3::Z, 0.66, GREEN, RigPush { ahead: -1.0, ..STILL }),
    lean(Vec3::new(-D, D, 0.0), -1.0),
    lean(Vec3::new(D, -D, 0.0), 1.0),
];
/// 平常顯示的個數；其餘是傾斜。
const ALWAYS: usize = 6;

/// 照控制球的角度轉過去；z 越大離眼睛越近。
fn seen(p: Vec3) -> Vec3 {
    let ((sy, cy), (st, ct)) = (YAW.sin_cos(), TILT.sin_cos());
    let (x, z) = (p.x * cy - p.z * sy, p.x * sy + p.z * cy);
    Vec3::new(x, p.y * ct - z * st, p.y * st + z * ct)
}

/// 投影到畫面；以中心為原點、y 往下。另一個值是放大倍數。
fn project(p: Vec3) -> (Vec2, f32) {
    let k = EYE / (EYE - p.z);
    (vec2(p.x, -p.y) * k, k)
}

/// 按鍵的位置與朝向：沿軸伸出去，正面盡量朝著眼睛。
struct Pose {
    way: Vec3,
    side: Vec3,
    face: Vec3,
}

impl Pose {
    fn of(key: &Key) -> Self {
        let way = seen(key.way);
        let face = (Vec3::Z - way * way.z).normalize_or(Vec3::Y);
        Self { way, side: way.cross(face), face }
    }

    fn at(&self, along: f32, across: f32, high: f32) -> Vec3 {
        self.way * along + self.side * across + self.face * high
    }
}

impl Key {
    /// 正面的外框，朝外是尖端；`shrink` 往內縮，`high` 是正面抬高多少。
    fn outline(&self, shrink: f32, high: f32) -> Vec<Vec3> {
        let (pose, half) = (Pose::of(self), HALF * self.scale - shrink);
        let near = self.from + shrink;
        let neck = self.from + SHOULDER * self.scale - shrink * 0.4;
        let tip = self.from + LONG * self.scale - shrink * 1.4;
        let corners =
            [vec2(near, -half * 0.94), vec2(neck, -half), vec2(tip, 0.0), vec2(neck, half), vec2(near, half * 0.94)];
        rounded(&corners, 0.05).into_iter().map(|p| pose.at(p.x, p.y, high)).collect()
    }

    fn label(&self, high: f32) -> Vec3 {
        Pose::of(self).at(self.from + LONG * self.scale * LABEL, 0.0, high)
    }

    fn has(&self, p: Vec2) -> bool {
        let q: Vec<Vec2> = self.outline(-LOOSE, 0.0).into_iter().map(|c| project(c).0).collect();
        // 外框是凸的：每一邊都在同一側就在裡面
        let sides = (0..q.len()).map(|i| {
            let (a, b) = (q[i], q[(i + 1) % q.len()]);
            (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
        });
        let (mut left, mut right) = (false, false);
        for s in sides {
            left |= s > 1e-6;
            right |= s < -1e-6;
        }
        !(left && right)
    }
}

/// 把尖角磨圓。
fn rounded(corners: &[Vec2], radius: f32) -> Vec<Vec2> {
    let n = corners.len();
    let mut out = Vec::with_capacity(n * 6);
    for i in 0..n {
        let (before, here, after) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
        let (a, b) = (here + (before - here).normalized() * radius, here + (after - here).normalized() * radius);
        out.extend((0..=5).map(|k| {
            let t = k as f32 / 5.0;
            (a + (here - a) * t) * (1.0 - t) + (here + (b - here) * t) * t
        }));
    }
    out
}

fn shade(color: Color32, k: f32) -> Color32 {
    let one = |v: u8| {
        let v = f32::from(v);
        (if k <= 1.0 { v * k } else { v + (255.0 - v) * (k - 1.0) }) as u8
    };
    Color32::from_rgb(one(color.r()), one(color.g()), one(color.b()))
}

/// 畫在哪裡，以及按著哪些按鈕。
#[derive(Default)]
pub(crate) struct CameraPad {
    pub(crate) center: Pos2,
    /// 沒顯示時是 0。
    pub(crate) size: f32,
    /// 顯示左右傾斜的按鍵。
    pub(crate) roll: bool,
    held: Vec<usize>,
}

impl CameraPad {
    pub(crate) fn hide(&mut self) {
        self.size = 0.0;
        self.held.clear();
    }

    pub(crate) fn rect(&self) -> Rect {
        Rect::from_center_size(self.center, Vec2::splat(self.size * REACH * 2.0))
    }

    pub(crate) fn cube_rect(&self) -> Rect {
        Rect::from_center_size(self.center, Vec2::splat(self.size * CUBE * 2.0))
    }

    fn keys(&self) -> &'static [Key] {
        if self.roll { &KEYS } else { &KEYS[..ALWAYS] }
    }

    /// 這個位置按到哪個按鈕；靠近兩個時取比較近的。
    pub(crate) fn hit(&self, at: Pos2) -> Option<Zone> {
        if self.size <= 0.0 {
            return None;
        }
        let p = (at - self.center) / self.size;
        let hits = self.keys().iter().enumerate().filter(|(_, k)| k.has(p));
        let far = |k: &Key| (p - project(k.label(0.0)).0).length();
        hits.min_by(|a, b| far(a.1).total_cmp(&far(b.1))).map(|(i, _)| Zone::Button(i))
    }

    pub(crate) fn touched(&mut self, zone: Zone, what: Touched) {
        let Zone::Button(i) = zone else { return };
        match what {
            Touched::Press(_) => self.held.push(i),
            Touched::Move(_) => {}
            Touched::Release => self.held.retain(|h| *h != i),
        }
    }

    /// 按著的按鈕合起來。
    pub(crate) fn push(&self) -> RigPush {
        self.held.iter().filter_map(|i| KEYS.get(*i)).fold(STILL, |sum, key| plus(&sum, &key.push))
    }

    /// 按鈕在畫面上的位置，測試按它用。
    #[cfg(test)]
    pub(crate) fn key_at(&self, i: usize) -> Pos2 {
        self.center + project(KEYS[i].label(0.0)).0 * self.size
    }

    /// 遠的先畫；`front` 是方塊前面的，其餘在方塊後面。
    pub(crate) fn paint(&self, p: &Painter, hover: Option<Pos2>, names: &[&str; 8], front: bool) {
        if !front {
            p.circle_filled(self.center, self.size * 1.1, Color32::from_white_alpha(130));
        }
        let hover = hover.and_then(|at| self.hit(at));
        let depth = |i: &usize| seen(KEYS[*i].way).z;
        let mut order: Vec<usize> = (0..self.keys().len()).filter(|i| (depth(i) >= 0.0) == front).collect();
        order.sort_by(|a, b| depth(a).total_cmp(&depth(b)));
        for i in order {
            self.paint_key(p, i, hover == Some(Zone::Button(i)), names[i]);
        }
    }

    fn place(&self, p: Vec3) -> Pos2 {
        self.center + project(p).0 * self.size
    }

    fn paint_key(&self, p: &Painter, i: usize, hover: bool, name: &str) {
        let (key, held) = (&KEYS[i], self.held.contains(&i));
        let light = Vec3::new(-0.35, 0.8, 0.55).normalize();
        let face = Pose::of(key).face;
        // 按下去時往下沉
        let high = if held { -THICK * 0.7 } else { 0.0 };
        let (top, bottom) = (key.outline(0.0, high), key.outline(0.0, -THICK));
        let label = key.label(high);
        let fill = |points: &[Vec3], color: Color32| {
            let points = points.iter().map(|q| self.place(*q)).collect();
            p.add(Shape::convex_polygon(points, color, Stroke::new(0.8, color)));
        };
        let mut walls: Vec<(f32, [Vec3; 4], f32)> = Vec::new();
        for i in 0..top.len() {
            let k = (i + 1) % top.len();
            let middle = (top[i] + top[k]) * 0.5;
            let out = (top[k] - top[i]).cross(face).normalize_or(face);
            let out = if out.dot(middle - label) < 0.0 { -out } else { out };
            // 背對眼睛的不畫
            if out.dot(Vec3::Z * EYE - middle) > 0.0 {
                walls.push((middle.z, [top[i], top[k], bottom[k], bottom[i]], out.dot(light).max(0.0)));
            }
        }
        walls.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, wall, lit) in walls {
            fill(&wall, shade(key.color, 0.42 + 0.3 * lit));
        }
        let color = match (held, hover) {
            (true, _) => PRESSED,
            (_, true) => shade(key.color, 1.15),
            _ => key.color,
        };
        fill(&top, shade(color, 0.86 + 0.2 * face.dot(light).max(0.0)));
        let edge = key.outline(0.034, high).into_iter().map(|q| self.place(q)).collect();
        p.add(Shape::closed_line(edge, Stroke::new(self.size * 0.012, Color32::from_white_alpha(140))));
        let wide = match name.chars().count() {
            1 => 0.17,
            _ if name.is_ascii() => 0.085,
            _ => 0.115,
        };
        let font = FontId::proportional(self.size * wide * project(label).1);
        p.text(self.place(label), Align2::CENTER_CENTER, name, font, Color32::WHITE);
    }
}

pub(crate) fn plus(a: &RigPush, b: &RigPush) -> RigPush {
    RigPush { right: a.right + b.right, up: a.up + b.up, ahead: a.ahead + b.ahead, roll: a.roll + b.roll }
}

/// 控制球放哪裡、多大：在正方形框外的角落，讓出右邊的檢視工具與下面的狀態列。
/// `floor` 是下方面板的上緣。
pub(crate) fn corner(stage: Rect, narrow: bool, floor: Option<f32>) -> (Pos2, f32) {
    let size = if narrow { 108.0 } else { 124.0_f32.min(stage.height() * 0.22) };
    let bottom = floor.unwrap_or(stage.bottom() - 60.0);
    let y = (bottom - size * REACH).max(stage.top() + size * REACH);
    (pos2(stage.right() - 64.0 - size * REACH, y), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(roll: bool) -> CameraPad {
        CameraPad { center: pos2(500.0, 400.0), size: 120.0, roll, ..Default::default() }
    }

    #[test]
    fn every_button_can_be_pressed_and_does_its_own_thing() {
        let mut b = pad(true);
        for i in 0..KEYS.len() {
            let at = b.key_at(i);
            assert_eq!(b.hit(at), Some(Zone::Button(i)), "第 {i} 個");
            for corner in KEYS[i].outline(0.0, 0.0) {
                let corner = b.center + project(corner).0 * b.size;
                assert_eq!(b.hit(corner), Some(Zone::Button(i)), "第 {i} 個的角");
                assert!(b.rect().contains(corner));
            }
            b.touched(Zone::Button(i), Touched::Press(at));
            assert_eq!(b.push(), KEYS[i].push);
            b.touched(Zone::Button(i), Touched::Release);
            assert_eq!(b.push(), STILL);
        }
    }

    #[test]
    fn tilting_is_hidden_until_asked_for() {
        let (hidden, shown) = (pad(false), pad(true));
        for i in ALWAYS..KEYS.len() {
            assert_eq!(hidden.hit(shown.key_at(i)), None);
        }
    }

    #[test]
    fn the_middle_is_left_to_the_view_cube() {
        let b = pad(true);
        for by in [vec2(0.0, 0.0), vec2(0.28, 0.0), vec2(0.0, -0.3), vec2(-0.25, -0.25)] {
            assert_eq!(b.hit(b.center + by * b.size), None, "{by:?}");
        }
        assert_eq!(b.hit(b.center + vec2(b.size * 2.0, 0.0)), None);
        assert_eq!(CameraPad::default().hit(Pos2::ZERO), None, "沒顯示時按不到");
    }

    #[test]
    fn two_fingers_go_diagonally_and_opposites_cancel() {
        let mut b = pad(false);
        b.touched(Zone::Button(0), Touched::Press(Pos2::ZERO));
        b.touched(Zone::Button(4), Touched::Press(Pos2::ZERO));
        assert_eq!(b.push(), RigPush { right: 1.0, ahead: 1.0, ..STILL });
        b.touched(Zone::Button(1), Touched::Press(Pos2::ZERO));
        assert_eq!(b.push().right, 0.0);
        b.hide();
        assert_eq!(b.push(), STILL);
    }

    #[test]
    fn forward_is_behind_the_cube_and_back_is_in_front() {
        let big = |i: usize| project(KEYS[i].label(0.0)).1;
        assert!(big(4) < 0.9 && big(5) > 1.15, "近大遠小：{} {}", big(4), big(5));
    }
}
