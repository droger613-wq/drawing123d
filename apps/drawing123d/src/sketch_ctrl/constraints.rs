//! 手動約束 UI helper：約束圖示／徽章／摘要、適用性判斷與約束建構。
//!
//! 這裡只做呈現與建構（圖示、徽章位置、摘要、選取組合能加什麼），
//! 不求解也不寫入：約束的求解在 geom::sketch_constraints，寫入走
//! Command::AddConstraint，UI 層因此不用懂求解細節。

use egui::{Ui};
use geom::sketch::{dist2, dot2, entity_id, norm2, polar2, sub2};
use geom::sketch_constraints::{EndPoint, PointRef, SketchConstraint};
use geom::{LengthUnit, SketchEntity};
use i18n::I18n;
use ui_kit::{num_field_length, num_field_unit};
use super::SketchUiAction;
use super::drag::{entity_points, point_str};

// ---------------------------------------------------------------------------
// Stage 4 手動約束（v0.18）：工具列只顯示當前選取能用的約束
// ---------------------------------------------------------------------------


/// 約束圖示列的固定順序（IronCAD 式：位置不隨選取變動，不能用的灰掉）。
pub const CONSTRAINT_KINDS: [&str; 11] = [
    "coincident",
    "horizontal",
    "vertical",
    "parallel",
    "perpendicular",
    "tangent",
    "equal",
    "point_on_line",
    "distance",
    "angle",
    "radius",
];

/// 每種約束的符號（圖示列按鈕與草圖上的小符號共用，停用時由呼叫端灰掉＋刪除線）。
/// 圖示圖集（ui-kit icons）沒有約束圖示、加圖要改二進位圖集，所以用字元符號；
/// 既有約束摘要本來就用 ∥／⊥／∈／↔，字型覆蓋一致。
pub fn constraint_glyph(kind: &str) -> &'static str {
    match kind {
        "coincident" => "⊙",
        "horizontal" => "━",
        "vertical" => "┃",
        "parallel" => "∥",
        "perpendicular" => "⊥",
        "tangent" => "◯",
        "equal" => "＝",
        "point_on_line" => "∈",
        "distance" => "↔",
        "angle" => "∠",
        "radius" => "R",
        _ => "？",
    }
}

/// 約束的種類字串（與 CONSTRAINT_KINDS 同一組 key）：圖示、標籤、
/// 適用性判斷都以它為準，避免各處自己 match 出不一致的分類。
pub(crate) fn constraint_kind(c: &SketchConstraint) -> &'static str {
    match c {
        SketchConstraint::Coincident { .. } => "coincident",
        SketchConstraint::Horizontal { .. } => "horizontal",
        SketchConstraint::Vertical { .. } => "vertical",
        SketchConstraint::Parallel { .. } => "parallel",
        SketchConstraint::Perpendicular { .. } => "perpendicular",
        SketchConstraint::Tangent { .. } => "tangent",
        SketchConstraint::Equal { .. } => "equal",
        SketchConstraint::PointOnLine { .. } => "point_on_line",
        SketchConstraint::Distance { .. } => "distance",
        SketchConstraint::Angle { .. } => "angle",
        SketchConstraint::Radius { .. } => "radius",
    }
}

