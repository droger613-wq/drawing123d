//! 內建現成元件庫：門窗與家具的程式產生幾何定義（零外部模型檔）。
//!
//! 座標慣例：單位 mm、底面 `z = 0`、XY 置中、正面朝 `-Y`。
//! // shortcut: 家具以基本體組合群組呈現，不含可調參數（需改尺寸時可用縮放或雙擊進群組編輯）

use super::opening::OpeningKind;
use crate::{Geom, PrimKind, Transform};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComponentCategory {
    Openings,
    Living,
    Dining,
    Bedroom,
    Kitchen,
    Bath,
}

impl ComponentCategory {
    pub const ALL: [Self; 6] = [
        Self::Openings,
        Self::Living,
        Self::Dining,
        Self::Bedroom,
        Self::Kitchen,
        Self::Bath,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Openings => "panel.comp.cat_openings",
            Self::Living => "panel.comp.cat_living",
            Self::Dining => "panel.comp.cat_dining",
            Self::Bedroom => "panel.comp.cat_bedroom",
            Self::Kitchen => "panel.comp.cat_kitchen",
            Self::Bath => "panel.comp.cat_bath",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ComponentKind {
    Opening {
        kind: OpeningKind,
        w: f64,
        h: f64,
        sill: f64,
    },
    Furniture {
        size: [f64; 3],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComponentPart {
    pub geom: Geom,
    pub t: Transform,
    pub color: &'static str,
    pub mat: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentDef {
    pub id: &'static str,
    pub category: ComponentCategory,
    pub name_key: &'static str,
    pub default_name: &'static str,
    pub kind: ComponentKind,
}

const fn op_def(
    id: &'static str,
    name_key: &'static str,
    default_name: &'static str,
    kind: OpeningKind,
    w: f64,
    h: f64,
    sill: f64,
) -> ComponentDef {
    ComponentDef {
        id,
        category: ComponentCategory::Openings,
        name_key,
        default_name,
        kind: ComponentKind::Opening { kind, w, h, sill },
    }
}

const fn furn_def(
    id: &'static str,
    category: ComponentCategory,
    name_key: &'static str,
    default_name: &'static str,
    size: [f64; 3],
) -> ComponentDef {
    ComponentDef {
        id,
        category,
        name_key,
        default_name,
        kind: ComponentKind::Furniture { size },
    }
}

use ComponentCategory as C;
use OpeningKind::{Door, Window};

pub const COMPONENTS: &[ComponentDef] = &[
    // Openings (7)
    op_def("door_single", "panel.comp.item.door_single", "單開門", Door, 900.0, 2100.0, 0.0),
    op_def("door_double", "panel.comp.item.door_double", "雙開門", Door, 1500.0, 2100.0, 0.0),
    op_def("door_entry", "panel.comp.item.door_entry", "玄關大門", Door, 1050.0, 2200.0, 0.0),
    op_def("window_std", "panel.comp.item.window_std", "雙扇窗", Window, 1200.0, 1200.0, 900.0),
    op_def("window_small", "panel.comp.item.window_small", "單扇小窗", Window, 700.0, 1000.0, 1100.0),
    op_def("window_floor", "panel.comp.item.window_floor", "落地窗", Window, 2000.0, 2200.0, 0.0),
    op_def("window_high", "panel.comp.item.window_high", "高窗", Window, 800.0, 500.0, 1800.0),
    // Living (4)
    furn_def("sofa_3", C::Living, "panel.comp.item.sofa_3", "三人沙發", [2100.0, 850.0, 800.0]),
    furn_def("armchair", C::Living, "panel.comp.item.armchair", "單人沙發", [850.0, 820.0, 800.0]),
    furn_def("coffee_table", C::Living, "panel.comp.item.coffee_table", "茶几", [1100.0, 600.0, 420.0]),
    furn_def("tv_cabinet", C::Living, "panel.comp.item.tv_cabinet", "電視櫃", [1800.0, 420.0, 480.0]),
    // Dining (3)
    furn_def("dining_table", C::Dining, "panel.comp.item.dining_table", "餐桌", [1600.0, 900.0, 750.0]),
    furn_def("dining_chair", C::Dining, "panel.comp.item.dining_chair", "餐椅", [460.0, 480.0, 820.0]),
    furn_def("desk", C::Dining, "panel.comp.item.desk", "書桌", [1200.0, 600.0, 750.0]),
    // Bedroom (4)
    furn_def("bed_double", C::Bedroom, "panel.comp.item.bed_double", "雙人床", [1600.0, 2050.0, 1000.0]),
    furn_def("bed_single", C::Bedroom, "panel.comp.item.bed_single", "單人床", [1050.0, 2050.0, 950.0]),
    furn_def("wardrobe", C::Bedroom, "panel.comp.item.wardrobe", "衣櫃", [1200.0, 600.0, 2100.0]),
    furn_def("nightstand", C::Bedroom, "panel.comp.item.nightstand", "床頭櫃", [500.0, 420.0, 520.0]),
    // Kitchen (3)
    furn_def("kitchen_counter", C::Kitchen, "panel.comp.item.kitchen_counter", "流理台", [1800.0, 600.0, 850.0]),
    furn_def("fridge", C::Kitchen, "panel.comp.item.fridge", "冰箱", [700.0, 720.0, 1800.0]),
    furn_def("stove", C::Kitchen, "panel.comp.item.stove", "瓦斯爐台", [600.0, 600.0, 850.0]),
    // Bath (3)
    furn_def("toilet", C::Bath, "panel.comp.item.toilet", "馬桶", [400.0, 680.0, 760.0]),
    furn_def("vanity_sink", C::Bath, "panel.comp.item.vanity_sink", "洗手台", [750.0, 480.0, 820.0]),
    furn_def("bathtub", C::Bath, "panel.comp.item.bathtub", "浴缸", [1600.0, 750.0, 560.0]),
];

pub fn component(id: &str) -> Option<&'static ComponentDef> {
    COMPONENTS.iter().find(|c| c.id == id)
}

pub fn component_index(id: &str) -> Option<usize> {
    COMPONENTS.iter().position(|c| c.id == id)
}

pub fn component_parts(id: &str) -> Vec<ComponentPart> {
    match id {
        "sofa_3" => sofa(2100.0, 850.0, 800.0, 3),
        "armchair" => sofa(850.0, 820.0, 800.0, 1),
        "coffee_table" => table(1100.0, 600.0, 420.0, 35.0, 45.0, "wood-walnut", "#71492f", Some((960.0, 460.0, 150.0, 22.0))),
        "tv_cabinet" => tv_cabinet(),
        "dining_table" => table(1600.0, 900.0, 750.0, 40.0, 60.0, "wood-oak", "#c99a62", None),
        "dining_chair" => dining_chair(),
        "desk" => desk(),
        "bed_double" => bed(1600.0, 2050.0, 1000.0, 2),
        "bed_single" => bed(1050.0, 2050.0, 950.0, 1),
        "wardrobe" => wardrobe(),
        "nightstand" => nightstand(),
        "kitchen_counter" => kitchen_counter(),
        "fridge" => fridge(),
        "stove" => stove(),
        "toilet" => toilet(),
        "vanity_sink" => vanity_sink(),
        "bathtub" => bathtub(),
        _ => Vec::new(),
    }
}

fn box_part(size: [f64; 3], p: [f64; 3], color: &'static str, mat: Option<&'static str>) -> ComponentPart {
    let params = BTreeMap::from([
        ("w".to_owned(), size[0]),
        ("d".to_owned(), size[1]),
        ("h".to_owned(), size[2]),
    ]);
    ComponentPart {
        geom: Geom::Prim { kind: PrimKind::Box, params },
        t: Transform { p, ..Default::default() },
        color,
        mat,
    }
}

fn cyl_part(r: f64, h: f64, p: [f64; 3], color: &'static str, mat: Option<&'static str>) -> ComponentPart {
    let params = BTreeMap::from([("r".to_owned(), r), ("h".to_owned(), h)]);
    ComponentPart {
        geom: Geom::Prim { kind: PrimKind::Cylinder, params },
        t: Transform { p, ..Default::default() },
        color,
        mat,
    }
}

fn corner_legs(w: f64, d: f64, h: f64, leg: f64, inset: f64, color: &'static str, mat: Option<&'static str>) -> Vec<ComponentPart> {
    let dx = w / 2.0 - inset - leg / 2.0;
    let dy = d / 2.0 - inset - leg / 2.0;
    [[-dx, -dy], [dx, -dy], [-dx, dy], [dx, dy]]
        .into_iter()
        .map(|[x, y]| box_part([leg, leg, h], [x, y, 0.0], color, mat))
        .collect()
}

fn sofa(w: f64, d: f64, h: f64, seats: usize) -> Vec<ComponentPart> {
    let arm_w = 140.0;
    let back_d = 150.0;
    let leg_h = 100.0;
    let inner_w = w - 2.0 * arm_w;
    let seat_d = d - back_d;
    let seat_y = -back_d / 2.0;
    let fabric = "#6f7f90";
    let cushion = "#8595a6";
    let mut parts = corner_legs(w, d, leg_h, 45.0, 35.0, "#71492f", Some("wood-walnut"));
    parts.push(box_part([w, d, 160.0], [0.0, 0.0, leg_h], fabric, None));
    parts.push(box_part([w, back_d, h - leg_h], [0.0, d / 2.0 - back_d / 2.0, leg_h], fabric, None));
    for side in [-1.0, 1.0] {
        parts.push(box_part([arm_w, seat_d, 380.0], [side * (w / 2.0 - arm_w / 2.0), seat_y, leg_h + 160.0], fabric, None));
    }
    let gap = 12.0;
    let cw = (inner_w - gap * (seats + 1) as f64) / seats as f64;
    for i in 0..seats {
        let x = -inner_w / 2.0 + gap + cw / 2.0 + i as f64 * (cw + gap);
        parts.push(box_part([cw, seat_d - 20.0, 150.0], [x, seat_y, leg_h + 160.0], cushion, None));
        parts.push(box_part([cw, 130.0, 340.0], [x, d / 2.0 - back_d - 65.0, leg_h + 310.0], cushion, None));
    }
    parts
}

#[allow(clippy::too_many_arguments)]
fn table(
    w: f64,
    d: f64,
    h: f64,
    top_t: f64,
    leg: f64,
    mat: &'static str,
    color: &'static str,
    shelf: Option<(f64, f64, f64, f64)>,
) -> Vec<ComponentPart> {
    let mut parts = corner_legs(w, d, h - top_t, leg, 25.0, color, Some(mat));
    parts.push(box_part([w, d, top_t], [0.0, 0.0, h - top_t], color, Some(mat)));
    if let Some((sw, sd, sz, st)) = shelf {
        parts.push(box_part([sw, sd, st], [0.0, 0.0, sz], color, Some(mat)));
    }
    parts
}

fn tv_cabinet() -> Vec<ComponentPart> {
    let (w, d, leg_h, body_h, top_t) = (1800.0, 420.0, 100.0, 340.0, 40.0);
    let mut parts = corner_legs(w, d, leg_h, 40.0, 35.0, "#2b2d31", Some("matte-black"));
    parts.push(box_part([w, d - 20.0, body_h], [0.0, 10.0, leg_h], "#c99a62", Some("wood-oak")));
    parts.push(box_part([w, d, top_t], [0.0, 0.0, leg_h + body_h], "#71492f", Some("wood-walnut")));
    for x in [-600.0, 0.0, 600.0] {
        parts.push(box_part([580.0, 20.0, body_h - 30.0], [x, -d / 2.0 + 10.0, leg_h + 15.0], "#e4c495", Some("wood-maple")));
        parts.push(box_part([140.0, 10.0, 16.0], [x, -d / 2.0 + 5.0, leg_h + body_h - 60.0], "#2b2d31", Some("matte-black")));
    }
    parts
}

fn dining_chair() -> Vec<ComponentPart> {
    let (w, d, seat_h, seat_t, back_h) = (460.0, 480.0, 450.0, 38.0, 332.0);
    let mut parts = corner_legs(w, d, seat_h - seat_t, 36.0, 16.0, "#c99a62", Some("wood-oak"));
    parts.push(box_part([w, d, seat_t], [0.0, 0.0, seat_h - seat_t], "#e4c495", Some("wood-maple")));
    let post_x = w / 2.0 - 34.0;
    for side in [-1.0, 1.0] {
        parts.push(box_part([34.0, 34.0, back_h], [side * post_x, d / 2.0 - 17.0, seat_h], "#c99a62", Some("wood-oak")));
    }
    parts.push(box_part([w - 32.0, 28.0, 150.0], [0.0, d / 2.0 - 20.0, seat_h + back_h - 165.0], "#e4c495", Some("wood-maple")));
    parts
}

fn desk() -> Vec<ComponentPart> {
    let (w, d, h, top_t) = (1200.0, 600.0, 750.0, 32.0);
    let body_h = h - top_t;
    let cab_w = 340.0;
    let mut parts = vec![
        box_part([w, d, top_t], [0.0, 0.0, body_h], "#c99a62", Some("wood-oak")),
        box_part([40.0, d - 60.0, body_h], [-w / 2.0 + 40.0, 0.0, 0.0], "#2b2d31", Some("matte-black")),
        box_part([cab_w, d - 40.0, body_h], [w / 2.0 - cab_w / 2.0 - 20.0, 10.0, 0.0], "#f2f1ec", Some("painted-white")),
    ];
    let cx = w / 2.0 - cab_w / 2.0 - 20.0;
    for z in [120.0, 330.0, 540.0] {
        parts.push(box_part([cab_w - 24.0, 18.0, 140.0], [cx, -d / 2.0 + 21.0, z], "#e9e9e6", Some("matte-white")));
        parts.push(box_part([90.0, 12.0, 14.0], [cx, -d / 2.0 + 6.0, z + 68.0], "#a7acb2", Some("brushed-steel")));
    }
    parts
}

fn bed(w: f64, d: f64, h: f64, pillows: usize) -> Vec<ComponentPart> {
    let head_d = 90.0;
    let frame_h = 260.0;
    let matt_h = 220.0;
    let foot_h = 340.0;
    let inner_d = d - head_d - 30.0;
    let matt_y = -15.0 - head_d / 2.0 + 15.0;
    let mut parts = vec![
        box_part([w, head_d, h], [0.0, d / 2.0 - head_d / 2.0, 0.0], "#71492f", Some("wood-walnut")),
        box_part([w, 30.0, foot_h], [0.0, -d / 2.0 + 15.0, 0.0], "#71492f", Some("wood-walnut")),
        box_part([w - 20.0, inner_d, frame_h], [0.0, matt_y, 0.0], "#c99a62", Some("wood-oak")),
        box_part([w - 60.0, inner_d - 20.0, matt_h], [0.0, matt_y, frame_h], "#e9e9e6", Some("matte-white")),
        box_part([w - 40.0, inner_d * 0.68, 55.0], [0.0, -d / 2.0 + 40.0 + inner_d * 0.34, frame_h + matt_h], "#5f7d99", None),
    ];
    let pw = if pillows == 2 { (w - 220.0) / 2.0 } else { w - 280.0 };
    for i in 0..pillows {
        let x = if pillows == 2 { (i as f64 - 0.5) * (pw + 60.0) } else { 0.0 };
        parts.push(box_part([pw, 380.0, 100.0], [x, d / 2.0 - head_d - 220.0, frame_h + matt_h], "#eceae4", None));
    }
    parts
}

fn wardrobe() -> Vec<ComponentPart> {
    let (w, d, h, base_h) = (1200.0, 600.0, 2100.0, 80.0);
    let body_h = h - base_h;
    vec![
        box_part([w - 40.0, d - 60.0, base_h], [0.0, 15.0, 0.0], "#71492f", Some("wood-walnut")),
        box_part([w, d - 24.0, body_h], [0.0, 12.0, base_h], "#e4c495", Some("wood-maple")),
        box_part([w / 2.0 - 8.0, 18.0, body_h - 24.0], [-w / 4.0, -d / 2.0 + 18.0, base_h + 12.0], "#f2f1ec", Some("painted-white")),
        box_part([w / 2.0 - 8.0, 18.0, body_h - 24.0], [w / 4.0, -d / 2.0 + 18.0, base_h + 12.0], "#f2f1ec", Some("painted-white")),
        box_part([18.0, 9.0, 240.0], [-48.0, -d / 2.0 + 4.5, base_h + 900.0], "#c9cdd2", Some("brushed-aluminum")),
        box_part([18.0, 9.0, 240.0], [48.0, -d / 2.0 + 4.5, base_h + 900.0], "#c9cdd2", Some("brushed-aluminum")),
    ]
}

fn nightstand() -> Vec<ComponentPart> {
    let (w, d, h, leg_h) = (500.0, 420.0, 520.0, 100.0);
    let body_h = h - leg_h - 26.0;
    let mut parts = corner_legs(w, d, leg_h, 34.0, 24.0, "#71492f", Some("wood-walnut"));
    parts.push(box_part([w, d - 20.0, body_h], [0.0, 10.0, leg_h], "#c99a62", Some("wood-oak")));
    parts.push(box_part([w, d, 26.0], [0.0, 0.0, leg_h + body_h], "#71492f", Some("wood-walnut")));
    for z in [leg_h + 20.0, leg_h + 210.0] {
        parts.push(box_part([w - 36.0, 18.0, 165.0], [0.0, -d / 2.0 + 21.0, z], "#f2f1ec", Some("painted-white")));
        parts.push(box_part([90.0, 12.0, 14.0], [0.0, -d / 2.0 + 6.0, z + 80.0], "#a7acb2", Some("brushed-steel")));
    }
    parts
}

fn kitchen_counter() -> Vec<ComponentPart> {
    let (w, d, h, kick_h, top_t) = (1800.0, 600.0, 850.0, 100.0, 40.0);
    let body_h = h - kick_h - top_t;
    let mut parts = vec![
        box_part([w, d - 80.0, kick_h], [0.0, 40.0, 0.0], "#2b2d31", Some("matte-black")),
        box_part([w, d - 20.0, body_h], [0.0, 10.0, kick_h], "#f2f1ec", Some("painted-white")),
        box_part([w, d, top_t], [0.0, 0.0, h - top_t], "#a7acb2", Some("brushed-steel")),
        box_part([w, 30.0, 50.0], [0.0, d / 2.0 - 15.0, h - 50.0], "#8a8f96", Some("matte-gray")),
        // Basin recess rim (visual stainless sink + faucet staying within z <= 850)
        box_part([560.0, 420.0, 18.0], [-420.0, -20.0, h - 18.0], "#eceef1", Some("polished-chrome")),
        box_part([480.0, 340.0, 10.0], [-420.0, -20.0, h - 10.0], "#8a8f96", Some("matte-gray")),
    ];
    for x in [-600.0, 0.0, 600.0] {
        parts.push(box_part([576.0, 16.0, body_h - 24.0], [x, -d / 2.0 + 12.0, kick_h + 12.0], "#e9e9e6", Some("matte-white")));
        parts.push(box_part([140.0, 8.0, 14.0], [x, -d / 2.0 + 4.0, kick_h + body_h - 60.0], "#a7acb2", Some("brushed-steel")));
    }
    parts
}

fn fridge() -> Vec<ComponentPart> {
    let (w, d, h) = (700.0, 720.0, 1800.0);
    vec![
        box_part([w, d - 60.0, h], [0.0, 30.0, 0.0], "#c9cdd2", Some("brushed-aluminum")),
        box_part([w - 10.0, 42.0, 1060.0], [0.0, -d / 2.0 + 39.0, 720.0], "#a7acb2", Some("brushed-steel")),
        box_part([w - 10.0, 42.0, 680.0], [0.0, -d / 2.0 + 39.0, 20.0], "#a7acb2", Some("brushed-steel")),
        box_part([20.0, 18.0, 380.0], [-w / 2.0 + 55.0, -d / 2.0 + 9.0, 900.0], "#eceef1", Some("polished-chrome")),
        box_part([20.0, 18.0, 260.0], [-w / 2.0 + 55.0, -d / 2.0 + 9.0, 380.0], "#eceef1", Some("polished-chrome")),
    ]
}

fn stove() -> Vec<ComponentPart> {
    let (w, d, h, kick_h, top_t) = (600.0, 600.0, 850.0, 100.0, 40.0);
    let body_h = h - kick_h - top_t;
    let mut parts = vec![
        box_part([w, d - 60.0, kick_h], [0.0, 30.0, 0.0], "#2b2d31", Some("matte-black")),
        box_part([w, d - 20.0, body_h], [0.0, 10.0, kick_h], "#a7acb2", Some("brushed-steel")),
        box_part([w, d, top_t - 18.0], [0.0, 0.0, h - top_t], "#2b2d31", Some("matte-black")),
        box_part([w - 60.0, 18.0, 360.0], [0.0, -d / 2.0 + 18.0, kick_h + 150.0], "#2b2d31", Some("matte-black")),
        box_part([420.0, 12.0, 16.0], [0.0, -d / 2.0 + 6.0, kick_h + 480.0], "#eceef1", Some("polished-chrome")),
    ];
    for [bx, by] in [[-140.0, -110.0], [140.0, -110.0], [-140.0, 120.0], [140.0, 120.0]] {
        parts.push(cyl_part(85.0, 18.0, [bx, by, h - 18.0], "#5b5e62", Some("cast-iron")));
    }
    for x in [-180.0, -60.0, 60.0, 180.0] {
        parts.push(cyl_part(18.0, 12.0, [x, -d / 2.0 + 18.0, h - 100.0], "#eceef1", Some("polished-chrome")));
    }
    parts
}

fn toilet() -> Vec<ComponentPart> {
    let white = "#f2f1ec";
    vec![
        // Base pedestal
        box_part([260.0, 380.0, 220.0], [0.0, -80.0, 0.0], white, Some("painted-white")),
        // Bowl
        cyl_part(190.0, 200.0, [0.0, -140.0, 200.0], white, Some("painted-white")),
        // Seat lid
        cyl_part(196.0, 28.0, [0.0, -140.0, 400.0], "#e9e9e6", Some("matte-white")),
        // Rear bridge
        box_part([280.0, 240.0, 400.0], [0.0, 140.0, 0.0], white, Some("painted-white")),
        // Cistern tank + lid + flush button
        box_part([380.0, 200.0, 340.0], [0.0, 240.0, 400.0], white, Some("painted-white")),
        box_part([396.0, 216.0, 20.0], [0.0, 232.0, 740.0], "#e9e9e6", Some("matte-white")),
        cyl_part(22.0, 10.0, [0.0, 240.0, 750.0], "#eceef1", Some("polished-chrome")),
    ]
}

fn vanity_sink() -> Vec<ComponentPart> {
    let (w, d, h, leg_h, top_t) = (750.0, 480.0, 820.0, 120.0, 40.0);
    let body_h = h - leg_h - top_t - 100.0;
    let mut parts = corner_legs(w, d, leg_h, 36.0, 24.0, "#a7acb2", Some("brushed-steel"));
    parts.push(box_part([w, d - 16.0, body_h], [0.0, 8.0, leg_h], "#f2f1ec", Some("painted-white")));
    parts.push(box_part([w, d, top_t], [0.0, 0.0, leg_h + body_h], "#e9e9e6", Some("matte-white")));
    parts.push(box_part([340.0, 14.0, body_h - 30.0], [-180.0, -d / 2.0 + 11.0, leg_h + 15.0], "#e9e9e6", Some("matte-white")));
    parts.push(box_part([340.0, 14.0, body_h - 30.0], [180.0, -d / 2.0 + 11.0, leg_h + 15.0], "#e9e9e6", Some("matte-white")));
    // Basin rim + faucet staying within total height h = 820
    let counter_z = leg_h + body_h + top_t;
    parts.push(cyl_part(180.0, 14.0, [0.0, -20.0, counter_z], "#f2f1ec", Some("painted-white")));
    parts.push(cyl_part(18.0, 96.0, [0.0, 160.0, counter_z], "#eceef1", Some("polished-chrome")));
    parts.push(box_part([24.0, 120.0, 18.0], [0.0, 100.0, counter_z + 78.0], "#eceef1", Some("polished-chrome")));
    parts
}

/// 浴缸：四面側牆＋底板＋龍頭，不用布林差集以維持輕量與高穩定度。
fn bathtub() -> Vec<ComponentPart> {
    let (w, d, h, wall, floor) = (1600.0, 750.0, 560.0, 65.0, 70.0);
    let body_h = h - 100.0;
    let white = "#f2f1ec";
    vec![
        box_part([w, d, floor], [0.0, 0.0, 0.0], white, Some("painted-white")),
        box_part([w, wall, body_h - floor], [0.0, -d / 2.0 + wall / 2.0, floor], white, Some("painted-white")),
        box_part([w, wall, body_h - floor], [0.0, d / 2.0 - wall / 2.0, floor], white, Some("painted-white")),
        box_part([wall, d - 2.0 * wall, body_h - floor], [-w / 2.0 + wall / 2.0, 0.0, floor], white, Some("painted-white")),
        box_part([wall, d - 2.0 * wall, body_h - floor], [w / 2.0 - wall / 2.0, 0.0, floor], white, Some("painted-white")),
        // Drain + faucet
        cyl_part(32.0, 8.0, [-w / 2.0 + 180.0, 0.0, floor], "#eceef1", Some("polished-chrome")),
        cyl_part(18.0, 100.0, [-w / 2.0 + wall / 2.0, 0.0, body_h], "#eceef1", Some("polished-chrome")),
        box_part([140.0, 26.0, 20.0], [-w / 2.0 + wall / 2.0 + 60.0, 0.0, body_h + 80.0], "#eceef1", Some("polished-chrome")),
    ]
}

#[cfg(test)]
#[path = "components_tests.rs"]
mod tests;
