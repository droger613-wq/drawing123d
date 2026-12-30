//! 鏡頭控制球：六個方向的立體箭頭、三道轉動的弧形箭頭，中間是視角方塊。
//!
//! 每支箭頭都有真正的立體位置，再投影到畫面上；「前」往畫面裡伸，「後」朝自己伸。
//! 方向以鏡頭看出去的為準，所以控制球本身不跟著場景轉，轉的是中間的方塊。

use crate::blocks::pad::{Touched, Zone};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use geom::interact::RigPush;
use glam::Vec3;

/// 從哪個角度看控制球（弧度）。
const YAW: f32 = 0.6;
const TILT: f32 = 0.46;
/// 以下長度都是箭頭長度的倍數。眼睛離球心多遠，決定近大遠小的程度。
const EYE: f32 = 4.2;
const SHAFT_FROM: f32 = 0.4;
const CONE_FROM: f32 = 0.7;
const TIP: f32 = 1.04;
const RING: f32 = 0.62;
/// 弧形箭頭的錐體占多少弧度。
const BARB: f32 = 0.3;
/// 手指離箭頭多近算按到。
const NEAR_ARROW: f32 = 0.17;
const NEAR_ARC: f32 = 0.11;
/// 中間方塊的框，以及整個控制球的框（一半）。
const CUBE: f32 = 0.45;
const REACH: f32 = 1.12;

const RED: Color32 = Color32::from_rgb(219, 58, 50);
const BLUE: Color32 = Color32::from_rgb(42, 98, 223);
const GREEN: Color32 = Color32::from_rgb(33, 158, 64);
const PRESSED: Color32 = Color32::from_rgb(245, 163, 0);

#[derive(Clone, Copy)]
enum Shaft {
    /// 直的，往這個方向；x 往右、y 往上、z 朝自己。
    Straight(Vec3),
    /// 弧形，從 `from` 往 `to` 轉這麼多弧度。
    Arc { from: Vec3, to: Vec3, span: f32 },
}

struct Part {
    shaft: Shaft,
    color: Color32,
    push: RigPush,
}

const STILL: RigPush = RigPush { right: 0.0, up: 0.0, ahead: 0.0, turn: 0.0, tilt: 0.0, roll: 0.0 };
/// 弧形兩端長度不同，才不會和直的箭頭擠在一起。
const LONG: f32 = 1.0;
const SHORT: f32 = 0.72;

const fn arrow(way: Vec3, color: Color32, push: RigPush) -> Part {
    Part { shaft: Shaft::Straight(way), color, push }
}

const fn arc(from: Vec3, to: Vec3, span: f32, color: Color32, push: RigPush) -> Part {
    Part { shaft: Shaft::Arc { from, to, span }, color, push }
}

/// 前六個是直的，順序和名稱相同：右、左、上、下、前、後。
const PARTS: [Part; 12] = [
    arrow(Vec3::X, RED, RigPush { right: 1.0, ..STILL }),
    arrow(Vec3::NEG_X, RED, RigPush { right: -1.0, ..STILL }),
    arrow(Vec3::Y, BLUE, RigPush { up: 1.0, ..STILL }),
    arrow(Vec3::NEG_Y, BLUE, RigPush { up: -1.0, ..STILL }),
    arrow(Vec3::NEG_Z, GREEN, RigPush { ahead: 1.0, ..STILL }),
    arrow(Vec3::Z, GREEN, RigPush { ahead: -1.0, ..STILL }),
    arc(Vec3::Z, Vec3::X, LONG, BLUE, RigPush { turn: 1.0, ..STILL }),
    arc(Vec3::Z, Vec3::NEG_X, SHORT, BLUE, RigPush { turn: -1.0, ..STILL }),
    arc(Vec3::Z, Vec3::Y, LONG, RED, RigPush { tilt: 1.0, ..STILL }),
    arc(Vec3::Z, Vec3::NEG_Y, SHORT, RED, RigPush { tilt: -1.0, ..STILL }),
    arc(Vec3::Y, Vec3::X, SHORT, GREEN, RigPush { roll: 1.0, ..STILL }),
    arc(Vec3::Y, Vec3::NEG_X, SHORT, GREEN, RigPush { roll: -1.0, ..STILL }),
];

/// 照控制球的角度轉過去；z 越大離眼睛越近。
fn seen(p: Vec3) -> Vec3 {
    let ((sy, cy), (st, ct)) = (YAW.sin_cos(), TILT.sin_cos());
    let (x, z) = (p.x * cy - p.z * sy, p.x * sy + p.z * cy);
    Vec3::new(x, p.y * ct - z * st, p.y * st + z * ct)
}

fn on_arc(from: Vec3, to: Vec3, angle: f32) -> Vec3 {
    (from * angle.cos() + to * angle.sin()) * RING
}

/// 朝外的一小片。
struct Facet {
    points: Vec<Vec3>,
    normal: Vec3,
    color: Color32,
}