/// 尺寸約束的數字欄位（清單與點符號小窗共用；Angle 顯示度，寫入時轉弧度）。
/// 不是尺寸約束、或值沒改時回傳 `None`。
pub(crate) fn dim_field_ui(
    bufs: &mut std::collections::HashMap<String, String>,
    ui: &mut Ui,
    c: &SketchConstraint,
    unit: LengthUnit,
) -> Option<SketchUiAction> {
    let (display, _) = dim_display(c)?;
    let is_angle = matches!(c, SketchConstraint::Angle { .. });
    let buf = bufs.entry(c.id().to_owned()).or_insert_with(|| {
        if is_angle { format!("{display:.2}") } else { unit.format_mm(display) }
    });
    let (v, resp) = ui
        .add_enabled_ui(c.is_driving(), |ui| {
            if is_angle {
                num_field_unit(ui, "", buf, 44.0, "°")
            } else {
                num_field_length(ui, "", buf, 44.0, unit)
            }
        })
        .inner;
    if let Some(v) = v {
        let value = if is_angle { v.to_radians() } else { v };
        return Some(SketchUiAction::UpdateDimension { constraint_id: c.id().to_owned(), value });
    }
    if !resp.has_focus() {
        let cur = if is_angle {
            buf.trim().parse::<f64>().ok()
        } else {
            geom::units::parse_length(buf, unit)
        };
        if cur.is_some_and(|cur| (cur - display).abs() > 1e-9) {
            *buf = if is_angle { format!("{display:.2}") } else { unit.format_mm(display) };
        }
    }
    None
}

/// 草圖畫面上的一個約束小符號（v0.20.5）：錨在相關圖元旁，點了開小窗
/// （停用／啟用／刪除／改尺寸）。`stack` 是同錨點符號的序號，呼叫端用它
/// 把符號錯開排，避免重合約束在同一角落疊成一團點不到。
#[derive(Clone, Debug, PartialEq)]
pub struct ConstraintBadge {
    pub constraint_id: String,
    /// 草圖局部座標的錨點。
    pub local: [f64; 2],
    /// 符號文字；尺寸約束直接顯示數值（如 `↔20`、`∠30.0°`、`R10`，長度依顯示單位去尾零）。
    pub text: String,
    pub enabled: bool,
    pub stack: usize,
    /// hover 提示（約束摘要）。
    pub summary: String,
    /// 尺寸約束（數字一律顯示，不受符號顯示模式影響）。
    pub dimension: bool,
    /// 參考尺寸（灰色、括號）。
    pub reference: bool,
    /// 參照到的圖元（「只看選取」模式過濾用）。
    pub entities: Vec<String>,
}

pub(crate) fn entity_by_id<'a>(entities: &'a [SketchEntity], id: &str) -> Option<&'a SketchEntity> {
    entities.iter().find(|e| entity_id(e) == id)
}

pub(crate) fn point_ref_pos(entities: &[SketchEntity], pr: &PointRef) -> Option<[f64; 2]> {
    let e = entity_by_id(entities, &pr.entity)?;
    entity_points(e).into_iter().find(|(p, _)| *p == pr.point).map(|(_, pos)| pos)
}

/// 圖元的代表點（線取中點、圓／弧取圓心），符號錨點用。
pub(crate) fn entity_anchor(entities: &[SketchEntity], id: &str) -> Option<[f64; 2]> {
    match entity_by_id(entities, id)? {
        SketchEntity::Line { a, b, .. } => Some([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]),
        SketchEntity::Circle { c, .. } | SketchEntity::Arc { c, .. } => Some(*c),
        _ => None,
    }
}

