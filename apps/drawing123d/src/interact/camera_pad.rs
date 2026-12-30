//! 鏡頭控制球：中間是視角方塊，四周是按住就一直動的立體箭頭。
//!
//! 直的箭頭移動：上下左右平放成十字，「前」在右上、「後」在右下。彎的箭頭轉動，平常收起來，
//! 因為拖曳方塊就能轉；左下角的圓鈕打開它們。

use crate::blocks::pad::{Touched, Zone};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use geom::interact::RigPush;
use glam::Vec3;
use std::f32::consts::{FRAC_1_SQRT_2, TAU};

/// 以下長度都是控制球大小的倍數。眼睛離中心多遠，決定近大遠小的程度。
const EYE: f32 = 4.2;
/// 直箭頭：桿子從哪裡開始、頭從哪裡到哪裡、名稱放哪裡。
const SHAFT: f32 = 0.41;
const HEAD: f32 = 0.7;
const TIP: f32 = 1.04;
const LABEL: f32 = 0.83;
/// 彎箭頭：離中心多遠，以及頭從幾度（弧度）開始、多長。
const RING: f32 = 0.55;
const SPAN: f32 = 1.0;
const POINT: f32 = 0.3;
/// 手指離直箭頭、彎箭頭多近算按到。
const NEAR: f32 = 0.17;
const NEAR_ARC: f32 = 0.11;
/// 中間方塊的框，以及整個控制球（一半）。
const CUBE: f32 = 0.4;
const REACH: f32 = 1.12;

const RED: Color32 = Color32::from_rgb(219, 58, 50);
const BLUE: Color32 = Color32::from_rgb(42, 98, 223);
const GREEN: Color32 = Color32::from_rgb(33, 158, 64);
const PRESSED: Color32 = Color32::from_rgb(245, 163, 0);
const ACCENT: Color32 = Color32::from_rgb(26, 95, 180);

/// 箭頭的樣子；x 往右、y 往上、z 朝自己。
#[derive(Clone, Copy)]
enum Form {
    /// 朝哪個方向。
    Straight(Vec3),
    /// 從 `from` 往 `toward` 彎過去，`long` 是長度的倍數。
    Curved { from: Vec3, toward: Vec3, long: f32 },
}

struct Key {
    form: Form,
    color: Color32,
    push: RigPush,
}

const STILL: RigPush = RigPush { right: 0.0, up: 0.0, ahead: 0.0, roll: 0.0, turn: 0.0, tilt: 0.0 };

const fn go(way: Vec3, color: Color32, push: RigPush) -> Key {
    Key { form: Form::Straight(way), color, push }
}

const fn spin(from: Vec3, toward: Vec3, long: f32, color: Color32, push: RigPush) -> Key {
    Key { form: Form::Curved { from, toward, long }, color, push }
}

/// 右、左、上、下、前、後有名稱，順序相同；再來是左歪、右歪、往右轉、往左轉、往上轉、往下轉。
static KEYS: [Key; SWITCH] = [
    go(Vec3::X, RED, RigPush { right: 1.0, ..STILL }),
    go(Vec3::NEG_X, RED, RigPush { right: -1.0, ..STILL }),
    go(Vec3::Y, BLUE, RigPush { up: 1.0, ..STILL }),
    go(Vec3::NEG_Y, BLUE, RigPush { up: -1.0, ..STILL }),
    go(Vec3::new(D, D, 0.0), GREEN, RigPush { ahead: 1.0, ..STILL }),
    go(Vec3::new(D, -D, 0.0), GREEN, RigPush { ahead: -1.0, ..STILL }),
    spin(TOP, Vec3::NEG_X, 0.62, GREEN, RigPush { roll: -1.0, ..STILL }),
    spin(TOP, Vec3::X, 0.62, GREEN, RigPush { roll: 1.0, ..STILL }),
    spin(LOW, Vec3::X, 1.0, BLUE, RigPush { turn: 1.0, ..STILL }),
    spin(LOW, Vec3::NEG_X, 1.0, BLUE, RigPush { turn: -1.0, ..STILL }),
    spin(SIDE, Vec3::Y, 0.8, RED, RigPush { tilt: 1.0, ..STILL }),
    spin(SIDE, Vec3::NEG_Y, 0.8, RED, RigPush { tilt: -1.0, ..STILL }),
];
const D: f32 = FRAC_1_SQRT_2;
/// 彎箭頭從哪裡開始：歪斜在上面，左右轉在下面，上下轉在左邊；都比直箭頭靠近眼睛一點。
const TOP: Vec3 = Vec3::new(0.0, 0.95, 0.31);
const LOW: Vec3 = Vec3::new(0.0, -0.5, 0.2);
const SIDE: Vec3 = Vec3::new(-0.6, 0.0, 0.2);
/// 開關彎箭頭的圓鈕，編號接在箭頭後面。
const SWITCH: usize = 12;
const SWITCH_AT: Vec2 = vec2(-0.72, 0.72);
const SWITCH_SIZE: f32 = 0.19;
pub(crate) const NAMED: usize = 6;

