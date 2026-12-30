use super::*;
use geom::{BBox, DisplayMesh, FaceRange};
use glam::{Mat4, Quat};
use std::f32::consts::FRAC_PI_2;

/// 每個面各自一組三角形。
fn solid(faces: &[Vec<[Vec3; 3]>]) -> DisplayMesh {
    let mut start = 0;
    let ranges = faces.iter().map(|f| {
        let r = FaceRange { start, count: f.len() as u32 };
        start += r.count;
        r
    });
    let ranges: Vec<FaceRange> = ranges.collect();
    let positions: Vec<f32> = faces.iter().flatten().flatten().flat_map(|p| p.to_array()).collect();
    DisplayMesh {
        normals: vec![0.0; positions.len()],
        indices: (0..positions.len() as u32 / 3).collect(),
        positions,
        uv: Vec::new(),
        faces: ranges,
        edges: Vec::new(),
        edge_ranges: Vec::new(),
        volume: 0.0,
        bbox: BBox { min: [0.0; 3], max: [1.0; 3] },
    }
}

fn quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> Vec<[Vec3; 3]> {
    vec![[a, b, c], [a, c, d]]
}

/// 角落在原點、邊長 `s` 的方塊，面朝外。
fn cuboid(s: Vec3) -> DisplayMesh {
    let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z) * s;
    solid(&[
        quad(p(0., 0., 0.), p(0., 1., 0.), p(1., 1., 0.), p(1., 0., 0.)),
        quad(p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.)),
        quad(p(0., 0., 0.), p(1., 0., 0.), p(1., 0., 1.), p(0., 0., 1.)),
        quad(p(0., 1., 0.), p(0., 1., 1.), p(1., 1., 1.), p(1., 1., 0.)),
        quad(p(0., 0., 0.), p(0., 0., 1.), p(0., 1., 1.), p(0., 1., 0.)),
        quad(p(1., 0., 0.), p(1., 1., 0.), p(1., 1., 1.), p(1., 0., 1.)),
    ])
}

/// 軸在 Z、半徑 `r`、角度 0 到 `arc` 的圓柱側面；`hole` 時面朝內。
fn wall(r: f32, h: f32, arc: f32, n: usize, hole: bool) -> Vec<[Vec3; 3]> {
    let at = |i: usize, z: f32| {
        let a = arc * i as f32 / n as f32;
        Vec3::new(r * a.cos(), r * a.sin(), z)
    };
    let mut out: Vec<_> = (0..n).flat_map(|i| quad(at(i, 0.0), at(i + 1, 0.0), at(i + 1, h), at(i, h))).collect();
    if hole {
        out.iter_mut().for_each(|t| t.swap(1, 2));
    }
    out
}

/// 圓盤，朝 `up` 決定正反。
fn disc(r: f32, z: f32, n: usize, up: bool) -> Vec<[Vec3; 3]> {
    let at = |i: usize| {
        let a = std::f32::consts::TAU * i as f32 / n as f32;
        Vec3::new(r * a.cos(), r * a.sin(), z)
    };
    let c = Vec3::new(0.0, 0.0, z);
    (0..n).map(|i| if up { [c, at(i), at(i + 1)] } else { [c, at(i + 1), at(i)] }).collect()
}

fn find(a: (&DisplayMesh, Mat4), b: (&DisplayMesh, Mat4)) -> Vec<Contact> {
    let t = |id, (mesh, model)| SolidPickTarget { solid_id: id, top_id: id, mesh, model };
    let (a, b) = (t("a", a), t("b", b));
    contacts(&[&a], &[&b])
}

fn moved(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, y, z))
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 0.02
}

#[test]
fn shifted_boxes_share_only_the_overlap() {
    let m = cuboid(Vec3::splat(20.0));
    let tilt = Mat4::from_rotation_x(0.4);
    let c = find((&m, tilt), (&m, tilt * moved(20.0, 5.0, 8.0)));
    assert_eq!(c.len(), 1, "{c:?}");
    let c = &c[0];
    let p = |y: f32, z: f32| tilt.transform_point3(Vec3::new(20.0, y, z));
    assert!(near(c.center, p(12.5, 14.0)) && !c.line, "{c:?}");
    assert!((c.axis.x.abs() - 1.0).abs() < 1e-4);
    for want in [p(5.0, 8.0), p(20.0, 8.0), p(20.0, 20.0), p(5.0, 20.0)] {
        assert!(c.corners.iter().any(|q| near(*q, want)), "缺角點 {want:?}：{c:?}");
    }
    for want in [p(12.5, 8.0), p(12.5, 20.0), p(5.0, 14.0), p(20.0, 14.0)] {
        assert!(c.mids.iter().any(|q| near(*q, want)), "缺中點 {want:?}：{c:?}");
    }
    assert_eq!((c.corners.len(), c.mids.len(), c.edges.len()), (4, 4, 4), "{c:?}");
}