pub(crate) fn mid2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// 全部約束的畫面符號。成對約束（平行／垂直／相切／相等）在兩個圖元旁各放
/// 一個，同 id、點哪個都開同一條的小窗；參照圖元已不存在的約束不放符號
/// （清單裡仍看得到、刪得掉）。自動約束行為不變，這裡只算呈現位置。
pub fn constraint_badges(
    entities: &[SketchEntity],
    constraints: &[SketchConstraint],
    i18n: &I18n,
    unit: LengthUnit,
) -> Vec<ConstraintBadge> {
    let mut out: Vec<ConstraintBadge> = Vec::new();
    for c in constraints {
        let glyph = constraint_glyph(constraint_kind(c));
        // 參考尺寸不驅動，存的值可能已經過時：顯示目前量到的值，加括號。
        let shown = if c.is_reference() { geom::sketch_constraints::measure(entities, c) } else { c.dimension_value() };
        let is_circle = |id: &str| matches!(entity_by_id(entities, id), Some(SketchEntity::Circle { .. }));
        let text = match (c, shown) {
            (SketchConstraint::Distance { axis, .. }, Some(v)) => {
                let g = if *axis == geom::DimAxis::Vertical { "↕" } else { glyph };
                if c.is_reference() { format!("({})", unit.format_mm(v)) } else { format!("{g}{}", unit.format_mm(v)) }
            }
            (SketchConstraint::Angle { .. }, Some(v)) => {
                if c.is_reference() { format!("({:.1}°)", v.to_degrees()) } else { format!("{glyph}{:.1}°", v.to_degrees()) }
            }
            (SketchConstraint::Radius { circle, .. }, Some(v)) => {
                let t = if is_circle(circle) { format!("Ø{}", unit.format_mm(v * 2.0)) } else { format!("{glyph}{}", unit.format_mm(v)) };
                if c.is_reference() { format!("({t})") } else { t }
            }
            _ => glyph.to_owned(),
        };
        let anchors: Vec<[f64; 2]> = match c {
            SketchConstraint::Coincident { a, .. } => point_ref_pos(entities, a).into_iter().collect(),
            SketchConstraint::Horizontal { line, .. } | SketchConstraint::Vertical { line, .. } => {
                entity_anchor(entities, line).into_iter().collect()
            }
            SketchConstraint::Parallel { a, b, .. }
            | SketchConstraint::Perpendicular { a, b, .. }
            | SketchConstraint::Tangent { a, b, .. }
            | SketchConstraint::Equal { a, b, .. } => {
                [entity_anchor(entities, a), entity_anchor(entities, b)].into_iter().flatten().collect()
            }
            SketchConstraint::PointOnLine { point, .. } => {
                point_ref_pos(entities, point).into_iter().collect()
            }
            SketchConstraint::Distance { a, b, .. } => match (point_ref_pos(entities, a), point_ref_pos(entities, b)) {
                (Some(pa), Some(pb)) => vec![mid2(pa, pb)],
                _ => vec![],
            },
            SketchConstraint::Angle { a, b, .. } => match (entity_anchor(entities, a), entity_anchor(entities, b)) {
                (Some(pa), Some(pb)) => vec![mid2(pa, pb)],
                _ => vec![],
            },
            SketchConstraint::Radius { circle, .. } => match entity_by_id(entities, circle) {
                // 錨在圓周 45° 處，不跟圓心的重合符號疊在一起。
                Some(SketchEntity::Circle { c: ctr, r, .. }) | Some(SketchEntity::Arc { c: ctr, r, .. }) => {
                    vec![polar2(*ctr, *r, std::f64::consts::FRAC_PI_4)]
                }
                _ => vec![],
            },
        };
        for local in anchors {
            let stack = out.iter().filter(|b: &&ConstraintBadge| dist2(b.local, local) < 0.01).count();
            out.push(ConstraintBadge {
                constraint_id: c.id().to_owned(),
                local,
                text: text.clone(),
                enabled: c.is_enabled(),
                stack,
                summary: constraint_summary(c, i18n, unit),
                dimension: c.is_dimension(),
                reference: c.is_reference(),
                entities: c.entity_ids().into_iter().map(str::to_owned).collect(),
            });
        }
    }
    out
}

pub(crate) fn constraint_label<'a>(kind: &str, i18n: &'a I18n) -> &'a str {
    i18n.t(match kind {
        "coincident" => "panel.sketch.constraint_coincident",
        "horizontal" => "panel.sketch.constraint_horizontal",
        "vertical" => "panel.sketch.constraint_vertical",
        "parallel" => "panel.sketch.constraint_parallel",
        "perpendicular" => "panel.sketch.constraint_perpendicular",
        "tangent" => "panel.sketch.constraint_tangent",
        "equal" => "panel.sketch.constraint_equal",
        "point_on_line" => "panel.sketch.constraint_point_on_line",
        "distance" => "panel.sketch.constraint_distance",
        "angle" => "panel.sketch.constraint_angle",
        "radius" => "panel.sketch.constraint_radius",
        _ => "panel.sketch.constraints",
    })
}