/// 投影到畫面；以中心為原點、y 往下。
fn project(p: Vec3) -> Vec2 {
    vec2(p.x, -p.y) * (EYE / (EYE - p.z))
}

/// 立體表面的一小片。
struct Facet {
    corners: Vec<Vec3>,
    normal: Vec3,
    color: Color32,
}

/// 圓台的一端：中心與半徑。
type End = (Vec3, f32);

/// 從 `a` 到 `b` 的圓台；`cap` 時封住 `a` 那一端。
fn tube(out: &mut Vec<Facet>, a: End, b: End, sides: usize, color: Color32, cap: bool) {
    let long = (b.0 - a.0).length().max(1e-6);
    let way = (b.0 - a.0) / long;
    let u = way.cross(if way.y.abs() > 0.8 { Vec3::X } else { Vec3::Y }).normalize();
    let w = way.cross(u);
    let round = |i: f32| {
        let (sin, cos) = (i / sides as f32 * TAU).sin_cos();
        u * cos + w * sin
    };
    let at = |end: &End, i: usize| end.0 + round(i as f32) * end.1;
    for i in 0..sides {
        let normal = (round(i as f32 + 0.5) + way * ((a.1 - b.1) / long)).normalize();
        out.push(Facet { corners: vec![at(&a, i), at(&a, i + 1), at(&b, i + 1), at(&b, i)], normal, color });
    }
    if cap {
        out.push(Facet { corners: (0..sides).map(|i| at(&a, i)).collect(), normal: -way, color });
    }
}

impl Form {
    /// 直箭頭上離中心 `t` 的點，或彎箭頭轉了 `t` 的點。
    fn at(&self, t: f32) -> Vec3 {
        match self {
            Form::Straight(way) => *way * t,
            Form::Curved { from, toward, long } => {
                let (sin, cos) = (t * long).sin_cos();
                (*from * cos + *toward * sin) * RING
            }
        }
    }

    /// 手指按得到的範圍與多近。
    fn touch(&self) -> (std::ops::RangeInclusive<f32>, f32) {
        match self {
            Form::Straight(_) => (HEAD + 0.06..=1.0, NEAR),
            Form::Curved { .. } => (0.3..=SPAN + POINT * 0.8, NEAR_ARC),
        }
    }

    /// 離這個位置多遠；1 是剛好按得到的邊緣。
    fn far(&self, p: Vec2) -> f32 {
        let (range, near) = self.touch();
        let steps = 12.0;
        let spots = (0..=12).map(|i| range.start() + (range.end() - range.start()) * i as f32 / steps);
        spots.map(|t| (p - project(self.at(t))).length() / near).fold(f32::INFINITY, f32::min)
    }

