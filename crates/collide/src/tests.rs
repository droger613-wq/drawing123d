//! 規劃 P1a 角度驗收與限制案例。

use crate::mesh::MeshData;
use crate::shape::{self, ShapeMode};
use crate::sweep::{SweepBody, sweep};
use crate::*;
use geom::anim::math::{self, M4};
use std::sync::Arc;

/// 以中心與半邊長建立方塊網格（三角形朝外）。
fn box_mesh(c: [f64; 3], h: [f64; 3]) -> MeshData {
    let mut m = MeshData::default();
    add_box(&mut m, c, h);
    m.closed = true;
    m
}

fn add_box(m: &mut MeshData, c: [f64; 3], h: [f64; 3]) {
    let b = m.verts.len() as u32;
    for k in 0..8 {
        m.verts.push([
            c[0] + if k & 1 == 0 { -h[0] } else { h[0] },
            c[1] + if k & 2 == 0 { -h[1] } else { h[1] },
            c[2] + if k & 4 == 0 { -h[2] } else { h[2] },
        ]);
    }
    for f in [
        [0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4],
        [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5],
    ] {
        m.tris.push([b + f[0], b + f[1], b + f[2]]);
    }
}

fn body(id: &str, m: &MeshData, mode: ShapeMode) -> SweepBody {
    SweepBody {
        r#ref: BodyRef {
            id: id.into(),
            name: id.into(),
        },
        shape: Some(Arc::new(shape::build(m, [1.0; 3], mode).unwrap())),
        scale: [1.0; 3],
    }
}