/// 約束清單上的一行摘要（種類＋參照＋尺寸值；Angle 顯示度；參考尺寸加註）。
pub(crate) fn constraint_summary(c: &SketchConstraint, i18n: &I18n, unit: LengthUnit) -> String {
    let base = constraint_summary_base(c, i18n, unit);
    if c.is_reference() { format!("{base} {}", i18n.t("panel.sketch.reference_suffix")) } else { base }
}

fn constraint_summary_base(c: &SketchConstraint, i18n: &I18n, unit: LengthUnit) -> String {
    match c {
        SketchConstraint::Coincident { a, b, .. } => format!(
            "{} {}.{} ↔ {}.{}",
            i18n.t("panel.sketch.constraint_coincident"),
            a.entity,
            point_str(a.point),
            b.entity,
            point_str(b.point)
        ),
        SketchConstraint::Horizontal { line, .. } => {
            format!("{} {line}", i18n.t("panel.sketch.constraint_horizontal"))
        }
        SketchConstraint::Vertical { line, .. } => {
            format!("{} {line}", i18n.t("panel.sketch.constraint_vertical"))
        }
        SketchConstraint::Parallel { a, b, .. } => {
            format!("{} {a} ∥ {b}", i18n.t("panel.sketch.constraint_parallel"))
        }
        SketchConstraint::Perpendicular { a, b, .. } => {
            format!("{} {a} ⊥ {b}", i18n.t("panel.sketch.constraint_perpendicular"))
        }
        SketchConstraint::Tangent { a, b, .. } => {
            format!("{} {a}–{b}", i18n.t("panel.sketch.constraint_tangent"))
        }
        SketchConstraint::Equal { a, b, .. } => {
            format!("{} {a}＝{b}", i18n.t("panel.sketch.constraint_equal"))
        }
        SketchConstraint::PointOnLine { point, line, .. } => format!(
            "{} {}.{} ∈ {line}",
            i18n.t("panel.sketch.constraint_point_on_line"),
            point.entity,
            point_str(point.point)
        ),
        SketchConstraint::Distance { a, b, value, .. } => format!(
            "{} {}.{}–{}.{} = {} {}",
            i18n.t("panel.sketch.constraint_distance"),
            a.entity,
            point_str(a.point),
            b.entity,
            point_str(b.point),
            unit.format_mm(*value),
            unit.code()
        ),
        SketchConstraint::Angle { a, b, value, .. } => format!(
            "{} {a}–{b} = {:.1}°",
            i18n.t("panel.sketch.constraint_angle"),
            value.to_degrees()
        ),
        SketchConstraint::Radius { circle, value, .. } => format!(
            "{} {circle} = {} {}",
            i18n.t("panel.sketch.constraint_radius"),
            unit.format_mm(*value),
            unit.code()
        ),
    }
}

/// 尺寸約束在工具列顯示的值（Angle 顯示度，其餘顯示 mm）與單位。
pub(crate) fn dim_display(c: &SketchConstraint) -> Option<(f64, &'static str)> {
    match c {
        SketchConstraint::Distance { value, .. } => Some((*value, "mm")),
        SketchConstraint::Angle { value, .. } => Some((value.to_degrees(), "°")),
        SketchConstraint::Radius { value, .. } => Some((*value, "mm")),
        _ => None,
    }
}

/// 這個選取組合能加哪些約束（依圖元型別過濾，且同一組圖元已有的不重複顯示）。
pub(crate) fn applicable_for(selected: &[SketchEntity], existing: &[SketchConstraint]) -> Vec<&'static str> {
    let ids: Vec<String> = selected.iter().map(|e| entity_id(e).to_owned()).collect();
    SketchConstraint::applicable(&ids)
        .into_iter()
        .filter(|kind| kind_applies(kind, selected) && !has_same_constraint(kind, selected, existing))
        .collect()
}