    /// `sink` 是按下去時往中心縮多少。
    fn build(&self, out: &mut Vec<Facet>, color: Color32, sink: f32) {
        match self {
            Form::Straight(way) => {
                // 斜的兩個離方塊的角遠一點
                let shaft = if way.x * way.y == 0.0 { SHAFT } else { SHAFT + 0.15 };
                let (neck, tip) = (HEAD - sink, TIP - sink);
                tube(out, (self.at(shaft), 0.05), (self.at(neck + 0.02), 0.05), 14, color, false);
                tube(out, (self.at(neck), 0.165), (self.at(tip), 0.004), 22, color, true);
            }
            Form::Curved { .. } => {
                let steps = 12;
                let at = |i: usize| self.at(SPAN * i as f32 / steps as f32);
                (0..steps).for_each(|i| tube(out, (at(i), 0.022), (at(i + 1), 0.022), 10, color, false));
                tube(out, (self.at(SPAN), 0.082), (self.at(SPAN + POINT), 0.003), 16, color, true);
            }
        }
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
pub(crate) struct CameraPad {
    pub(crate) center: Pos2,
    /// 沒顯示時是 0。
    pub(crate) size: f32,
    /// 彎箭頭打開了。
    turns: bool,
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
        if self.turns { &KEYS } else { &KEYS[..NAMED] }
    }

    /// 這個位置按到哪個箭頭或圓鈕。直的和彎的疊在一起時算直的，其餘取比較近的。
    pub(crate) fn hit(&self, at: Pos2) -> Option<Zone> {
        if self.size <= 0.0 {
            return None;
        }
        let p = (at - self.center) / self.size;
        if (p - SWITCH_AT).length() < SWITCH_SIZE * 1.15 {
            return Some(Zone::Button(SWITCH));
        }
        let nearest = |keys: &[Key]| {
            let far = keys.iter().enumerate().map(|(i, k)| (i, k.form.far(p)));
            far.filter(|(_, d)| *d < 1.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
        };
        let (straight, curved) = self.keys().split_at(NAMED);
        nearest(straight).or_else(|| nearest(curved).map(|i| i + NAMED)).map(Zone::Button)
    }

    pub(crate) fn touched(&mut self, zone: Zone, what: Touched) {
        let Zone::Button(i) = zone else { return };
        match what {
            Touched::Press(_) if i == SWITCH => {
                self.turns = !self.turns;
                // 收起來時還按著的彎箭頭要停下
                let shown = self.keys().len();
                self.held.retain(|h| *h < shown);
            }
            Touched::Press(_) => self.held.push(i),
            Touched::Move(_) => {}
            Touched::Release => self.held.retain(|h| *h != i),
        }
    }

    /// 按著的箭頭合起來。
    pub(crate) fn push(&self) -> RigPush {
        self.held.iter().filter_map(|i| KEYS.get(*i)).fold(STILL, |sum, key| plus(&sum, &key.push))
    }

    /// 箭頭在畫面上的位置，測試按它用。
    #[cfg(test)]
    pub(crate) fn key_at(&self, i: usize) -> Pos2 {
        match KEYS.get(i) {
            Some(key) => self.place(key.form.at(if i < NAMED { LABEL } else { 0.7 })),
            None => self.center + SWITCH_AT * self.size,
        }
    }

    fn place(&self, p: Vec3) -> Pos2 {
        self.center + project(p) * self.size
    }

    /// 方塊後面的底，先畫。
    pub(crate) fn paint_back(&self, p: &Painter) {
        p.circle_filled(self.center, self.size * 1.1, Color32::from_white_alpha(140));
    }

    pub(crate) fn paint(&self, p: &Painter, hover: Option<Pos2>, names: &[&str; NAMED], switch: &str) {
        let hover = hover.and_then(|at| self.hit(at));
        let mut facets = Vec::new();
        for (i, key) in self.keys().iter().enumerate() {
            let held = self.held.contains(&i);
            let color = match (held, hover == Some(Zone::Button(i))) {
                (true, _) => PRESSED,
                (_, true) => shade(key.color, 1.22),
                _ => key.color,
            };
            key.form.build(&mut facets, color, if held { 0.05 } else { 0.0 });
        }
        self.paint_facets(p, facets);
        for (key, name) in KEYS.iter().zip(names) {
            self.paint_name(p, key.form.at(LABEL), name);
        }
        self.paint_switch(p, hover == Some(Zone::Button(SWITCH)), switch);
    }

    fn paint_switch(&self, p: &Painter, hover: bool, name: &str) {
        let (at, radius) = (self.center + SWITCH_AT * self.size, SWITCH_SIZE * self.size);
        let (fill, text) = if self.turns { (ACCENT, Color32::WHITE) } else { (Color32::WHITE, ACCENT) };
        p.circle(at, radius, fill, Stroke::new(1.8, if hover { PRESSED } else { ACCENT }));
        p.text(at, Align2::CENTER_CENTER, name, FontId::proportional(self.size * 0.125), text);
    }

    /// 背對眼睛的不畫，其餘遠的先畫。
    fn paint_facets(&self, p: &Painter, facets: Vec<Facet>) {
        let light = Vec3::new(-0.45, 0.75, 0.6).normalize();
        let mut order: Vec<(f32, Shape)> = Vec::new();
        for f in facets {
            let middle = f.corners.iter().sum::<Vec3>() / f.corners.len() as f32;
            if f.normal.dot(Vec3::Z * EYE - middle) <= 0.0 {
                continue;
            }
            let color = shade(f.color, 0.55 + 0.75 * f.normal.dot(light).max(0.0));
            let corners = f.corners.iter().map(|c| self.place(*c)).collect();
            order.push((middle.z, Shape::convex_polygon(corners, color, Stroke::new(0.7, color))));
        }
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        p.extend(order.into_iter().map(|(_, shape)| shape));
    }

    fn paint_name(&self, p: &Painter, at: Vec3, name: &str) {
        let wide = if name.chars().count() > 1 { 0.085 } else { 0.145 };
        let font = FontId::proportional(self.size * wide);
        let at = self.place(at);
        for by in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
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
        roll: a.roll + b.roll,
        turn: a.turn + b.turn,
        tilt: a.tilt + b.tilt,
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

    /// 彎箭頭已經打開。
    fn pad() -> CameraPad {
        CameraPad { center: pos2(500.0, 400.0), size: 120.0, turns: true, ..Default::default() }
    }

    #[test]
    fn every_arrow_can_be_pressed_and_does_its_own_thing() {
        let mut b = pad();
        for (i, key) in KEYS.iter().enumerate() {
            let at = b.key_at(i);
            assert_eq!(b.hit(at), Some(Zone::Button(i)), "第 {i} 個");
            let mut facets = Vec::new();
            key.form.build(&mut facets, key.color, 0.0);
            let inside = facets.iter().flat_map(|f| &f.corners).all(|c| b.rect().contains(b.place(*c)));
            assert!(inside, "第 {i} 個超出範圍");
            b.touched(Zone::Button(i), Touched::Press(at));
            assert_eq!(b.push(), key.push);
            b.touched(Zone::Button(i), Touched::Release);
            assert_eq!(b.push(), STILL);
        }
    }

    #[test]
    fn curved_arrows_stay_away_until_the_switch_is_pressed() {
        let mut b = CameraPad { turns: false, ..pad() };
        let turning = KEYS[8].push;
        let press = |b: &mut CameraPad, i| {
            let at = b.key_at(i);
            if let Some(zone) = b.hit(at) {
                b.touched(zone, Touched::Press(at));
            }
        };
        press(&mut b, 8);
        assert_eq!(b.push(), STILL);
        press(&mut b, SWITCH);
        assert_eq!(b.push(), STILL, "圓鈕本身不會動");
        press(&mut b, 8);
        assert_eq!(b.push(), turning);
        press(&mut b, SWITCH);
        assert_eq!(b.push(), STILL, "收起來就停");
    }

    #[test]
    fn the_middle_is_left_to_the_view_cube() {
        let b = CameraPad { turns: false, ..pad() };
        for by in [vec2(0.0, 0.0), vec2(0.28, 0.0), vec2(0.0, -0.28), vec2(0.25, 0.25), vec2(-0.25, -0.25)] {
            assert_eq!(b.hit(b.center + by * b.size), None, "{by:?}");
        }
        assert_eq!(pad().hit(b.center), None);
        assert_eq!(b.hit(b.center + vec2(b.size * 2.0, 0.0)), None);
        assert_eq!(CameraPad::default().hit(Pos2::ZERO), None, "沒顯示時按不到");
    }

    #[test]
    fn two_fingers_go_diagonally_and_opposites_cancel() {
        let mut b = pad();
        b.touched(Zone::Button(0), Touched::Press(Pos2::ZERO));
        b.touched(Zone::Button(4), Touched::Press(Pos2::ZERO));
        assert_eq!(b.push(), RigPush { right: 1.0, ahead: 1.0, ..STILL });
        b.touched(Zone::Button(1), Touched::Press(Pos2::ZERO));
        assert_eq!(b.push().right, 0.0);
        b.hide();
        assert_eq!(b.push(), STILL);
    }
}
