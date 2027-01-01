//! 擠出草圖的線：把選到的線分成一條一條，再各自拉成面。

use super::{LOOP_JOIN_TOL, NurbsSurfaceData, joined, pulled};
use crate::SketchEntity;
use crate::sketch::{dist2, entity_ends, entity_id};
use glam::{DMat4, DVec3};

/// 首尾相接的線分成一組；三條以上碰在一起的岔路口不往下接。
fn chains(ents: &[SketchEntity]) -> Vec<Vec<SketchEntity>> {
    let ends: Vec<_> = ents.iter().map(entity_ends).collect();
    let touching = |p| ends.iter().flatten().filter(|q| dist2(p, **q) < LOOP_JOIN_TOL).count();
    let joins = |a: usize, b: usize| {
        ends[a].iter().any(|p| touching(*p) == 2 && ends[b].iter().any(|q| dist2(*p, *q) < LOOP_JOIN_TOL))
    };
    let mut left: Vec<usize> = (0..ents.len()).collect();
    let mut out = Vec::new();
    while !left.is_empty() {
        let mut group = vec![left.remove(0)];
        let mut k = 0;
        while k < group.len() {
            let (near, far): (Vec<usize>, Vec<usize>) = left.iter().copied().partition(|&j| joins(group[k], j));
            left = far;
            group.extend(near);
            k += 1;
        }
        group.sort_unstable();
        out.push(group.into_iter().map(|i| ents[i].clone()).collect());
    }
    out
}

/// `picked` 這幾條線往草圖法向拉 `dist`，每一串相接的線一個曲面；空的是全部。
/// `connected` 連同和它們相接的線一起拉。
pub fn pulled_lines(
    ents: &[SketchEntity],
    picked: &[String],
    connected: bool,
    world: &DMat4,
    dist: f64,
) -> Result<Vec<NurbsSurfaceData>, String> {
    let wanted = |e: &SketchEntity| picked.is_empty() || picked.iter().any(|id| id == entity_id(e));
    let groups: Vec<Vec<SketchEntity>> = if connected {
        chains(ents).into_iter().filter(|g| g.iter().any(wanted)).collect()
    } else {
        chains(&ents.iter().filter(|e| wanted(e)).cloned().collect::<Vec<_>>())
    };
    if groups.is_empty() {
        return Err("找不到要擠出的線段".into());
    }
    let by = (world.transform_vector3(DVec3::Z).normalize_or_zero() * dist).to_array();
    groups.iter().map(|g| pulled(&joined(g)?.transformed(&world.to_cols_array()), by)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, a: [f64; 2], b: [f64; 2]) -> SketchEntity {
        SketchEntity::Line { id: id.into(), a, b }
    }

    fn faces(ents: &[SketchEntity], picked: &[&str], connected: bool) -> Vec<usize> {
        let picked: Vec<String> = picked.iter().map(|s| (*s).to_owned()).collect();
        let out = pulled_lines(ents, &picked, connected, &DMat4::IDENTITY, 10.0).unwrap();
        out.iter().map(|s| crate::nurbs::patch_mesh(s).faces.len()).collect()
    }

    fn corner() -> Vec<SketchEntity> {
        vec![
            line("a", [0.0, 0.0], [50.0, 0.0]),
            line("b", [50.0, 0.0], [50.0, 30.0]),
            line("c", [50.0, 30.0], [0.0, 30.0]),
            line("far", [200.0, 0.0], [200.0, 30.0]),
        ]
    }

    #[test]
    fn only_the_picked_lines_are_pulled() {
        let ents = corner();
        assert_eq!(faces(&ents, &["b"], false), [1]);
        assert_eq!(faces(&ents, &["a", "b"], false), [2], "相接的兩條是一個曲面");
        assert_eq!(faces(&ents, &["a", "c"], false), [1, 1], "沒相接的各自一個");
        assert_eq!(faces(&ents, &["b"], true), [3], "連同相接的線");
        assert_eq!(faces(&ents, &[], false), [3, 1], "沒指定就是全部");
        assert!(pulled_lines(&ents, &["gone".into()], false, &DMat4::IDENTITY, 10.0).is_err());
    }

    #[test]
    fn a_fork_is_split_instead_of_failing() {
        let mut ents = corner();
        ents.push(line("branch", [50.0, 0.0], [90.0, 0.0]));
        assert_eq!(faces(&ents, &[], false), [1, 2, 1, 1]);
    }
}
