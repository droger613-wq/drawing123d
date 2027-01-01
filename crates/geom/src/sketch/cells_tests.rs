use super::*;

fn line(a: Vec2, b: Vec2) -> SketchEntity {
    SketchEntity::Line { id: "l".into(), a, b }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Vec<SketchEntity> {
    let p = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    (0..4).map(|i| line(p[i], p[(i + 1) % 4])).collect()
}

fn circle(c: Vec2, r: f64) -> SketchEntity {
    SketchEntity::Circle { id: "c".into(), c, r }
}

/// 各區塊的面積，由小到大。
fn areas(ents: &[SketchEntity]) -> Vec<f64> {
    let mut a: Vec<f64> = split_cells(ents).expect("要切得開").iter().map(Cell::area).collect();
    a.sort_by(f64::total_cmp);
    a
}

fn close(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-2 * y.max(1.0))
}

/// 每一圈的線首尾完全相接（核心以 1e-7 判斷）。
fn assert_closed(cells: &[Cell]) {
    for l in cells.iter().flat_map(|c| std::iter::once(&c.outer).chain(&c.holes)) {
        if l.len() == 1 && is_closed_entity(&l[0]) {
            continue;
        }
        for (i, e) in l.iter().enumerate() {
            let (p, q) = (entity_ends(e), entity_ends(&l[(i + 1) % l.len()]));
            assert!(p.iter().any(|a| q.iter().any(|b| dist2(*a, *b) < 1e-8)), "{p:?} {q:?}");
        }
    }
}

#[test]
fn a_line_across_a_rectangle_makes_two_pieces() {
    let mut ents = rect(0.0, 0.0, 100.0, 60.0);
    assert!(split_cells(&ents).is_none(), "單獨的矩形照原本處理");
    ents.push(line([30.0, 0.0], [30.0, 60.0]));
    assert!(close(&areas(&ents), &[1800.0, 4200.0]), "{:?}", areas(&ents));
    // 端點差一點點（吸附在顯示用的網格上）也算碰到
    ents[4] = line([30.0, 0.008], [30.0, 59.995]);
    let cells = split_cells(&ents).unwrap();
    assert_eq!(cells.len(), 2);
    assert_closed(&cells);
    // 超出去的部分不影響
    ents[4] = line([30.0, -20.0], [30.0, 75.0]);
    assert!(close(&areas(&ents), &[1800.0, 4200.0]));
    let chains = profile_chains(&region_entities(&ents));
    assert_eq!(chains.iter().map(Vec::len).collect::<Vec<_>>(), [4, 4]);
}

#[test]
fn a_bent_line_and_unfinished_lines() {
    let mut ents = rect(0.0, 0.0, 100.0, 60.0);
    ents.extend([line([20.0, 0.0], [20.0, 20.0]), line([20.0, 20.0], [0.0, 20.0])]);
    assert!(close(&areas(&ents), &[400.0, 5600.0]));
    // 只有一端碰到邊的線什麼都沒分開，輪廓裡也不會出現它
    ents.push(line([100.0, 30.0], [70.0, 30.0]));
    let cells = split_cells(&ents).unwrap();
    assert!(close(&areas(&ents), &[400.0, 5600.0]));
    assert!(cells.iter().flat_map(|c| &c.outer).all(|e| !matches!(e, SketchEntity::Line { a, b, .. } if a[1] == 30.0 && b[1] == 30.0)));
    assert_closed(&cells);
}

#[test]
fn a_cross_makes_four_and_a_diagonal_between_corners_two() {
    let mut ents = rect(0.0, 0.0, 40.0, 40.0);
    ents.extend([line([20.0, 0.0], [20.0, 40.0]), line([0.0, 10.0], [40.0, 10.0])]);
    assert!(close(&areas(&ents), &[200.0, 200.0, 600.0, 600.0]));
    let mut ents = rect(0.0, 0.0, 40.0, 40.0);
    ents.push(line([0.0, 0.0], [40.0, 40.0]));
    assert!(close(&areas(&ents), &[800.0, 800.0]));
}

