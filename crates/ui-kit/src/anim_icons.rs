//! 動畫工具列與「互動」的線條圖示（向量繪製，不在圖集裡）。
//!
//! 座標以 24×24 的格子為準，繪製時等比縮放到指定矩形。

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

const GRID: f32 = 24.0;
const NAVY: Color32 = Color32::from_rgb(29, 58, 95);
const BLUE: Color32 = Color32::from_rgb(106, 169, 224);
const RED: Color32 = Color32::from_rgb(217, 45, 32);

type P = (f32, f32);

enum Mark {
    /// 折線。
    Line(&'static [P]),
    /// 圓弧：圓心、半徑、起訖角度（度，順時針為正）。
    Arc(P, f32, f32, f32),
    /// 三次貝茲曲線。
    Curve([P; 4]),
    /// 填色凸多邊形。
    Fill(&'static [P], Color32),
    /// 有顏色的折線。
    Tinted(&'static [P], Color32),
    Disc(P, f32, Color32),
}

use Mark::{Arc, Curve, Disc, Fill, Line, Tinted};

const MOVE: &[Mark] = &[Line(&[(4., 12.), (20., 12.)]), Line(&[(14., 6.), (20., 12.), (14., 18.)])];
const ROTATE: &[Mark] = &[Arc((12., 12.), 8., -15., -346.), Line(&[(20., 5.), (20., 10.), (15., 10.)])];
const PATH: &[Mark] = &[
    Curve([(5., 19.), (14., 19.), (9., 5.), (19., 5.)]),
    Disc((4., 19.), 2.4, NAVY),
    Disc((20., 5.), 2.4, NAVY),
];
const EXPLODE: &[Mark] = &[
    Line(&[(9.5, 9.5), (14.5, 9.5), (14.5, 14.5), (9.5, 14.5), (9.5, 9.5)]),
    Line(&[(7., 7.), (3., 3.)]),
    Line(&[(3., 7.), (3., 3.), (7., 3.)]),
    Line(&[(17., 7.), (21., 3.)]),
    Line(&[(17., 3.), (21., 3.), (21., 7.)]),
    Line(&[(7., 17.), (3., 21.)]),
    Line(&[(3., 17.), (3., 21.), (7., 21.)]),
    Line(&[(17., 17.), (21., 21.)]),
    Line(&[(21., 17.), (21., 21.), (17., 21.)]),
];
const PHYSICS: &[Mark] = &[
    Line(&[(12., 3.), (12., 15.)]),
    Line(&[(7., 10.), (12., 15.), (17., 10.)]),
    Line(&[(4., 20.), (20., 20.)]),
];
const RECORD: &[Mark] = &[Disc((12., 12.), 8., RED)];
const APPEND: &[Mark] = &[
    Disc((8., 12.), 6., RED),
    Line(&[(19., 8.), (19., 16.)]),
    Line(&[(15.5, 12.), (22.5, 12.)]),
];
const STOP: &[Mark] = &[Fill(&[(5., 5.), (19., 5.), (19., 19.), (5., 19.)], RED)];
const CANCEL: &[Mark] = &[Line(&[(6., 6.), (18., 18.)]), Line(&[(18., 6.), (6., 18.)])];
const HOME: &[Mark] = &[
    Line(&[(5., 5.), (5., 19.)]),
    Line(&[(19., 5.5), (19., 18.5), (9., 12.), (19., 5.5)]),
];
const PLAY: &[Mark] = &[Fill(&[(6.5, 4.), (20., 12.), (6.5, 20.)], NAVY)];
const PAUSE: &[Mark] = &[
    Fill(&[(5.75, 5.), (10.25, 5.), (10.25, 19.), (5.75, 19.)], NAVY),
    Fill(&[(13.75, 5.), (18.25, 5.), (18.25, 19.), (13.75, 19.)], NAVY),
];
const ONCE: &[Mark] = &[
    Line(&[(3., 12.), (17., 12.)]),
    Line(&[(12., 7.), (17., 12.), (12., 17.)]),
    Line(&[(21., 5.), (21., 19.)]),
];
const LOOP: &[Mark] = &[
    Line(&[(17., 3.), (20.5, 6.5), (17., 10.)]),
    Line(&[(20., 6.5), (8., 6.5)]),
    Arc((8., 10.5), 4., -90., -180.),
    Line(&[(7., 14.), (3.5, 17.5), (7., 21.)]),
    Line(&[(4., 17.5), (16., 17.5)]),
    Arc((16., 13.5), 4., 90., 0.),
];
const PINGPONG: &[Mark] = &[
    Line(&[(3., 12.), (21., 12.)]),
    Line(&[(7., 7.5), (3., 12.), (7., 16.5)]),
    Line(&[(17., 7.5), (21., 12.), (17., 16.5)]),
];
const CHECK: &[Mark] = &[
    Fill(&[(10., 8.), (14., 8.), (14., 14.), (10., 14.)], RED),
    Line(&[(3., 8.), (14., 8.), (14., 19.), (3., 19.), (3., 8.)]),
    Tinted(&[(10., 3.), (21., 3.), (21., 14.), (10., 14.), (10., 3.)], RED),
];
const TOUCH: &[Mark] = &[
    Line(&[(2., 12.), (12., 12.)]),
    Line(&[(8., 8.), (12., 12.), (8., 16.)]),
    Line(&[(16., 4.), (16., 20.)]),
    Line(&[(20.5, 4.), (20.5, 20.)]),
];
const EXPORT: &[Mark] = &[
    Line(&[(12., 15.), (12., 3.)]),
    Line(&[(7.5, 7.5), (12., 3.), (16.5, 7.5)]),
    Line(&[(4., 13.), (4., 20.), (20., 20.), (20., 13.)]),
];
/// 白色勾，用在綠底的「完成動畫」。
const DONE: &[Mark] = &[Tinted(&[(4., 12.5), (9.5, 18.), (20., 6.5)], Color32::WHITE)];

/// 「互動」：鉸鏈上的門片與拖動的弧線箭頭。
const INTERACT: &[Mark] = &[
    Fill(&[(6., 5.), (13., 8.), (13., 20.), (6., 17.)], BLUE),
    Line(&[(6., 5.), (13., 8.), (13., 20.), (6., 17.), (6., 5.)]),
    Tinted(&[(4., 3.), (4., 21.)], NAVY),
    Curve([(16., 17.), (20., 15.), (21., 10.), (18., 6.)]),
    Tinted(&[(17.5, 10.), (17.5, 5.5), (21.8, 6.5)], NAVY),
];
/// 「節點」：中心圓點、三支軸與一段圓環。
const NODE: &[Mark] = &[
    Tinted(&[(11., 14.), (11., 3.), (8.5, 5.5)], Color32::from_rgb(38, 97, 224)),
    Tinted(&[(11., 14.), (21., 17.5), (17.5, 18.8)], RED),
    Tinted(&[(11., 14.), (3., 20.), (6.8, 20.)], Color32::from_rgb(33, 150, 70)),
    Arc((11., 14.), 7., -70., 5.),
    Disc((11., 14.), 3., Color32::from_rgb(243, 130, 44)),
];
/// 「沿路徑／面移動」：彎曲的路徑、路徑上的方塊與前進的箭頭。
const TRACK: &[Mark] = &[
    Curve([(3., 19.), (9., 21.), (10., 7.), (20., 6.)]),
    Tinted(&[(16.5, 2.8), (20.5, 6.), (16.8, 9.5)], NAVY),
    Fill(&[(5., 9.), (12., 9.), (12., 16.), (5., 16.)], BLUE),
    Line(&[(5., 9.), (12., 9.), (12., 16.), (5., 16.), (5., 9.)]),
];

/// 「互動積木」：事件、動作與裡面包著的一塊。
const BLOCKS: &[Mark] = &[
    Fill(&[(4., 4.), (17., 4.), (17., 9.), (4., 9.)], Color32::from_rgb(243, 180, 60)),
    Line(&[(4., 4.), (17., 4.), (17., 9.), (4., 9.), (4., 4.)]),
    Fill(&[(4., 9.), (20., 9.), (20., 14.), (4., 14.)], BLUE),
    Line(&[(4., 9.), (20., 9.), (20., 14.), (4., 14.), (4., 9.)]),
    Line(&[(4., 14.), (4., 20.), (15., 20.), (15., 14.)]),
];

/// 「鏡頭」：攝影機機身、鏡頭與上方的兩個片盤。
const CAMERA: &[Mark] = &[
    Fill(&[(3., 10.), (15., 10.), (15., 20.), (3., 20.)], BLUE),
    Line(&[(3., 10.), (15., 10.), (15., 20.), (3., 20.), (3., 10.)]),
    Tinted(&[(15., 14.), (21., 11.), (21., 19.), (15., 16.)], NAVY),
    Disc((6.5, 6.5), 2.8, Color32::from_rgb(243, 130, 44)),
    Disc((12., 6.5), 2.8, Color32::from_rgb(243, 180, 60)),
];

/// 「場景」：兩張疊著的畫面，前面那張有遠山。
const SCENES: &[Mark] = &[
    Line(&[(7., 8.), (7., 4.), (21., 4.), (21., 15.), (17., 15.)]),
    Fill(&[(3., 8.), (17., 8.), (17., 20.), (3., 20.)], Color32::from_rgb(214, 232, 248)),
    Fill(&[(4., 19.), (8.5, 12.5), (13., 19.)], BLUE),
    Disc((13., 11.8), 1.6, Color32::from_rgb(243, 180, 60)),
    Line(&[(3., 8.), (17., 8.), (17., 20.), (3., 20.), (3., 8.)]),
];

/// 「出入口」：一扇開著的門與走進去的箭頭。
const PLACES: &[Mark] = &[
    Fill(&[(11., 3.), (20., 3.), (20., 21.), (11., 21.)], Color32::from_rgb(214, 232, 248)),
    Line(&[(11., 8.), (11., 3.), (20., 3.), (20., 21.), (11., 21.), (11., 16.)]),
    Tinted(&[(3., 12.), (15., 12.)], Color32::from_rgb(33, 150, 70)),
    Tinted(&[(11.5, 8.5), (15.5, 12.), (11.5, 15.5)], Color32::from_rgb(33, 150, 70)),
];

/// 「解說」：一塊說明板，下面是目前這一步與後面幾步。
const GUIDE: &[Mark] = &[
    Fill(&[(3., 4.), (21., 4.), (21., 15.), (3., 15.)], Color32::from_rgb(255, 243, 205)),
    Line(&[(3., 4.), (21., 4.), (21., 15.), (3., 15.), (3., 4.)]),
    Line(&[(6.5, 8.), (17.5, 8.)]),
    Line(&[(6.5, 11.5), (13.5, 11.5)]),
    Disc((7., 19.5), 1.8, Color32::from_rgb(243, 130, 44)),
    Disc((12., 19.5), 1.3, BLUE),
    Disc((17., 19.5), 1.3, BLUE),
];

/// 「人物」：抬起一隻手的人。
const FIGURE: &[Mark] = &[
    Disc((12., 5.), 2.8, Color32::from_rgb(243, 180, 60)),
    Line(&[(12., 8.5), (12., 15.)]),
    Line(&[(6., 14.), (12., 10.), (17., 9.), (19.5, 4.5)]),
    Line(&[(7.5, 21.), (12., 15.), (16.5, 21.)]),
    Disc((12., 10.), 1.3, BLUE),
    Disc((12., 15.), 1.3, BLUE),
];

const PLASTER: Color32 = Color32::from_rgb(222, 213, 192);

/// 「牆」：轉角相接的兩面牆。
const WALL: &[Mark] = &[
    Fill(&[(3., 9.), (12., 5.), (12., 15.), (3., 19.)], PLASTER),
    Fill(&[(12., 5.), (21., 9.), (21., 19.), (12., 15.)], Color32::from_rgb(190, 178, 152)),
    Line(&[(3., 9.), (12., 5.), (21., 9.), (21., 19.), (12., 15.), (3., 19.), (3., 9.)]),
    Line(&[(12., 5.), (12., 15.)]),
];

/// 「樓板」：一塊平放的板。
const SLAB: &[Mark] = &[
    Fill(&[(3., 12.), (12., 7.), (21., 12.), (12., 17.)], PLASTER),
    Fill(&[(3., 12.), (12., 17.), (12., 20.), (3., 15.)], Color32::from_rgb(190, 178, 152)),
    Line(&[(3., 12.), (12., 7.), (21., 12.), (21., 15.), (12., 20.), (3., 15.), (3., 12.), (12., 17.), (21., 12.)]),
    Line(&[(12., 17.), (12., 20.)]),
];

const DOOR: &[Mark] = &[
    Fill(&[(6., 3.), (18., 3.), (18., 21.), (6., 21.)], Color32::from_rgb(201, 164, 116)),
    Line(&[(6., 21.), (6., 3.), (18., 3.), (18., 21.)]),
    Line(&[(3., 21.), (21., 21.)]),
    Disc((15., 12.5), 1.3, BLUE),
];

const WINDOW: &[Mark] = &[
    Fill(&[(4., 5.), (20., 5.), (20., 19.), (4., 19.)], Color32::from_rgb(190, 222, 243)),
    Line(&[(4., 5.), (20., 5.), (20., 19.), (4., 19.), (4., 5.)]),
    Line(&[(12., 5.), (12., 19.)]),
];

const STAIRS: &[Mark] = &[
    Fill(&[(3., 20.), (3., 16.), (8., 16.), (8., 12.), (13., 12.), (13., 8.), (18., 8.), (18., 4.), (21., 4.), (21., 20.)], PLASTER),
    Line(&[(3., 20.), (3., 16.), (8., 16.), (8., 12.), (13., 12.), (13., 8.), (18., 8.), (18., 4.), (21., 4.), (21., 20.), (3., 20.)]),
];

const ROOF: &[Mark] = &[
    Fill(&[(5., 11.), (19., 11.), (19., 20.), (5., 20.)], PLASTER),
    Line(&[(5., 11.), (5., 20.), (19., 20.), (19., 11.)]),
    Fill(&[(2., 12.), (12., 3.5), (22., 12.)], Color32::from_rgb(190, 92, 70)),
    Line(&[(2., 12.), (12., 3.5), (22., 12.), (2., 12.)]),
];

/// 「元件庫」：單人沙發與立燈的簡化輪廓。
const COMPONENTS: &[Mark] = &[
    Fill(&[(4., 11.), (16., 11.), (16., 18.), (4., 18.)], BLUE),
    Line(&[(4., 18.), (4., 11.), (16., 11.), (16., 18.), (4., 18.)]),
    Line(&[(5., 11.), (5., 7.), (15., 7.), (15., 11.)]),
    Line(&[(6., 18.), (6., 21.)]),
    Line(&[(14., 18.), (14., 21.)]),
    Line(&[(20., 6.), (20., 21.)]),
    Line(&[(18., 21.), (22., 21.)]),
    Fill(&[(17.5, 6.), (22.5, 6.), (21., 3.), (19., 3.)], Color32::from_rgb(243, 180, 60)),
    Line(&[(17.5, 6.), (22.5, 6.), (21., 3.), (19., 3.), (17.5, 6.)]),
];

const ICONS: &[(&str, &[Mark])] = &[
    ("components", COMPONENTS),
    ("stairs", STAIRS),
    ("roof", ROOF),
    ("wall", WALL),
    ("slab", SLAB),
    ("door", DOOR),
    ("window", WINDOW),
    ("figure", FIGURE),
    ("guide", GUIDE),
    ("camera", CAMERA),
    ("scenes", SCENES),
    ("places", PLACES),
    ("blocks", BLOCKS),
    ("interact", INTERACT),
    ("node", NODE),
    ("track", TRACK),
    ("anim-move", MOVE),
    ("anim-rotate", ROTATE),
    ("anim-path", PATH),
    ("anim-explode", EXPLODE),
    ("anim-physics", PHYSICS),
    ("anim-record", RECORD),
    ("anim-append", APPEND),
    ("anim-stop", STOP),
    ("anim-cancel", CANCEL),
    ("anim-home", HOME),
    ("anim-play", PLAY),
    ("anim-pause", PAUSE),
    ("anim-once", ONCE),
    ("anim-loop", LOOP),
    ("anim-pingpong", PINGPONG),
    ("anim-check", CHECK),
    ("anim-touch", TOUCH),
    ("anim-export", EXPORT),
    ("anim-done", DONE),
];

/// 折線化後的點，仍在 24 格座標。
fn arc_points(c: P, r: f32, from: f32, to: f32) -> Vec<P> {
    const STEPS: usize = 28;
    (0..=STEPS)
        .map(|i| {
            let a = (from + (to - from) * i as f32 / STEPS as f32).to_radians();
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        })
        .collect()
}

fn curve_points(p: &[P; 4]) -> Vec<P> {
    const STEPS: usize = 20;
    (0..=STEPS)
        .map(|i| {
            let t = i as f32 / STEPS as f32;
            let s = 1.0 - t;
            let w = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            let sum = |f: fn(&P) -> f32| p.iter().zip(w).map(|(q, w)| f(q) * w).sum::<f32>();
            (sum(|q| q.0), sum(|q| q.1))
        })
        .collect()
}

/// 是動畫圖示就畫出來並回傳 true。
pub(crate) fn paint(painter: &Painter, rect: Rect, name: &str, alpha: f32) -> bool {
    let Some((_, marks)) = ICONS.iter().find(|(n, _)| *n == name) else {
        return false;
    };
    let k = rect.width().min(rect.height()) / GRID;
    let at = |p: &P| pos2(rect.left() + p.0 * k, rect.top() + p.1 * k);
    let line = |pts: &[P], color: Color32| {
        let pts: Vec<Pos2> = pts.iter().map(at).collect();
        let stroke = Stroke::new((2.0 * k).max(1.5), color.gamma_multiply(alpha));
        painter.add(Shape::line(pts, stroke));
    };
    for mark in *marks {
        match mark {
            Line(pts) => line(pts, NAVY),
            Tinted(pts, color) => line(pts, *color),
            Arc(c, r, from, to) => line(&arc_points(*c, *r, *from, *to), NAVY),
            Curve(p) => line(&curve_points(p), NAVY),
            Fill(pts, color) => {
                let pts = pts.iter().map(at).collect();
                painter.add(Shape::convex_polygon(pts, color.gamma_multiply(alpha), Stroke::NONE));
            }
            Disc(c, r, color) => {
                painter.circle_filled(at(c), r * k, color.gamma_multiply(alpha));
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_stay_inside_the_grid() {
        for (name, marks) in ICONS {
            assert!(!marks.is_empty(), "{name} 沒有內容");
            for mark in *marks {
                let pts = match mark {
                    Line(p) | Tinted(p, _) | Fill(p, _) => p.to_vec(),
                    Arc(c, r, from, to) => arc_points(*c, *r, *from, *to),
                    Curve(p) => curve_points(p),
                    Disc(c, r, _) => vec![(c.0 - r, c.1 - r), (c.0 + r, c.1 + r)],
                };
                for (x, y) in pts {
                    let inside = (1.0..=23.0).contains(&x) && (1.0..=23.0).contains(&y);
                    assert!(inside, "{name} 的 ({x}, {y}) 太靠近或超出邊界");
                }
            }
        }
    }

    #[test]
    fn names_are_unique() {
        let names: std::collections::HashSet<_> = ICONS.iter().map(|(n, _)| n).collect();
        assert_eq!(names.len(), ICONS.len());
    }

    #[test]
    fn unknown_name_falls_back_to_the_sheet() {
        egui::__run_test_ui(|ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(24.0, 24.0));
            assert!(!paint(ui.painter(), rect, "move", 1.0));
            assert!(paint(ui.painter(), rect, "anim-move", 1.0));
        });
    }
}
