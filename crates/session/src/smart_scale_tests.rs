//! 轉過的自由曲面沿世界軸智慧縮放：單筆 Undo、無效輸入不留痕。

use crate::{Command, Session};
use geom::nurbs::NurbsSurfaceData;

fn rotated_surface() -> (Session, String) {
    let surface = NurbsSurfaceData {
        split: false,
        degree_u: 1,
        degree_v: 1,
        knots_u: vec![0.0, 0.0, 1.0, 1.0],
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
        count_u: 2,
        count_v: 2,
        points: vec![[0.0, 0.0, 0.0], [0.0, 20.0, 0.0], [50.0, 0.0, 0.0], [50.0, 20.0, 5.0]],
        weights: vec![1.0; 4],
    };
    let mut s = Session::default();
    s.execute(Command::AddNurbs { surface, capped: false }).unwrap();
    let id = s.selection[0].clone();
    s.execute(Command::Rotate { ids: vec![id.clone()], axis: [0.0, 0.0, 1.0], angle_deg: 30.0, pivot: [0.0; 3] }).unwrap();
    (s, id)
}

#[test]
fn world_smart_scale_is_one_undo_and_rejects_bad_input() {
    let (mut s, id) = rotated_surface();
    let before = s.doc.nodes.clone();
    let cmd = |factor, offset| Command::SmartScaleWorld { id: id.clone(), factor, offset };
    assert!(s.execute(cmd([0.0, 1.0, 1.0], [0.0; 3])).is_err());
    assert!(s.execute(cmd([1.0; 3], [0.0; 3])).is_err());
    assert!(s.doc.nodes == before, "被擋下的指令不能改文件");

    s.execute(cmd([2.0, 1.0, 1.0], [0.0; 3])).unwrap();
    let t = s.doc.get(&id).unwrap().transform().clone();
    assert_eq!((t.q, t.s), ([0.0, 0.0, 0.0, 1.0], [2.0, 1.0, 1.0]));
    s.execute(Command::Undo).unwrap();
    // 復原快照走 JSON，旋轉的四元數來回一次可能差最後一位，所以擺放用容差比、其餘要完全相同
    let mut undone = s.doc.nodes.clone();
    assert_eq!(undone.len(), 1);
    let (was, now) = (before[0].transform().clone(), undone[0].transform().clone());
    let pairs = was.p.iter().zip(&now.p).chain(was.q.iter().zip(&now.q)).chain(was.s.iter().zip(&now.s));
    for (a, b) in pairs {
        assert!((a - b).abs() < 1e-12, "復原後擺放不同：{was:?} → {now:?}");
    }
    *undone[0].transform_mut() = was;
    assert!(undone == before, "一次復原就要回到原狀");
}
