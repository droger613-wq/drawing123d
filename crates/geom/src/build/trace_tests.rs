use super::*;
use crate::Vec2;

fn lines(segs: &[(Vec2, Vec2)]) -> Vec<SketchEntity> {
    segs.iter().enumerate().map(|(i, (a, b))| SketchEntity::Line { id: format!("e_{i}"), a: *a, b: *b }).collect()
}

fn traced(ents: &[SketchEntity]) -> Vec<Wall> {
    walls_from_lines(ents, &[], WallSpec { t: 200.0, ..WallSpec::default() }).unwrap()
}

#[test]
fn touching_lines_become_one_wall() {
    // 順序和方向都打亂
    let room = lines(&[([0.0, 0.0], [4000.0, 0.0]), ([0.0, 3000.0], [0.0, 0.0]), ([4000.0, 3000.0], [4000.0, 0.0]), ([4000.0, 3000.0], [0.0, 3000.0])]);
    let w = traced(&room);
    assert_eq!((w.len(), w[0].closed, w[0].path.len()), (1, true, 4));
    let two = lines(&[([0.0, 0.0], [1000.0, 0.0]), ([1000.0, 0.0], [3000.0, 0.0]), ([0.0, 900.0], [3000.0, 900.0])]);
    let w = traced(&two);
    assert_eq!(w.iter().map(|w| w.path.len()).collect::<Vec<_>>(), [2, 2], "同一直線上的併成一段");
    assert_eq!(w[0].lengths(), [3000.0]);
}

#[test]
fn a_wall_meeting_another_stops_at_its_face() {
    let t = lines(&[([0.0, 0.0], [4000.0, 0.0]), ([2000.0, 0.0], [2000.0, 3000.0])]);
    let w = traced(&t);
    assert_eq!(w[1].path, [[2000.0, 100.0], [2000.0, 3000.0]], "頂到牆面，不疊在一起");
    // 三條線接在同一點：直的兩條接起來
    let t = lines(&[([2000.0, 0.0], [2000.0, 3000.0]), ([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [4000.0, 0.0])]);
    let mut all: Vec<f64> = traced(&t).iter().flat_map(Wall::lengths).collect();
    all.sort_by(f64::total_cmp);
    assert_eq!(all, [2900.0, 4000.0]);
}

#[test]
fn a_figure_eight_is_split_instead_of_crossing_itself() {
    let eight = lines(&[
        ([0.0, 0.0], [1000.0, 1000.0]),
        ([1000.0, 1000.0], [2000.0, 2000.0]),
        ([2000.0, 2000.0], [2000.0, 0.0]),
        ([2000.0, 0.0], [1000.0, 1000.0]),
        ([1000.0, 1000.0], [0.0, 2000.0]),
        ([0.0, 2000.0], [0.0, 0.0]),
    ]);
    assert!(traced(&eight).len() > 1);
}

#[test]
fn round_walls_and_only_the_chosen_lines() {
    let circle = [SketchEntity::Circle { id: "c".into(), c: [0.0, 0.0], r: 3000.0 }];
    let w = traced(&circle);
    assert!(w[0].closed && w[0].path.len() == ARC_SEGS);
    let two = lines(&[([0.0, 0.0], [1000.0, 0.0]), ([0.0, 900.0], [3000.0, 900.0])]);
    let one = walls_from_lines(&two, &["e_1".into()], WallSpec::default()).unwrap();
    assert_eq!(one.iter().flat_map(Wall::lengths).collect::<Vec<_>>(), [3000.0]);
    assert!(walls_from_lines(&two, &["x".into()], WallSpec::default()).is_err());
}