#[test]
fn holes_stay_holes_and_a_line_through_one_splits_around_it() {
    use std::f64::consts::PI;
    let mut ents = rect(0.0, 0.0, 100.0, 60.0);
    ents.push(circle([50.0, 30.0], 10.0));
    // 一條線從左邊連到圓，另一條從圓連到右邊
    ents.push(line([0.0, 30.0], [40.0, 30.0]));
    let hole = PI * 100.0;
    assert!(close(&areas(&ents), &[hole, 6000.0 - hole]), "只連到孔：{:?}", areas(&ents));
    ents.push(line([60.0, 30.0], [100.0, 30.0]));
    let cells = split_cells(&ents).unwrap();
    assert!(close(&areas(&ents), &[hole, 3000.0 - hole / 2.0, 3000.0 - hole / 2.0]), "{:?}", areas(&ents));
    assert!(cells.iter().all(|c| c.holes.is_empty()));
    assert_closed(&cells);
    // 切在旁邊，圓仍是其中一塊的孔
    ents.truncate(5);
    ents.push(line([20.0, 0.0], [20.0, 60.0]));
    let cells = split_cells(&ents).unwrap();
    let big = cells.iter().find(|c| !c.holes.is_empty()).unwrap();
    assert!((big.area() - (4800.0 - hole)).abs() < 1.0);
    assert!(big.contains([90.0, 5.0]) && !big.contains([50.0, 30.0]) && !big.contains([10.0, 5.0]));
    assert_eq!(profile_chains(&big.profile()).len(), 2);
}

#[test]
fn curves_are_cut_where_they_cross() {
    use std::f64::consts::PI;
    let ents = [circle([0.0, 0.0], 10.0), line([-20.0, 0.0], [20.0, 0.0])];
    assert!(close(&areas(&ents), &[PI * 50.0, PI * 50.0]), "{:?}", areas(&ents));
    let oval = SketchEntity::Ellipse { id: "e".into(), c: [0.0, 0.0], rx: 20.0, ry: 10.0, rot: 0.3 };
    let ents = [oval, line([-30.0, 0.0], [30.0, 0.0])];
    assert!(close(&areas(&ents), &[PI * 100.0, PI * 100.0]), "{:?}", areas(&ents));
    assert_closed(&split_cells(&ents).unwrap());
    let wave = SketchEntity::Spline { id: "s".into(), pts: vec![[-5.0, 20.0], [25.0, 30.0], [60.0, 10.0], [105.0, 20.0]], closed: false };
    let mut ents = rect(0.0, 0.0, 100.0, 60.0);
    ents.push(wave);
    let a = areas(&ents);
    assert!(a.len() == 2 && (a[0] + a[1] - 6000.0).abs() < 1.0, "{a:?}");
    assert_closed(&split_cells(&ents).unwrap());
}

#[test]
fn tangent_arcs_and_touching_corners() {
    // 圓從裡面碰到矩形的邊：矩形減圓、圓，各一塊
    let mut ents = rect(0.0, 0.0, 40.0, 40.0);
    ents.push(circle([20.0, 10.0], 10.0));
    let disc = std::f64::consts::PI * 100.0;
    assert!(close(&areas(&ents), &[disc, 1600.0 - disc]), "{:?}", areas(&ents));
    // 兩個矩形只碰一個角
    let mut ents = rect(0.0, 0.0, 10.0, 10.0);
    ents.extend(rect(10.0, 10.0, 20.0, 10.0));
    assert!(close(&areas(&ents), &[100.0, 200.0]));
    assert_closed(&split_cells(&ents).unwrap());
}

#[test]
fn a_line_drawn_over_an_edge_counts_once() {
    let mut ents = rect(0.0, 0.0, 100.0, 60.0);
    ents.extend([line([20.0, 0.0], [60.0, 0.0]), line([60.0, 0.0], [60.0, 60.0])]);
    assert!(close(&areas(&ents), &[2400.0, 3600.0]), "{:?}", areas(&ents));
}
