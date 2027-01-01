use super::*;

fn wall(path: &[Vec2], closed: bool, align: WallAlign) -> Wall {
    Wall { path: path.to_vec(), closed, t: 200.0, h: 3000.0, align, cuts: Vec::new() }
}

/// 輪廓圍起來的面積（封閉的牆扣掉裡面）。
fn area(w: &Wall) -> f64 {
    let loops = w.outline(&w.check().unwrap()).unwrap();
    let one = |l: &Vec<Vec2>| (0..l.len()).map(|i| DVec2::from_array(l[i]).perp_dot(DVec2::from_array(l[(i + 1) % l.len()]))).sum::<f64>().abs() / 2.0;
    let mut a: Vec<f64> = loops.iter().map(one).collect();
    a.sort_by(f64::total_cmp);
    a.pop().unwrap() - a.iter().sum::<f64>()
}

const ROOM: [Vec2; 4] = [[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]];

#[test]
fn corners_join_and_the_line_can_be_on_either_side() {
    let l = [[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0]];
    assert!((area(&wall(&l, false, WallAlign::Center)) - 7000.0 * 200.0).abs() < 1e-6);
    for (align, size) in [(WallAlign::Center, 14000.0), (WallAlign::Left, 13200.0), (WallAlign::Right, 14800.0)] {
        assert!((area(&wall(&ROOM, true, align)) - size * 200.0).abs() < 1e-6, "{align:?}");
    }
}

#[test]
fn impossible_walls_are_refused() {
    let bad = |path: &[Vec2], closed| wall(path, closed, WallAlign::Center).geom().unwrap_err();
    assert!(bad(&[[0.0, 0.0]], false).contains("兩個點"));
    assert!(bad(&[[0.0, 0.0], [0.0, 0.0]], false).contains("重複"));
    assert!(bad(&[[0.0, 0.0], [900.0, 0.0], [10.0, 0.0]], false).contains("折返"));
    // 轉角之間的距離比牆厚還短：往回繞的接不起來，錯開一小段的可以
    assert!(bad(&[[0.0, 0.0], [1000.0, 0.0], [1000.0, 50.0], [0.0, 50.0]], false).contains("太厚"));
    assert!(wall(&[[0.0, 0.0], [1000.0, 0.0], [1000.0, 50.0], [2000.0, 50.0]], false, WallAlign::Center).geom().is_ok());
    let knot = [[0.0, 0.0], [4000.0, 0.0], [4000.0, 2000.0], [2000.0, 2000.0], [2000.0, -2000.0]];
    assert!(bad(&knot, false).contains("交叉"));
    let thin = Wall { t: 0.0, ..wall(&ROOM, true, WallAlign::Center) };
    assert!(thin.geom().is_err());
}

#[test]
fn a_cut_goes_through_the_wall_at_its_place() {
    let mut w = wall(&ROOM, true, WallAlign::Left);
    let spot = Spot { seg: 1, along: 1000.0, sill: 0.0 };
    w.cuts = vec![Cut { spot, w: 900.0, h: 2100.0 }];
    let Geom::Bool { op: BoolOp::Cut, groups } = w.geom().unwrap() else { panic!("要是切掉的形狀") };
    assert_eq!(groups.len(), 2);
    let m = DMat4::from_cols_array(&groups[1][0].m);
    // 第二段往 +Y 走，牆在左邊（-X 方向）；門洞的刀具往下多出一點
    assert!(m.w_axis.truncate().distance(DVec3::new(3900.0, 1000.0, -1.0)) < 1e-9);
    assert!(m.transform_vector3(DVec3::X).distance(DVec3::Y) < 1e-9);
}

#[test]
fn an_opening_lands_on_the_closest_wall_that_has_room() {
    let w = wall(&ROOM, true, WallAlign::Center);
    let (spot, far) = w.nearest(DVec3::new(4050.0, 1500.0, 900.0), 1200.0, 1200.0).unwrap();
    assert_eq!((spot, far), (Spot { seg: 1, along: 1500.0, sill: 900.0 }, 0.0));
    let (spot, _) = w.nearest(DVec3::new(3500.0, 0.0, 2500.0), 1200.0, 1200.0).unwrap();
    assert_eq!(spot, Spot { seg: 0, along: 3400.0, sill: 1800.0 }, "超出牆的推回來");
    let (spot, _) = w.nearest(DVec3::new(50.0, -100.0, 0.0), 1200.0, 1200.0).unwrap();
    assert_eq!(spot, Spot { seg: 0, along: 600.0, sill: 0.0 }, "點在牆角邊也放得上去");
    assert!(w.nearest(DVec3::new(2000.0, 0.0, 5000.0), 900.0, 2100.0).is_none(), "整個離開牆的上面");
    assert!(w.nearest(DVec3::new(2000.0, 1500.0, 0.0), 900.0, 2100.0).is_none(), "離牆太遠");
    assert!(w.nearest(DVec3::ZERO, 900.0, 3100.0).is_none(), "比牆高");
    assert_eq!(w.drop_spot(DVec3::new(2000.0, 0.0, 1700.0), OpeningKind::Door, 900.0, 2100.0).unwrap().sill, 0.0);
    assert!(w.drop_spot(DVec3::new(2000.0, 0.0, 0.0), OpeningKind::Window, 5000.0, 1200.0).is_err());
}

#[test]
fn changing_one_length_keeps_the_other_walls() {
    let mut open = wall(&ROOM, false, WallAlign::Center);
    open.set_length(0, 5000.0).unwrap();
    assert_eq!(open.lengths(), [5000.0, 3000.0, 4000.0]);
    let mut room = wall(&ROOM, true, WallAlign::Center);
    room.set_length(0, 5000.0).unwrap();
    assert_eq!(room.lengths(), [5000.0, 3000.0, 5000.0, 3000.0]);
    assert!(room.set_length(9, 100.0).is_err() && room.set_length(0, f64::NAN).is_err());
}

#[test]
fn area_and_volume_subtract_cuts_and_handle_invalid_walls() {
    let mut w = wall(&ROOM, true, WallAlign::Center);
    assert!((w.total_length() - 14000.0).abs() < 1e-6);
    assert!((w.plan_area() - 14000.0 * 200.0).abs() < 1e-6);
    assert!((w.face_area() - 14000.0 * 3000.0).abs() < 1e-6);
    assert!((w.volume() - 14000.0 * 3000.0 * 200.0).abs() < 1e-3);

    w.cuts = vec![Cut { spot: Spot { seg: 0, along: 1000.0, sill: 0.0 }, w: 900.0, h: 2100.0 }];
    let net_area = 14000.0 * 3000.0 - 900.0 * 2100.0;
    assert!((w.face_area() - net_area).abs() < 1e-6);
    assert!((w.volume() - net_area * 200.0).abs() < 1e-3);

    // Oversized cut clamps to zero instead of negative
    w.cuts = vec![Cut { spot: Spot { seg: 0, along: 1000.0, sill: 0.0 }, w: 20000.0, h: 3000.0 }];
    assert_eq!(w.face_area(), 0.0);
    assert_eq!(w.volume(), 0.0);

    let bad = Wall { t: 0.0, ..wall(&ROOM, true, WallAlign::Center) };
    assert_eq!(bad.plan_area(), 0.0);
    assert_eq!(bad.face_area(), 0.0);
    assert_eq!(bad.volume(), 0.0);
}
