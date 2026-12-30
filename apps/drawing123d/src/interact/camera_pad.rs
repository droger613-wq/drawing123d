//! 鏡頭控制球：中間是視角方塊，四周是按住就一直動的立體箭頭。
//!
//! 上下左右平放成十字，「前」在右上往畫面裡面指、「後」在右下朝自己指。轉動直接拖曳方塊；左下角的圓鈕打開輸入角度的欄位。

use crate::blocks::pad::{Touched, Zone};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use geom::interact::RigPush;
use glam::Vec3;
use std::f32::consts::TAU;

/// 以下長度都是控制球大小的倍數。眼睛離中心多遠，決定近大遠小的程度。
const EYE: f32 = 4.2;
/// 箭頭是圓錐：底離中心多遠、多長、底的半徑、名稱離底多遠。
const NEAR: f32 = 0.38;
const LONG: f32 = 0.35;
/// 斜著擺的看起來會變短，做長一點。
const SLANTED: f32 = 0.42;
const ROUND: f32 = 0.165;
const LABEL: f32 = 0.13;
/// 往畫面裡面的方向：斜斜往右上遠去，才看得出前後。
const AWAY: Vec3 = Vec3::new(0.74, 0.48, -0.471);
/// 「前」「後」的中間離中心往右、往上下多遠。
const SIDE: f32 = 0.62;
const CORNER: f32 = 0.7;
/// 手指離圓錐多近也算按到。
const LOOSE: f32 = 0.03;
/// 中間方塊的框，以及整個控制球（一半）。
const CUBE: f32 = 0.4;
const REACH: f32 = 1.12;

const RED: Color32 = Color32::from_rgb(219, 58, 50);
const BLUE: Color32 = Color32::from_rgb(42, 98, 223);
const GREEN: Color32 = Color32::from_rgb(33, 158, 64);
const PRESSED: Color32 = Color32::from_rgb(245, 163, 0);
const ACCENT: Color32 = Color32::from_rgb(26, 95, 180);

/// 一個箭頭；x 往右、y 往上、z 朝自己。
struct Key {
    /// 圓錐底的中心，以及尖端朝哪裡。
    base: Vec3,
    way: Vec3,
    color: Color32,
    push: RigPush,
}

const STILL: RigPush = RigPush { right: 0.0, up: 0.0, ahead: 0.0 };

const fn key(base: Vec3, way: Vec3, color: Color32, push: RigPush) -> Key {
    Key { base, way, color, push }
}

/// 斜著擺的箭頭，中間在這個位置。
const fn slanted(x: f32, y: f32, k: f32, push: RigPush) -> Key {
    let half = k * SLANTED / 2.0;
    let base = Vec3::new(x - AWAY.x * half, y - AWAY.y * half, -AWAY.z * half);
    key(base, Vec3::new(AWAY.x * k, AWAY.y * k, AWAY.z * k), GREEN, push)
}

/// 名稱的順序相同。
static KEYS: [Key; SWITCH] = [
    key(Vec3::new(NEAR, 0.0, 0.0), Vec3::X, RED, RigPush { right: 1.0, ..STILL }),
    key(Vec3::new(-NEAR, 0.0, 0.0), Vec3::NEG_X, RED, RigPush { right: -1.0, ..STILL }),
    key(Vec3::new(0.0, NEAR, 0.0), Vec3::Y, BLUE, RigPush { up: 1.0, ..STILL }),
    key(Vec3::new(0.0, -NEAR, 0.0), Vec3::NEG_Y, BLUE, RigPush { up: -1.0, ..STILL }),
    slanted(SIDE, CORNER, 1.0, RigPush { ahead: 1.0, ..STILL }),
    slanted(SIDE, -CORNER, -1.0, RigPush { ahead: -1.0, ..STILL }),
];
/// 開關角度欄位的圓鈕，編號接在箭頭後面。
pub(crate) const SWITCH: usize = 6;
const SWITCH_AT: Vec2 = vec2(-0.72, 0.72);
const SWITCH_SIZE: f32 = 0.19;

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

impl Key {
    /// 沿著箭頭離底多遠的點。
    fn at(&self, along: f32) -> Vec3 {
        self.base + self.way * along
    }

    fn long(&self) -> f32 {
        if self.way.z == 0.0 { LONG } else { SLANTED }
    }

    /// 名稱放哪裡：「前」寫在看得到的圓底中間，「後」在圓錐寬的那一頭。
    fn label(&self) -> Vec3 {
        self.at(match self.way.z {
            z if z < 0.0 => 0.0,
            z if z > 0.0 => 0.08,
            _ => LABEL,
        })
    }

