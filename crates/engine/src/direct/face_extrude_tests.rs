//! 旋轉成形的平面往外／往內擠出：方向要和畫面上看到的面朝向一致。

use super::*;
use geom::{Axis3D, Operand, ProfileRef, SketchEntity};

const ID: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// 階梯軸：兩端半徑 8.5 與 9.3，總長 120，繞自己的長邊旋轉。
fn shaft(k: &mut OcctManifoldKernel, axis_dir: f64, angle: f64) -> Geom {
    let pts = [[0.0, 0.0], [120.0, 0.0], [120.0, 9.3], [22.0, 9.3], [20.0, 8.5], [0.0, 8.5]];
    let entities: Vec<SketchEntity> = (0..pts.len())
        .map(|i| SketchEntity::Line { id: format!("l{i}"), a: pts[i], b: pts[(i + 1) % pts.len()] })
        .collect();
    let point = k.sketch_regions(&entities).unwrap()[0].point;
    Geom::Revolve {
        profile: ProfileRef { entities, point },
        axis: Axis3D { p: [60.0, 0.0, 0.0], d: [axis_dir, 0.0, 0.0] },
        angle,
    }
}

fn push(base: &Geom, face: u32, dist: f64) -> Geom {
    Geom::FaceExtrude { native_ids: false, outward: true, base: Box::new(base.clone()), face, dist, draft: 0.0 }
}

/// 顯示網格中每個平面的（編號, 面上一點, 朝外法線），也就是使用者點到的面。
fn planar_faces(mesh: &geom::DisplayMesh) -> Vec<(u32, [f64; 3], [f64; 3])> {
    let at = |v: &[f32], i: usize| [v[i * 3], v[i * 3 + 1], v[i * 3 + 2]].map(f64::from);
    let mut out = Vec::new();
    for (fi, range) in mesh.faces.iter().enumerate() {
        let start = range.start as usize * 3;
        let corners: Vec<usize> = mesh.indices[start..start + range.count as usize * 3].iter().map(|&i| i as usize).collect();
        let n = at(&mesh.normals, corners[0]);
        if corners.iter().all(|&i| dot(at(&mesh.normals, i), n) > 0.999_999) {
            out.push((fi as u32, at(&mesh.positions, corners[0]), n));
        }
    }
    out
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// 擠出塊沿面法線的範圍（面本身為 0，朝外為正）。
fn reach(k: &mut OcctManifoldKernel, tool: &Geom, p: [f64; 3], n: [f64; 3]) -> (f64, f64) {
    let mesh = k.mesh(tool).unwrap().mesh;
    mesh.positions.chunks_exact(3).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| {
        let h = dot([0, 1, 2].map(|c| f64::from(q[c]) - p[c]), n);
        (lo.min(h), hi.max(h))
    })
}

#[test]
fn revolved_planar_faces_extrude_along_the_visible_normal() {
    let mut k = OcctManifoldKernel::new();
    for (axis_dir, angle, planes) in [(1.0, 360.0, 2), (-1.0, 360.0, 2), (1.0, 90.0, 4), (-1.0, 90.0, 4), (1.0, -90.0, 4)] {
        let base = shaft(&mut k, axis_dir, angle);
        let mesh = k.mesh(&base).unwrap().mesh;
        let faces = planar_faces(&mesh);
        assert_eq!(faces.len(), planes, "axis={axis_dir} angle={angle}");
        for (face, p, n) in faces {
            let ctx = format!("axis={axis_dir} angle={angle} face={face}");
            let (lo, hi) = reach(&mut k, &push(&base, face, 5.0), p, n);
            assert!(lo.abs() < 1e-3 && (hi - 5.0).abs() < 1e-3, "往外 {ctx}: {lo}..{hi}");
            let (lo, hi) = reach(&mut k, &push(&base, face, -5.0), p, n);
            assert!(hi.abs() < 1e-3 && (lo + 5.0).abs() < 1e-3, "往內 {ctx}: {lo}..{hi}");
        }
    }
}

/// 使用者的操作：端面往外拉要變長、往內推要變短，體積差等於端面積乘距離。
#[test]
fn pushing_and_pulling_a_revolved_end_changes_the_solid() {
    let mut k = OcctManifoldKernel::new();
    let base = shaft(&mut k, -1.0, 360.0);
    let mesh = k.mesh(&base).unwrap().mesh;
    for (face, p, _) in planar_faces(&mesh) {
        let r: f64 = if p[0] < 60.0 { 8.5 } else { 9.3 };
        let area = std::f64::consts::PI * r * r;
        for (op, dist) in [(BoolOp::Union, 18.0), (BoolOp::Cut, -18.0)] {
            let edited = Geom::Bool {
                op,
                groups: vec![
                    vec![Operand { geom: base.clone(), m: ID }],
                    vec![Operand { geom: push(&base, face, dist), m: ID }],
                ],
            };
            let got = k.mesh(&edited).unwrap().mesh.volume - mesh.volume;
            assert!((got - area * dist).abs() < 1.0, "face={face} dist={dist} 體積差={got}");
        }
    }
}

/// 0.40.7 以前的檔案（沒有 outward 欄位）：往內推當時沒有效果，後一步又記著當時的面編號。
/// 重算要得到同樣的實體，不能變形或因編號錯位而失敗；同一顆再做新的擠出則方向正確。
#[test]
fn files_saved_before_the_fix_rebuild_unchanged() {
    let mut k = OcctManifoldKernel::new();
    let base = shaft(&mut k, -1.0, 360.0);
    let mesh = k.mesh(&base).unwrap().mesh;
    let legacy = |g: &Geom, face: u32, dist: f64| -> Geom {
        let mut v = serde_json::to_value(push(g, face, dist)).unwrap();
        v.as_object_mut().unwrap().remove("outward").unwrap();
        serde_json::from_value(v).unwrap()
    };
    let join = |op: BoolOp, a: &Geom, b: Geom| Geom::Bool {
        op,
        groups: vec![vec![Operand { geom: a.clone(), m: ID }], vec![Operand { geom: b, m: ID }]],
    };
    // 舊算法會往反方向長的那一端
    let (face, p, n) = planar_faces(&mesh)
        .into_iter()
        .find(|&(face, p, n)| reach(&mut k, &legacy(&base, face, -5.0), p, n).1 > 1.0)
        .expect("應有一端是左手座標平面");
    let cut = join(BoolOp::Cut, &base, legacy(&base, face, -18.0));
    let old = join(BoolOp::Union, &cut, legacy(&cut, face, 63.0));
    let rebuilt = k.mesh(&old).unwrap().mesh;
    assert!((rebuilt.volume - mesh.volume).abs() < 1.0, "{} / {}", rebuilt.volume, mesh.volume);

    let (face, ..) = planar_faces(&rebuilt).into_iter().find(|&(_, _, m)| dot(m, n) > 0.9).unwrap();
    let longer = k.mesh(&join(BoolOp::Union, &old, push(&old, face, 20.0))).unwrap().mesh;
    let r: f64 = if p[0] < 60.0 { 8.5 } else { 9.3 };
    let want = std::f64::consts::PI * r * r * 20.0;
    assert!((longer.volume - rebuilt.volume - want).abs() < 1.0, "{}", longer.volume);
}