/// 從 `a` 到 `b` 的圓台，半徑由 `ra` 變成 `rb`；`cap` 時把 `a` 那頭封起來。
fn cone(out: &mut Vec<Facet>, (a, ra): (Vec3, f32), (b, rb): (Vec3, f32), color: Color32, cap: bool) {
    const SIDES: usize = 20;
    let way = (b - a).normalize_or(Vec3::Y);
    let (u, w) = way.any_orthonormal_pair();
    let around = |i: f32| {
        let (sin, cos) = (i / SIDES as f32 * std::f32::consts::TAU).sin_cos();
        u * cos + w * sin
    };
    let slope = (ra - rb) / (b - a).length().max(1e-6);
    for i in 0..SIDES {
        let i = i as f32;
        let (p, q) = (around(i), around(i + 1.0));
        out.push(Facet {
            points: vec![a + p * ra, a + q * ra, b + q * rb, b + p * rb],
            normal: (around(i + 0.5) + way * slope).normalize_or(way),
            color,
        });
    }
    if cap {
        out.push(Facet { points: (0..SIDES).map(|i| a + around(i as f32) * ra).collect(), normal: -way, color });
    }
}

fn shade(color: Color32, k: f32) -> Color32 {
    let one = |v: u8| {
        let v = f32::from(v);
        (if k <= 1.0 { v * k } else { v + (255.0 - v) * (k - 1.0) }) as u8
    };
    Color32::from_rgb(one(color.r()), one(color.g()), one(color.b()))
}

/// 畫在哪裡，以及按著哪些箭頭。
#[derive(Default)]
pub(crate) struct Ball {
    pub(crate) center: Pos2,
    /// 箭頭的長度；沒顯示時是 0。
    pub(crate) size: f32,
    held: Vec<usize>,
}

impl Ball {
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

    /// 畫面上的位置與放大倍數。
    fn project(&self, p: Vec3) -> (Pos2, f32) {
        self.place(seen(p))
    }

    fn place(&self, p: Vec3) -> (Pos2, f32) {
        let k = EYE / (EYE - p.z);
        (self.center + vec2(p.x, -p.y) * (k * self.size), k)
    }

    /// 這個位置按到哪支箭頭；靠近兩支時取比較近的。
    pub(crate) fn hit(&self, at: Pos2) -> Option<Zone> {
        if self.size <= 0.0 {
            return None;
        }
        let far = |p: Vec3| self.project(p).0.distance(at) / self.size;
        let along = |from: f32, to: f32, point: &dyn Fn(f32) -> Vec3| {
            (0..=10).map(|i| far(point(from + (to - from) * i as f32 / 10.0))).fold(f32::INFINITY, f32::min)
        };
        let near = |part: &Part| match part.shaft {
            Shaft::Straight(way) => along(CONE_FROM, 1.0, &|t| way * t) / NEAR_ARROW,
            Shaft::Arc { from, to, span } => along(0.3, span + BARB * 0.8, &|t| on_arc(from, to, t)) / NEAR_ARC,
        };
        let best = PARTS.iter().map(near).enumerate().min_by(|a, b| a.1.total_cmp(&b.1))?;
        (best.1 < 1.0).then_some(Zone::Button(best.0))
    }

    pub(crate) fn touched(&mut self, zone: Zone, what: Touched) {
        let Zone::Button(i) = zone else { return };
        match what {
            Touched::Press(_) => self.held.push(i),
            Touched::Move(_) => {}
            Touched::Release => self.held.retain(|h| *h != i),
        }
    }

    /// 按著的箭頭合起來。
    pub(crate) fn push(&self) -> RigPush {
        self.held.iter().filter_map(|i| PARTS.get(*i)).fold(STILL, |sum, part| plus(&sum, &part.push))
    }

    /// 直的箭頭在畫面上的位置，測試按它用。
    #[cfg(test)]
    pub(crate) fn part_at(&self, i: usize) -> Pos2 {
        let point = match PARTS[i].shaft {
            Shaft::Straight(way) => way * 0.85,
            Shaft::Arc { from, to, span } => on_arc(from, to, span + 0.1),
        };
        self.project(point).0
    }

    /// 方塊後面的部分：底與往畫面裡伸的箭頭。
    pub(crate) fn paint_back(&self, p: &Painter, hover: Option<Pos2>, names: &[&str; 6]) {
        p.circle_filled(self.center, self.size * 1.08, Color32::from_white_alpha(130));
        self.paint(p, hover, names, false);
    }

    /// 方塊前面的部分。
    pub(crate) fn paint_front(&self, p: &Painter, hover: Option<Pos2>, names: &[&str; 6]) {
        self.paint(p, hover, names, true);
    }