    fn has(&self, p: Vec2) -> bool {
        if self.way.z != 0.0 {
            return (p - project(self.at(SLANTED / 2.0))).length() <= ROUND + LOOSE * 2.0;
        }
        let off = Vec3::new(p.x, -p.y, 0.0) - self.base;
        let along = off.dot(self.way);
        (-LOOSE..=LONG + LOOSE).contains(&along) && (off - self.way * along).length() <= ROUND + LOOSE
    }

    /// `sink` 是按下去時往中心縮多少。
    fn build(&self, out: &mut Vec<Facet>, color: Color32, sink: f32) {
        const SIDES: usize = 24;
        let (base, tip) = (self.at(-sink), self.at(self.long() - sink));
        let u = self.way.cross(Vec3::Z).normalize();
        let w = self.way.cross(u);
        let round = |i: f32| {
            let (sin, cos) = (i / SIDES as f32 * TAU).sin_cos();
            u * cos + w * sin
        };
        let rim = |i: usize| base + round(i as f32) * ROUND;
        for i in 0..SIDES {
            let normal = (round(i as f32 + 0.5) + self.way * (ROUND / self.long())).normalize();
            out.push(Facet { corners: vec![rim(i), rim(i + 1), tip], normal, color });
        }
        out.push(Facet { corners: (0..SIDES).map(rim).collect(), normal: -self.way, color });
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
    /// 角度欄位打開了。
    pub(crate) turns: bool,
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

    /// 這個位置按到哪個箭頭或圓鈕。
    pub(crate) fn hit(&self, at: Pos2) -> Option<Zone> {
        if self.size <= 0.0 {
            return None;
        }
        let p = (at - self.center) / self.size;
        if (p - SWITCH_AT).length() < SWITCH_SIZE * 1.15 {
            return Some(Zone::Button(SWITCH));
        }
        KEYS.iter().position(|k| k.has(p)).map(Zone::Button)
    }

    pub(crate) fn touched(&mut self, zone: Zone, what: Touched) {
        let Zone::Button(i) = zone else { return };
        match what {
            Touched::Press(_) if i == SWITCH => self.turns = !self.turns,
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
            Some(key) => self.place(key.label()),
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

    pub(crate) fn paint(&self, p: &Painter, hover: Option<Pos2>, names: &[&str; SWITCH], switch: &str) {
        let hover = hover.and_then(|at| self.hit(at));
        let mut facets = Vec::new();
        for (i, key) in KEYS.iter().enumerate() {
            let held = self.held.contains(&i);
            let color = match (held, hover == Some(Zone::Button(i))) {
                (true, _) => PRESSED,
                (_, true) => shade(key.color, 1.22),
                _ => key.color,
            };
            key.build(&mut facets, color, if held { 0.04 } else { 0.0 });
        }
        self.paint_facets(p, facets);
        for (key, name) in KEYS.iter().zip(names) {
            self.paint_name(p, key.label(), name);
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
    RigPush { right: a.right + b.right, up: a.up + b.up, ahead: a.ahead + b.ahead }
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

    fn pad() -> CameraPad {
        CameraPad { center: pos2(500.0, 400.0), size: 120.0, ..Default::default() }
    }

    #[test]
    fn every_arrow_can_be_pressed_and_does_its_own_thing() {
        let mut b = pad();
        for (i, key) in KEYS.iter().enumerate() {
            let at = b.key_at(i);
            assert_eq!(b.hit(at), Some(Zone::Button(i)), "第 {i} 個");
            let mut facets = Vec::new();
            key.build(&mut facets, key.color, 0.0);
            let inside = facets.iter().flat_map(|f| &f.corners).all(|c| b.rect().contains(b.place(*c)));
            assert!(inside, "第 {i} 個超出範圍");
            b.touched(Zone::Button(i), Touched::Press(at));
            assert_eq!(b.push(), key.push);
            b.touched(Zone::Button(i), Touched::Release);
            assert_eq!(b.push(), STILL);
        }
    }

    #[test]
    fn the_round_button_only_opens_and_closes_the_angles() {
        let mut b = pad();
        let at = b.key_at(SWITCH);
        for open in [true, false] {
            assert_eq!(b.hit(at), Some(Zone::Button(SWITCH)));
            b.touched(Zone::Button(SWITCH), Touched::Press(at));
            b.touched(Zone::Button(SWITCH), Touched::Release);
            assert_eq!((b.turns, b.push()), (open, STILL));
        }
    }

    #[test]
    fn the_middle_is_left_to_the_view_cube() {
        let b = pad();
        for by in [vec2(0.0, 0.0), vec2(0.28, 0.0), vec2(0.0, -0.28), vec2(0.25, 0.25), vec2(-0.25, -0.25)] {
            assert_eq!(b.hit(b.center + by * b.size), None, "{by:?}");
        }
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