fn ease(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// 門 564×18×600，鉸鏈在左外緣，1 秒內轉 −90°；牆面在 y = −600。
/// 首次接觸角 asin(400/564) = 45.1715°。
fn door_case(eased: bool, mode: ShapeMode) -> (CollideReport, f64) {
    let door = box_mesh([0.0, -191.0, 600.0], [282.0, 9.0, 300.0]);
    let wall = box_mesh([0.0, -650.0, 600.0], [2000.0, 50.0, 2000.0]);
    let bodies = vec![body("door", &door, mode), body("wall", &wall, ShapeMode::Mesh)];
    let pivot = [-282.0, -200.0, 0.0];
    let poses = move |t: f64| -> Vec<M4> {
        let u = if eased { ease(t) } else { t.clamp(0.0, 1.0) };
        let r = math::rotation_about(pivot, [0.0, 0.0, 1.0], -std::f64::consts::FRAC_PI_2 * u);
        vec![r, math::IDENTITY]
    };
    let rep = sweep(
        &bodies,
        &poses,
        0.0,
        1.0,
        &[0.0, 1.0],
        &CollideOpts::default(),
        &Control::default(),
        Vec::new(),
    );
    (rep, (400.0f64 / 564.0).asin().to_degrees())
}

#[test]
fn 門撞牆首次接觸角誤差小於半度() {
    for eased in [false, true] {
        for mode in [ShapeMode::Mesh, ShapeMode::Hull, ShapeMode::Convex] {
            let (rep, expected) = door_case(eased, mode);
            assert_eq!(rep.verdict, Verdict::Contact, "{eased} {mode:?}");
            let e = &rep.events[0];
            assert_eq!(e.kind, EventKind::Contact);
            assert_eq!((e.a.id.as_str(), e.b.id.as_str()), ("door", "wall"));
            let err = (e.a_motion.angle_deg - expected).abs();
            assert!(err < 0.5, "eased={eased} {mode:?}: {} vs {expected}", e.a_motion.angle_deg);
            // 實際精度遠高於驗收門檻
            assert!(err < 0.01, "eased={eased} {mode:?}: err {err}");
            let p = e.point.expect("point");
            assert!((p[1] + 600.0).abs() < 0.1, "接觸點在牆面：{p:?}");
        }
    }
}

#[test]
fn 結果與初始區間無關() {
    // 段落切點不同（模擬不同的播放幀率切法），結果時間相同
    let door = box_mesh([0.0, -191.0, 600.0], [282.0, 9.0, 300.0]);
    let wall = box_mesh([0.0, -650.0, 600.0], [2000.0, 50.0, 2000.0]);
    let bodies = vec![
        body("door", &door, ShapeMode::Mesh),
        body("wall", &wall, ShapeMode::Mesh),
    ];
    let poses = |t: f64| -> Vec<M4> {
        let r = math::rotation_about([-282.0, -200.0, 0.0], [0.0, 0.0, 1.0], -1.5707963 * ease(t));
        vec![r, math::IDENTITY]
    };
    let mut ts = Vec::new();
    for fps in [24.0, 30.0, 60.0] {
        let breaks: Vec<f64> = (0..=fps as usize).map(|k| k as f64 / fps).collect();
        let rep = sweep(&bodies, &poses, 0.0, 1.0, &breaks, &CollideOpts::default(), &Control::default(), vec![]);
        ts.push(rep.events[0].t);
    }
    assert!(ts.iter().all(|t| (t - ts[0]).abs() < 1e-6), "{ts:?}");
}

#[test]
fn 高速穿越薄板也找得到() {
    // 2 mm 薄板；方塊在 1/30 秒內移動 200 mm，兩端都不重疊
    let plate = box_mesh([0.0; 3], [200.0, 1.0, 200.0]);
    let cube = box_mesh([0.0; 3], [20.0, 20.0, 20.0]);
    let bodies = vec![body("cube", &cube, ShapeMode::Mesh), body("plate", &plate, ShapeMode::Mesh)];
    let dur = 1.0 / 30.0;
    let poses = move |t: f64| vec![math::translation([0.0, -100.0 + 200.0 * (t / dur).clamp(0.0, 1.0), 0.0]), math::IDENTITY];
    let rep = sweep(&bodies, &poses, 0.0, dur, &[], &CollideOpts::default(), &Control::default(), vec![]);
    assert_eq!(rep.verdict, Verdict::Contact);
    // 接觸容差 0.01 mm：距離剛好進入容差的時刻
    let expected = (100.0 - 20.0 - 1.0 - 0.01) / 200.0 * dur;
    assert!((rep.events[0].t - expected).abs() < 1e-6, "{} vs {expected}", rep.events[0].t);
}

fn slide_pair(a: MeshData, b: MeshData, start: [f64; 3], opts: CollideOpts) -> CollideReport {
    let bodies = vec![body("a", &a, ShapeMode::Mesh), body("b", &b, ShapeMode::Mesh)];
    let poses = move |t: f64| vec![math::translation([start[0], start[1] + 50.0 * t, start[2]]), math::IDENTITY];
    sweep(&bodies, &poses, 0.0, 1.0, &[], &opts, &Control::default(), vec![])
}

#[test]
fn 初始貼合與起始穿插分開標示() {
    let a = box_mesh([0.0; 3], [10.0; 3]);
    let rep = slide_pair(a.clone(), a.clone(), [20.0, 0.0, 0.0], CollideOpts::default());
    assert_eq!(rep.events.len(), 1);
    assert_eq!(rep.events[0].kind, EventKind::InitialTouch);
    let rep = slide_pair(a.clone(), a.clone(), [15.0, 0.0, 0.0], CollideOpts::default());
    assert_eq!(rep.events[0].kind, EventKind::InitialOverlap);
    assert!((rep.events[0].depth.unwrap() - 5.0).abs() < 1e-6);
    // 完全包覆：表面不相交，仍是起始重疊
    let small = box_mesh([0.0; 3], [2.0; 3]);
    let rep = slide_pair(small, a, [0.0, 0.0, 0.0], CollideOpts::default());
    assert_eq!(rep.events[0].kind, EventKind::InitialOverlap);
    // 十字交叉：兩根長條互相穿過，頂點都不在對方內部
    let bar = box_mesh([0.0; 3], [50.0, 5.0, 5.0]);
    let bodies = vec![body("x", &bar, ShapeMode::Mesh), body("y", &bar, ShapeMode::Mesh)];
    let poses = |t: f64| {
        let r = math::rotation_about([0.0; 3], [0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2);
        vec![math::mul(&math::translation([0.0, 0.0, 100.0 * t]), &r), math::IDENTITY]
    };
    let rep = sweep(&bodies, &poses, 0.0, 1.0, &[], &CollideOpts::default(), &Control::default(), vec![]);
    assert_eq!(rep.events[0].kind, EventKind::InitialOverlap);
}

#[test]
fn 忽略配對只作用於這次查詢() {
    let a = box_mesh([0.0; 3], [10.0; 3]);
    let opts = CollideOpts {
        ignore: vec![("b".into(), "a".into())],
        ..Default::default()
    };
    // 由 y = −60 往 +y 移 50 mm，t ≈ 0.8 時碰到
    let rep = slide_pair(a.clone(), a.clone(), [0.0, -60.0, 0.0], opts);
    assert!(rep.events.is_empty());
    assert_eq!(rep.stats.pairs_ignored, 1);
    assert_eq!(rep.verdict, Verdict::NoContact);
    let rep = slide_pair(a.clone(), a, [0.0, -60.0, 0.0], CollideOpts::default());
    assert_eq!(rep.verdict, Verdict::Contact);
    assert!((rep.events[0].t - 39.99 / 50.0).abs() < 1e-6);
    assert!((rep.events[0].a_motion.travel_mm - 39.99).abs() < 1e-4);
}

/// U 形槽：底 100×10、兩支 40×50、間隙 20 mm；直徑 10 的銷從上方插入。
fn u_slot() -> MeshData {
    let mut m = MeshData::default();
    add_box(&mut m, [0.0, -15.0, 0.0], [50.0, 5.0, 5.0]);
    add_box(&mut m, [-30.0, 15.0, 0.0], [20.0, 25.0, 5.0]);
    add_box(&mut m, [30.0, 15.0, 0.0], [20.0, 25.0, 5.0]);
    m
}

#[test]
fn 銷穿過槽口時三角網格不誤報_凸包會() {
    let pin = box_mesh([0.0; 3], [5.0, 4.0, 5.0]);
    let poses = |t: f64| vec![math::translation([0.0, 60.0 - 55.0 * t, 0.0]), math::IDENTITY];
    let run = |mode| {
        let bodies = vec![body("pin", &pin, ShapeMode::Mesh), body("slot", &u_slot(), mode)];
        sweep(&bodies, &poses, 0.0, 1.0, &[], &CollideOpts::default(), &Control::default(), vec![])
    };
    // 銷底 y = 56 − 55t − 0 … 底座頂面 y = −10：t = (60 − 4 + 10)/55 > 1，不會碰到
    let rep = run(ShapeMode::Mesh);
    assert_eq!(rep.verdict, Verdict::NoContact, "{:?}", rep.events);
    let rep = run(ShapeMode::Hull);
    assert_eq!(rep.verdict, Verdict::Contact, "凸包填滿槽口");
}

#[test]
fn 縮放改變的區間列為未驗證_不算安全() {
    let a = box_mesh([0.0; 3], [10.0; 3]);
    let bodies = vec![body("a", &a, ShapeMode::Mesh), body("b", &a, ShapeMode::Mesh)];
    let poses = |t: f64| {
        let s = if t > 0.5 { 1.0 + (t - 0.5) } else { 1.0 };
        vec![math::mul(&math::translation([100.0 - 10.0 * t, 0.0, 0.0]), &math::diag_scale([s, s, s])), math::IDENTITY]
    };
    let rep = sweep(&bodies, &poses, 0.0, 1.0, &[], &CollideOpts::default(), &Control::default(), vec![]);
    assert_eq!(rep.verdict, Verdict::Unverified);
    let l = &rep.limitations[0];
    assert_eq!(l.code, LimitCode::ScaleChange);
    assert!(l.t0 >= 0.4 && l.t0 <= 0.5 && (l.t1 - 1.0).abs() < 1e-9, "{l:?}");
}

#[test]
fn 一起移動的零件不互相回報() {
    let a = box_mesh([0.0; 3], [10.0; 3]);
    let bodies = vec![body("drawer", &a, ShapeMode::Mesh), body("handle", &a, ShapeMode::Mesh)];
    let poses = |t: f64| {
        let m = math::translation([0.0, 100.0 * t, 0.0]);
        vec![m, math::mul(&m, &math::translation([20.0, 0.0, 0.0]))]
    };
    let rep = sweep(&bodies, &poses, 0.0, 1.0, &[], &CollideOpts::default(), &Control::default(), vec![]);
    assert!(rep.events.is_empty());
    assert_eq!(rep.stats.pairs_static, 1);
}

#[test]
fn 碰到就停只留最早的接觸() {
    let a = box_mesh([0.0; 3], [10.0; 3]);
    let bodies = vec![
        body("mover", &a, ShapeMode::Mesh),
        body("near", &a, ShapeMode::Mesh),
        body("far", &a, ShapeMode::Mesh),
    ];
    let poses = |t: f64| {
        vec![
            math::translation([200.0 * t, 0.0, 0.0]),
            math::translation([50.0, 0.0, 0.0]),
            math::translation([150.0, 0.0, 0.0]),
        ]
    };
    let all = sweep(&bodies, &poses, 0.0, 1.0, &[], &CollideOpts::default(), &Control::default(), vec![]);
    assert_eq!(all.events.len(), 2);
    let opts = CollideOpts {
        stop_at_first: true,
        ..Default::default()
    };
    let first = sweep(&bodies, &poses, 0.0, 1.0, &[], &opts, &Control::default(), vec![]);
    assert_eq!(first.events.len(), 1);
    assert_eq!(first.events[0].b.id, "near");
    assert!((first.events[0].t - 29.99 / 200.0).abs() < 1e-6);
}

#[test]
fn 起始貼合不算碰撞_也不擋住碰到就停() {
    let a = box_mesh([0.0; 3], [10.0; 3]);
    let bodies = vec![
        body("mover", &a, ShapeMode::Mesh),
        body("hinge", &a, ShapeMode::Mesh),
        body("wall", &a, ShapeMode::Mesh),
    ];
    // 方塊邊長 20：hinge 起始貼著 mover 左面，之後 mover 往 +x 離開；wall 在 x=50
    let poses = |t: f64| {
        vec![
            math::translation([200.0 * t, 0.0, 0.0]),
            math::translation([-20.0, 0.0, 0.0]),
            math::translation([50.0, 0.0, 0.0]),
        ]
    };
    let only_touch = sweep(&bodies[..2], &|t: f64| poses(t)[..2].to_vec(), 0.0, 1.0, &[], &CollideOpts::default(), &Control::default(), vec![]);
    assert_eq!(only_touch.events.len(), 1);
    assert_eq!(only_touch.events[0].kind, EventKind::InitialTouch);
    assert_eq!(only_touch.verdict, Verdict::NoContact, "起始貼合是允許的配合");
    let opts = CollideOpts {
        stop_at_first: true,
        ..Default::default()
    };
    let rep = sweep(&bodies, &poses, 0.0, 1.0, &[], &opts, &Control::default(), vec![]);
    assert_eq!(rep.verdict, Verdict::Contact);
    let contact: Vec<_> = rep.events.iter().filter(|e| e.kind == EventKind::Contact).collect();
    assert_eq!(contact.len(), 1, "{:?}", rep.events);
    assert_eq!(contact[0].b.id, "wall");
    assert!((contact[0].t - 29.99 / 200.0).abs() < 1e-6);
    assert!(rep.events.iter().any(|e| e.kind == EventKind::InitialTouch));
}

#[test]
fn 取消時不報為安全() {
    let a = box_mesh([0.0; 3], [10.0; 3]);
    let bodies = vec![body("a", &a, ShapeMode::Mesh), body("b", &a, ShapeMode::Mesh)];
    let poses = |t: f64| vec![math::translation([100.0 - 50.0 * t, 0.0, 0.0]), math::IDENTITY];
    let ctl = Control::default();
    ctl.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    let rep = sweep(&bodies, &poses, 0.0, 1.0, &[], &CollideOpts::default(), &ctl, vec![]);
    assert!(rep.cancelled);
    assert_eq!(rep.verdict, Verdict::Unverified);
}