fn kind_applies(kind: &str, selected: &[SketchEntity]) -> bool {
    let is_line = |e: &SketchEntity| matches!(e, SketchEntity::Line { .. });
    let is_circle = |e: &SketchEntity| matches!(e, SketchEntity::Circle { .. } | SketchEntity::Arc { .. });
    let has_point =
        |e: &SketchEntity| matches!(e, SketchEntity::Line { .. } | SketchEntity::Circle { .. } | SketchEntity::Arc { .. });
    match (kind, selected) {
        ("horizontal", [e]) | ("vertical", [e]) => is_line(e),
        ("radius", [e]) => is_circle(e),
        ("coincident", [a, b]) => has_point(a) && has_point(b),
        ("parallel", [a, b]) | ("perpendicular", [a, b]) | ("angle", [a, b]) => is_line(a) && is_line(b),
        ("tangent", [a, b]) => {
            (is_line(a) && is_circle(b)) || (is_circle(a) && is_line(b)) || (is_circle(a) && is_circle(b))
        }
        ("equal", [a, b]) => (is_line(a) && is_line(b)) || (is_circle(a) && is_circle(b)),
        ("point_on_line", [a, b]) => (is_line(a) && has_point(b)) || (is_line(b) && has_point(a)),
        ("distance", [a, b]) => has_point(a) && has_point(b),
        _ => false,
    }
}

/// 同一組圖元、同一種約束已經有了，就不要在工具列重複顯示。
fn has_same_constraint(kind: &str, selected: &[SketchEntity], existing: &[SketchConstraint]) -> bool {
    let ids: Vec<&str> = selected.iter().map(|e| entity_id(e)).collect();
    existing.iter().any(|c| match (kind, c) {
        ("coincident", SketchConstraint::Coincident { a, b, .. }) => {
            ids.contains(&a.entity.as_str()) && ids.contains(&b.entity.as_str())
        }
        ("horizontal", SketchConstraint::Horizontal { line, .. }) => ids.contains(&line.as_str()),
        ("vertical", SketchConstraint::Vertical { line, .. }) => ids.contains(&line.as_str()),
        ("parallel", SketchConstraint::Parallel { a, b, .. })
        | ("perpendicular", SketchConstraint::Perpendicular { a, b, .. })
        | ("tangent", SketchConstraint::Tangent { a, b, .. })
        | ("equal", SketchConstraint::Equal { a, b, .. }) => {
            ids.contains(&a.as_str()) && ids.contains(&b.as_str())
        }
        ("point_on_line", SketchConstraint::PointOnLine { point, line, .. }) => {
            ids.contains(&point.entity.as_str()) && ids.contains(&line.as_str())
        }
        ("distance", SketchConstraint::Distance { a, b, .. }) => {
            ids.contains(&a.entity.as_str()) && ids.contains(&b.entity.as_str())
        }
        ("angle", SketchConstraint::Angle { a, b, .. }) => {
            ids.contains(&a.as_str()) && ids.contains(&b.as_str())
        }
        ("radius", SketchConstraint::Radius { circle, .. }) => ids.contains(&circle.as_str()),
        _ => false,
    })
}

/// 兩圖元之間最近的一對可參照點（Coincident／Distance 用），附距離。
fn nearest_points(a: &SketchEntity, b: &SketchEntity) -> Option<(PointRef, PointRef, f64)> {
    let mut best: Option<(f64, PointRef, PointRef)> = None;
    for (pa, qa) in entity_points(a) {
        for (pb, qb) in entity_points(b) {
            let d = dist2(qa, qb);
            if best.as_ref().map_or(true, |(bd, _, _)| d < *bd) {
                best = Some((
                    d,
                    PointRef { entity: entity_id(a).to_owned(), point: pa },
                    PointRef { entity: entity_id(b).to_owned(), point: pb },
                ));
            }
        }
    }
    best.map(|(d, x, y)| (x, y, d))
}

