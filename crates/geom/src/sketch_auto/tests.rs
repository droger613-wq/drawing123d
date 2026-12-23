//! 自動約束的測試。

use super::*;
use crate::DimAxis;
use std::f64::consts::{FRAC_PI_2, PI};

fn line(id: &str, a: Vec2, b: Vec2) -> SketchEntity {
    SketchEntity::Line { id: id.into(), a, b }
}

fn arc(id: &str, c: Vec2, r: f64, a0: f64) -> SketchEntity {
    SketchEntity::Arc { id: id.into(), c, r, a0, a1: a0 + FRAC_PI_2 }
}

/// 40×20、圓角 5 的矩形，帶一點擬合雜訊；`k` 是整體倍率。
fn rounded(k: f64) -> Vec<SketchEntity> {
    let p = |x: f64, y: f64| [x * k, y * k];
    vec![
        line("bottom", p(-15.0, -10.01), p(15.01, -9.99)),
        arc("br", p(15.0, -5.01), 4.99 * k, -FRAC_PI_2),
        line("right", p(20.0, -5.0), p(19.99, 5.01)),
        arc("tr", p(15.01, 5.0), 5.0 * k, 0.0),
        line("top", p(15.0, 10.0), p(-15.0, 10.01)),
        arc("tl", p(-15.0, 5.0), 5.01 * k, FRAC_PI_2),
        line("left", p(-20.0, 5.0), p(-20.01, -5.0)),
        arc("bl", p(-14.99, -5.0), 5.0 * k, PI),
    ]
}

/// 重合、水平＋垂直、相切、相等、其他的數量。
fn count(cons: &[SketchConstraint]) -> [usize; 5] {
    let mut n = [0; 5];
    for c in cons {
        n[match c {
            SketchConstraint::Coincident { .. } => 0,
            SketchConstraint::Horizontal { .. } | SketchConstraint::Vertical { .. } => 1,
            SketchConstraint::Tangent { .. } => 2,
            SketchConstraint::Equal { .. } => 3,
            _ => 4,
        }] += 1;
    }
    n
}

fn start(e: &str) -> PointRef {
    PointRef { entity: e.into(), point: EndPoint::Start }
}

#[test]
fn a_rounded_rectangle_is_left_with_width_height_and_radius() {
    for k in [0.1, 1.0, 50.0] {
        let ents = rounded(k);
        let out = auto_constrain(&ents, &[], 0.05 * k).unwrap();
        assert_eq!(count(&out.added), [8, 4, 8, 3, 0], "倍率 {k}：{:?}", out.added);
        assert!(farthest(&ents, &out.entities) <= 0.1 * k);
        if k == 1.0 {
            let d = analyze(&out.entities, &out.added);
            assert_eq!((d.dof, d.redundant.len(), d.conflicting.len()), (3, 0, 0), "{d:?}");
        }
    }
}

#[test]
fn changing_the_width_keeps_the_shape() {
    let out = auto_constrain(&rounded(1.0), &[], 0.05).unwrap();
    let (mut ents, mut cons) = (out.entities, out.added);
    cons.push(SketchConstraint::Distance {
        id: "width".into(),
        a: start("left"),
        b: start("right"),
        value: 60.0,
        enabled: true,
        reference: false,
        axis: DimAxis::Horizontal,
    });
    let r = solve(&mut ents, &cons);
    assert!(r.converged, "{r:?}");
    let [x0, y0, x1, y1] = entities_bbox(&ents).unwrap();
    assert!((x1 - x0 - 60.0).abs() < 1e-3, "寬 {}", x1 - x0);
    assert!((y1 - y0 - 20.0).abs() < 0.1, "高 {}", y1 - y0);
    // 每個接點都還相接、相切
    for (i, e) in ents.iter().enumerate() {
        let next = &ents[(i + 1) % ents.len()];
        let at = entity_ends(e)[1];
        assert!(dist2(at, entity_ends(next)[0]) < 1e-4, "第 {i} 個接點裂開");
        assert!(touches(e, next, at), "第 {i} 個接點不相切");
    }
}