    fn paint(&self, p: &Painter, hover: Option<Pos2>, names: &[&str; 6], front: bool) {
        let hover = hover.and_then(|at| self.hit(at));
        let mut facets = Vec::new();
        let mut shown = Vec::new();
        for (i, part) in PARTS.iter().enumerate() {
            let held = self.held.contains(&i);
            let color = match hover {
                _ if held => PRESSED,
                Some(Zone::Button(h)) if h == i => shade(part.color, 1.25),
                _ => part.color,
            };
            match part.shaft {
                Shaft::Straight(way) if (seen(way).z >= 0.0) == front => {
                    let sink = if held { 0.05 } else { 0.0 };
                    cone(&mut facets, (way * SHAFT_FROM, 0.05), (way * (CONE_FROM + 0.02 - sink), 0.05), color, false);
                    cone(&mut facets, (way * (CONE_FROM - sink), 0.165), (way * (TIP - sink), 0.004), color, true);
                    shown.push((way, names[i]));
                }
                Shaft::Arc { from, to, span } if front => {
                    const STEPS: usize = 12;
                    let at = |t: f32| on_arc(from, to, t);
                    for k in 0..STEPS {
                        let t = |k: usize| span * k as f32 / STEPS as f32;
                        cone(&mut facets, (at(t(k)), 0.022), (at(t(k + 1)), 0.022), color, false);
                    }
                    cone(&mut facets, (at(span), 0.082), (at(span + BARB), 0.003), color, true);
                }
                _ => {}
            }
        }
        self.paint_facets(p, &facets);
        for (way, name) in shown {
            self.paint_name(p, way, name);
        }
    }

    fn paint_facets(&self, p: &Painter, facets: &[Facet]) {
        let light = Vec3::new(-0.45, 0.75, 0.6).normalize();
        let mut order: Vec<(f32, Vec<Pos2>, Color32)> = Vec::new();
        for f in facets {
            let points: Vec<Vec3> = f.points.iter().map(|q| seen(*q)).collect();
            let middle = points.iter().copied().sum::<Vec3>() / points.len() as f32;
            let normal = seen(f.normal);
            // 背對眼睛的不畫
            if normal.dot(Vec3::Z * EYE - middle) <= 0.0 {
                continue;
            }
            let color = shade(f.color, 0.55 + 0.75 * normal.dot(light).max(0.0));
            order.push((middle.z, points.iter().map(|q| self.place(*q).0).collect(), color));
        }
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, points, color) in order {
            p.add(Shape::convex_polygon(points, color, Stroke::new(0.7, color)));
        }
    }

    fn paint_name(&self, p: &Painter, way: Vec3, name: &str) {
        // 往裡伸的看到的是底面，字放在底面上
        let (at, k) = self.project(way * if seen(way).z < 0.0 { 0.76 } else { 0.83 });
        let wide = if name.chars().all(|c| c.is_ascii()) { 0.1 } else { 0.135 };
        let font = FontId::proportional(self.size * wide * k);
        for by in [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0), vec2(1.0, 1.0)] {
            p.text(at + by, Align2::CENTER_CENTER, name, font.clone(), Color32::from_black_alpha(110));
        }
        p.text(at, Align2::CENTER_CENTER, name, font, Color32::WHITE);
    }
}

pub(crate) fn plus(a: &RigPush, b: &RigPush) -> RigPush {
    RigPush {
        right: a.right + b.right,
        up: a.up + b.up,
        ahead: a.ahead + b.ahead,
        turn: a.turn + b.turn,
        tilt: a.tilt + b.tilt,
        roll: a.roll + b.roll,
    }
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

    fn ball() -> Ball {
        Ball { center: pos2(500.0, 400.0), size: 120.0, ..Default::default() }
    }

    #[test]
    fn every_arrow_can_be_pressed_and_does_its_own_thing() {
        let mut b = ball();
        for i in 0..PARTS.len() {
            let at = b.part_at(i);
            assert_eq!(b.hit(at), Some(Zone::Button(i)), "第 {i} 支");
            assert!(b.rect().contains(at));
            b.touched(Zone::Button(i), Touched::Press(at));
            assert_eq!(b.push(), PARTS[i].push);
            b.touched(Zone::Button(i), Touched::Release);
            assert_eq!(b.push(), STILL);
        }
    }

    #[test]
    fn the_middle_is_left_to_the_view_cube() {
        let b = ball();
        assert_eq!(b.hit(b.center), None);
        assert_eq!(b.hit(b.center + vec2(b.size * 2.0, 0.0)), None);
        assert_eq!(Ball::default().hit(Pos2::ZERO), None, "沒顯示時按不到");
    }

    #[test]
    fn two_fingers_go_diagonally_and_opposites_cancel() {
        let mut b = ball();
        b.touched(Zone::Button(0), Touched::Press(Pos2::ZERO));
        b.touched(Zone::Button(4), Touched::Press(Pos2::ZERO));
        assert_eq!(b.push(), RigPush { right: 1.0, ahead: 1.0, ..STILL });
        b.touched(Zone::Button(1), Touched::Press(Pos2::ZERO));
        assert_eq!(b.push().right, 0.0);
        b.hide();
        assert_eq!(b.push(), STILL);
    }

    #[test]
    fn forward_goes_into_the_picture_and_back_comes_out() {
        let b = ball();
        let (ahead, back) = (b.project(Vec3::NEG_Z).1, b.project(Vec3::Z).1);
        assert!(ahead < 0.9 && back > 1.1, "近大遠小：{ahead} {back}");
    }
}