/// 依工具列按下的約束種類與目前選取，造出一條約束（id 帶圖元，不會撞）。
/// 距離／角度／半徑的初值取目前幾何值，之後在尺寸欄位改。
/// 依選取組合建一條手動約束：參照點取最近的一對（使用者點哪兩顆
/// 就約束哪兩顆的最近點）；組合不成立回傳 None，工具列不顯示該按鈕。
pub(crate) fn build_manual_constraint(kind: &str, selected: &[SketchEntity]) -> Option<SketchConstraint> {
    match (kind, selected) {
        ("horizontal", [e]) => {
            let id = entity_id(e).to_owned();
            Some(SketchConstraint::Horizontal { enabled: true, id: format!("c_manual_{id}_h"), line: id })
        }
        ("vertical", [e]) => {
            let id = entity_id(e).to_owned();
            Some(SketchConstraint::Vertical { enabled: true, id: format!("c_manual_{id}_v"), line: id })
        }
        ("radius", [e]) => {
            let id = entity_id(e).to_owned();
            let r = match e {
                SketchEntity::Circle { r, .. } | SketchEntity::Arc { r, .. } => *r,
                _ => return None,
            };
            Some(SketchConstraint::Radius { enabled: true, id: format!("c_manual_{id}_r"), circle: id, value: r, reference: false })
        }
        ("coincident", [a, b]) => {
            let (pa, pb, _) = nearest_points(a, b)?;
            Some(SketchConstraint::Coincident {
                enabled: true,
                id: format!("c_manual_{}_{}_{}_{}", pa.entity, point_str(pa.point), pb.entity, point_str(pb.point)),
                a: pa,
                b: pb,
            })
        }
        ("parallel", [a, b]) => {
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Parallel { enabled: true, id: format!("c_manual_{ia}_{ib}_par"), a: ia, b: ib })
        }
        ("perpendicular", [a, b]) => {
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Perpendicular { enabled: true, id: format!("c_manual_{ia}_{ib}_perp"), a: ia, b: ib })
        }
        ("tangent", [a, b]) => {
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Tangent { enabled: true, id: format!("c_manual_{ia}_{ib}_tan"), a: ia, b: ib })
        }
        ("equal", [a, b]) => {
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Equal { enabled: true, id: format!("c_manual_{ia}_{ib}_eq"), a: ia, b: ib })
        }
        ("point_on_line", [a, b]) => {
            let (point_ent, line_id) = if matches!(a, SketchEntity::Line { .. }) {
                (b, entity_id(a).to_owned())
            } else {
                (a, entity_id(b).to_owned())
            };
            let point = match point_ent {
                SketchEntity::Circle { .. } | SketchEntity::Arc { .. } => PointRef {
                    entity: entity_id(point_ent).to_owned(),
                    point: EndPoint::Center,
                },
                SketchEntity::Line { .. } => PointRef {
                    entity: entity_id(point_ent).to_owned(),
                    point: EndPoint::Start,
                },
                _ => return None,
            };
            Some(SketchConstraint::PointOnLine {
                enabled: true,
                id: format!("c_manual_{}_{}_pol", point.entity, line_id),
                point,
                line: line_id,
            })
        }
        ("distance", [a, b]) => {
            let (pa, pb, d) = nearest_points(a, b)?;
            Some(SketchConstraint::Distance {
                enabled: true,
                id: format!("c_manual_{}_{}_{}_{}_dist", pa.entity, point_str(pa.point), pb.entity, point_str(pb.point)),
                a: pa,
                b: pb,
                value: d,
                reference: false,
                axis: geom::DimAxis::Aligned,
            })
        }
        ("angle", [a, b]) => {
            let (SketchEntity::Line { a: a1, b: b1, .. }, SketchEntity::Line { a: a2, b: b2, .. }) = (a, b) else {
                return None;
            };
            let d1 = norm2(sub2(*b1, *a1));
            let d2 = norm2(sub2(*b2, *a2));
            let ang = dot2(d1, d2).clamp(-1.0, 1.0).acos();
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Angle { enabled: true, id: format!("c_manual_{ia}_{ib}_ang"), a: ia, b: ib, value: ang, reference: false })
        }
        _ => None,
    }
}