#[test]
fn apart_or_edge_to_edge_is_no_contact() {
    let m = cuboid(Vec3::splat(20.0));
    assert!(find((&m, Mat4::IDENTITY), (&m, moved(20.2, 0.0, 0.0))).is_empty());
    assert!(find((&m, Mat4::IDENTITY), (&m, moved(20.0, 20.0, 0.0))).is_empty());
    // 同一側朝同方向的面不是接觸
    assert!(find((&m, Mat4::IDENTITY), (&m, moved(5.0, 5.0, 0.0))).is_empty());
}

#[test]
fn a_round_foot_on_a_box_has_a_centre_but_no_corners() {
    let (m, foot) = (cuboid(Vec3::splat(20.0)), solid(&[wall(6.0, 10.0, std::f32::consts::TAU, 32, false), disc(6.0, 0.0, 32, false)]));
    let c = find((&m, Mat4::IDENTITY), (&foot, moved(9.0, 11.0, 20.0)));
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(near(c[0].center, Vec3::new(9.0, 11.0, 20.0)), "{c:?}");
    assert!(c[0].corners.is_empty() && c[0].mids.is_empty() && c[0].edges.len() == 32, "{c:?}");
}

/// 兩塊圓角相對滾動：接觸處是一條線，兩塊之間還差百分之一點五。
#[test]
fn two_rounded_corners_touch_along_a_line() {
    let m = solid(&[wall(15.0, 20.0, FRAC_PI_2, 12, false)]);
    let dir = Vec3::new(52f32.to_radians().cos(), 52f32.to_radians().sin(), 0.0);
    // 對面那塊轉半圈，圓角朝回來；軸向錯開 6
    let other = Mat4::from_translation(dir * 30.015 + Vec3::Z * 6.0) * Mat4::from_rotation_z(std::f32::consts::PI);
    let c = find((&m, Mat4::IDENTITY), (&m, other));
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(c[0].line && near(c[0].center, dir * 15.0075 + Vec3::Z * 13.0), "{c:?}");
    assert!(c[0].axis.z.abs() > 0.9999 && c[0].corners.len() == 2);
    // 圓角沒有朝向對方就不算
    let away = Mat4::from_translation(-dir * 30.0);
    assert!(find((&m, Mat4::IDENTITY), (&m, away)).is_empty());
}

#[test]
fn a_roller_on_a_table_touches_along_the_part_above_it() {
    let table = cuboid(Vec3::new(20.0, 20.0, 5.0));
    let roller = solid(&[wall(4.0, 30.0, std::f32::consts::TAU, 40, false)]);
    // 橫放，沿 X 從 10 到 40，只有 10 到 20 在桌上
    let model = moved(10.0, 8.0, 9.0) * Mat4::from_quat(Quat::from_rotation_y(FRAC_PI_2));
    let c = find((&roller, model), (&table, Mat4::IDENTITY));
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(c[0].line && near(c[0].center, Vec3::new(15.0, 8.0, 5.0)), "{c:?}");
}

#[test]
fn a_pin_in_its_hole_gives_the_shared_axis() {
    let hole = solid(&[wall(3.0, 20.0, std::f32::consts::TAU, 24, true)]);
    let pin = solid(&[wall(3.0, 40.0, std::f32::consts::TAU, 36, false)]);
    let c = find((&pin, moved(0.0, 0.0, -5.0)), (&hole, Mat4::IDENTITY));
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(near(c[0].center, Vec3::new(0.0, 0.0, 10.0)), "{c:?}");
    // 細的軸靠在孔壁上：接觸線在孔壁
    let thin = solid(&[wall(2.0, 20.0, std::f32::consts::TAU, 24, false)]);
    let c = find((&thin, moved(1.0, 0.0, 0.0)), (&hole, Mat4::IDENTITY));
    assert!(c.len() == 1 && near(c[0].center, Vec3::new(3.0, 0.0, 10.0)), "{c:?}");
}

#[test]
fn the_cursor_takes_the_centre_then_corners_then_the_edge() {
    let m = cuboid(Vec3::splat(20.0));
    let list = find((&m, moved(80.0, 90.0, 0.0)), (&m, moved(100.0, 90.0, 0.0)));
    let camera = Camera::default();
    let (w, h) = (1200.0, 800.0);
    let at = |p: Vec3, off: f32| {
        let s = camera.world_to_screen(p, w, h).unwrap();
        nearest(&list, &camera, w, h, [s[0] + off, s[1]], 16.0)
    };
    let centre = at(Vec3::new(100.0, 100.0, 10.0), 5.0).unwrap();
    assert_eq!(centre.at.kind, FaceSnapKind::ContactCenter);
    let corner = at(Vec3::new(100.0, 90.0, 20.0), 4.0).unwrap();
    assert_eq!(corner.at.kind, FaceSnapKind::ContactCorner);
    assert!(near(corner.at.point, Vec3::new(100.0, 90.0, 20.0)));
    let edge = at(Vec3::new(100.0, 95.0, 20.0), 0.0).unwrap();
    assert_eq!(edge.at.kind, FaceSnapKind::ContactEdge, "{edge:?}");
    assert!(near(edge.at.point, Vec3::new(100.0, 95.0, 20.0)) && edge.along.unwrap().y.abs() > 0.999);
    assert!(at(Vec3::new(140.0, 100.0, 10.0), 0.0).is_none());
}