#[test]
fn slanted_lines_become_parallel_or_perpendicular_not_horizontal() {
    // 轉 30 度的矩形，一條邊差 0.02 mm
    let at = |x: f64, y: f64| [x * 0.75f64.sqrt() - y * 0.5, x * 0.5 + y * 0.75f64.sqrt()];
    let (a, b, c, d) = (at(0.0, 0.0), at(30.0, 0.0), at(30.0, 10.0), at(0.02, 10.0));
    let ents = [line("1", a, b), line("2", b, c), line("3", c, d), line("4", d, a)];
    let out = auto_constrain(&ents, &[], 0.05).unwrap();
    assert_eq!(count(&out.added)[1], 0);
    assert_eq!(count(&out.added)[4], 3, "{:?}", out.added);
    let long = [line("1", [0.0, 0.0], [100.0, 1.0]), line("2", [100.0, 1.0], [100.0, 50.0])];
    let out = auto_constrain(&long, &[], 0.05).unwrap();
    assert_eq!(count(&out.added), [1, 1, 0, 0, 0], "斜 1 mm 的長線不能硬拉成水平：{:?}", out.added);
}

#[test]
fn holes_are_concentric_equal_and_split_edges_stay_in_line() {
    let circle = |id: &str, c: Vec2, r: f64| SketchEntity::Circle { id: id.into(), c, r };
    let ents = [
        circle("a", [0.0, 0.0], 5.0),
        circle("b", [0.01, 0.01], 8.0),
        circle("c", [40.0, 3.0], 5.02),
        line("1", [0.0, 20.0], [10.0, 20.0]),
        line("2", [20.0, 20.01], [30.0, 20.01]),
    ];
    let out = auto_constrain(&ents, &[], 0.05).unwrap();
    assert_eq!(count(&out.added), [1, 2, 0, 1, 1], "{:?}", out.added);
}

#[test]
fn an_outline_joined_to_a_spline_stays_closed() {
    let pts = vec![[20.0, 0.0], [23.0, 5.0], [20.0, 10.0]];
    let ents = [
        line("1", [0.0, 0.0], [20.0, 0.0]),
        SketchEntity::Spline { id: "s".into(), pts, closed: false },
        line("2", [20.0, 10.0], [0.0, 10.03]),
        line("3", [0.0, 10.03], [0.0, 0.0]),
    ];
    let out = auto_constrain(&ents, &[], 0.05).unwrap();
    assert_eq!(out.entities[1], ents[1], "樣條不能動");
    let gap = |i: usize, at: Vec2| entity_ends(&out.entities[i]).iter().map(|p| dist2(*p, at)).fold(f64::INFINITY, f64::min);
    assert!(gap(0, [20.0, 0.0]) < 1e-5 && gap(2, [20.0, 10.0]) < 1e-5, "{:?}", out.entities);
}

#[test]
fn existing_constraints_are_kept_and_not_repeated() {
    let ents = rounded(1.0);
    let first = auto_constrain(&ents, &[], 0.05).unwrap();
    let kept = vec![SketchConstraint::Radius {
        id: "c_auto_1".into(),
        circle: "tr".into(),
        value: 5.0,
        enabled: true,
        reference: false,
    }];
    let out = auto_constrain(&ents, &kept, 0.05).unwrap();
    assert!(out.added.iter().all(|c| c.id() != "c_auto_1"), "編號不能重複");
    assert_eq!(round(&out.entities[3]).map(|(_, r)| (r - 5.0).abs() < 1e-6), Some(true));
    assert!(auto_constrain(&first.entities, &first.added, 0.05).is_err(), "已經加過就沒有新的");
}

#[test]
fn unusable_sketches_are_refused_with_a_reason() {
    assert!(auto_constrain(&[], &[], 0.05).is_err());
    assert!(auto_constrain(&rounded(1.0), &[], 0.0).is_err());
    let many: Vec<_> = (0..=MAX_AUTO_ENTITIES)
        .map(|i| line(&format!("e_{i}"), [i as f64, 0.0], [i as f64, 9.0]))
        .collect();
    assert!(auto_constrain(&many, &[], 0.05).unwrap_err().contains("太多"));
}
