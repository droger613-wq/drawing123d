use super::super::tests::{cube, dynamic_cube, translate, wake_cube};
use super::super::{PhysResult, simulate};
use super::*;

const FRAME: f64 = 1.0 / 60.0;

fn settings() -> PhysSettings {
    PhysSettings { ground_height_mm: Some(0.0), ..Default::default() }
}

fn live(bodies: Vec<PhysBody>) -> Live {
    Live::new(bodies, &[], &settings()).unwrap()
}

/// 跑幾秒，收集途中碰到的。
fn run(l: &mut Live, secs: f64) -> Vec<(usize, Touch)> {
    (0..(secs / FRAME).round() as usize).flat_map(|_| l.advance(FRAME)).collect()
}

fn fixed(at: [f64; 16]) -> PhysBody {
    PhysBody::new(cube(100.0), at, PhysBodyKind::Fixed)
}

#[test]
fn matches_the_whole_simulation_at_any_frame_rate() {
    let mut ball = dynamic_cube(translate(10.0, 0.0, 500.0));
    ball.restitution = 0.5;
    ball.angvel = [1.0, 2.0, 0.5];
    let bodies = vec![ball, wake_cube(translate(40.0, 0.0, 50.0))];
    let r: PhysResult = simulate(&bodies, &[], &PhysSettings { duration: 1.0, ..settings() }, None).unwrap();
    for fps in [30.0, 60.0, 144.0] {
        let mut l = live(bodies.clone());
        (0..fps as usize).for_each(|_| drop(l.advance(1.0 / fps)));
        assert_eq!([l.world(0), l.world(1)].as_slice(), r.poses.last().unwrap(), "{fps}");
    }
}

#[test]
fn landing_is_reported_once() {
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 300.0)), fixed(translate(500.0, 0.0, 50.0))]);
    assert_eq!(run(&mut l, 1.5), [(0, Touch::Ground)]);
    assert!(l.touching(0, Touch::Ground) && !l.touching(0, Touch::Body(1)));
    // 本來就放在地上的不算碰到
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 50.0))]);
    assert_eq!(run(&mut l, 0.5), []);
}

#[test]
fn a_carried_body_pushes_and_is_seen_hitting_a_wall() {
    let bodies = vec![fixed(translate(-200.0, 0.0, 60.0)), dynamic_cube(translate(0.0, 0.0, 50.0)), fixed(translate(-200.0, 300.0, 60.0))];
    let mut l = live(bodies);
    for k in 1..=60 {
        l.carry(0, &translate(-200.0 + 4.0 * k as f64, 0.0, 60.0));
        l.advance(FRAME);
    }
    assert!((l.world(0)[12] - 40.0).abs() < 1e-6 && l.world(1)[12] > 130.0, "{}", l.world(1)[12]);
    l.release(0);
    assert_eq!(l.kind(0), PhysBodyKind::Fixed);
    // 被帶著走的碰到固定物件：不會被擋下，但要通知
    let mut hits = Vec::new();
    for k in 1..=60 {
        l.carry(0, &translate(40.0 - 4.0 * k as f64, 5.0 * k as f64, 60.0));
        hits.extend(l.advance(FRAME));
    }
    assert!(hits.contains(&(0, Touch::Body(2))), "{hits:?}");
}

#[test]
fn letting_go_keeps_the_speed() {
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 500.0))]);
    for k in 1..=30 {
        l.carry(0, &translate(10.0 * k as f64, 0.0, 500.0));
        l.advance(FRAME);
    }
    assert!((l.world(0)[14] - 500.0).abs() < 1e-6, "手拿著時不掉");
    l.release(0);
    assert!((l.velocity(0)[0] - 600.0).abs() < 5.0, "{:?}", l.velocity(0));
    run(&mut l, 0.2);
    assert!(l.world(0)[12] > 400.0 && l.world(0)[14] < 400.0);
}

#[test]
fn pushing_and_gravity_work_after_it_has_come_to_rest() {
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 50.0)), fixed(translate(0.0, 500.0, 50.0)), wake_cube(translate(0.0, -500.0, 50.0))]);
    run(&mut l, 3.0);
    assert!(l.push(0, [800.0, 0.0, 0.0]) && l.push(2, [0.0, 0.0, 1000.0]) && !l.push(1, [800.0, 0.0, 0.0]));
    assert!(!l.push(0, [f64::NAN, 0.0, 0.0]));
    run(&mut l, 0.1);
    assert!(l.world(0)[12] > 30.0 && l.world(2)[14] > 80.0);
    run(&mut l, 3.0);
    assert!((l.world(2)[14] - 50.0).abs() < 5.0, "推過之後也會掉下來");
    l.set_gravity([0.0, 0.0, 1000.0]);
    run(&mut l, 0.5);
    assert!(l.world(0)[14] > 100.0, "{}", l.world(0)[14]);
}

#[test]
fn a_fixed_body_can_start_falling_and_be_put_back() {
    let mut b = fixed(translate(0.0, 0.0, 500.0));
    let start = b.world;
    assert!(live(vec![b.clone()]).set_kind(0, PhysBodyKind::Dynamic).is_err(), "沒有密度");
    b.density = Some(1000.0);
    let mut l = live(vec![b]);
    run(&mut l, 0.5);
    assert_eq!(l.world(0), start);
    l.set_kind(0, PhysBodyKind::Dynamic).unwrap();
    run(&mut l, 1.5);
    assert!((l.world(0)[14] - 50.0).abs() < 5.0, "{}", l.world(0)[14]);
    l.put_back(0);
    assert_eq!((l.world(0), l.velocity(0)), (start, [0.0; 3]));
    assert_eq!(run(&mut l, 1.5), [(0, Touch::Ground)], "放回去會再掉一次");
    l.set_kind(0, PhysBodyKind::Fixed).unwrap();
    let z = l.world(0)[14];
    l.push(0, [0.0, 0.0, 900.0]);
    run(&mut l, 0.5);
    assert_eq!(l.world(0)[14], z);
}

#[test]
fn a_waiting_body_waits_again_after_being_put_back() {
    let mut l = live(vec![wake_cube(translate(0.0, 0.0, 300.0))]);
    run(&mut l, 0.5);
    assert!((l.world(0)[14] - 300.0).abs() < 1e-6);
    l.push(0, [100.0, 0.0, 0.0]);
    run(&mut l, 1.0);
    assert!(l.world(0)[14] < 100.0);
    l.put_back(0);
    run(&mut l, 0.5);
    assert!((l.world(0)[14] - 300.0).abs() < 1e-6);
}

#[test]
fn a_long_pause_is_not_caught_up() {
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 9000.0))]);
    l.advance(60.0);
    l.advance(f64::NAN);
    assert!(l.world(0)[14] > 8900.0);
}

#[test]
fn putting_a_body_back_on_the_ground_is_not_a_hit() {
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 50.0))]);
    run(&mut l, 0.2);
    l.push(0, [0.0, 0.0, 1500.0]);
    run(&mut l, 0.1);
    l.put_back(0);
    assert_eq!(run(&mut l, 0.5), []);
}

#[test]
fn passing_close_by_is_not_a_hit() {
    // 引擎會先把 20 mm 內的列成接觸：放在薄板上、從旁邊 10 mm 掠過都不算
    let mut plate = fixed(translate(0.0, 0.0, 5.0));
    plate.world = (glam::DMat4::from_translation(DVec3::new(0.0, 0.0, 5.0)) * glam::DMat4::from_scale(DVec3::new(4.0, 4.0, 0.1))).to_cols_array();
    let mut l = live(vec![plate, dynamic_cube(translate(0.0, 0.0, 160.0))]);
    assert_eq!(run(&mut l, 1.5), [(0, Touch::Body(1))]);
    assert!(l.touching(1, Touch::Body(0)) && !l.touching(1, Touch::Ground));

    let mut l = live(vec![fixed(translate(-300.0, 110.0, 200.0)), fixed(translate(0.0, 0.0, 200.0))]);
    let hits: Vec<_> = (1..=60)
        .flat_map(|k| {
            l.carry(0, &translate(-300.0 + 10.0 * k as f64, 110.0, 200.0));
            l.advance(FRAME)
        })
        .collect();
    assert_eq!(hits, []);
}

#[test]
fn hidden_bodies_let_others_through() {
    let mut l = live(vec![fixed(translate(0.0, 0.0, 150.0)), dynamic_cube(translate(0.0, 0.0, 400.0))]);
    l.set_present(0, false);
    assert_eq!(run(&mut l, 1.5), [(1, Touch::Ground)]);
    l.set_present(1, false);
    let at = l.world(1);
    l.set_gravity([0.0, 0.0, 5000.0]);
    run(&mut l, 0.3);
    assert_eq!(l.world(1), at);
    l.set_present(1, true);
    run(&mut l, 0.3);
    assert!(l.world(1)[14] > at[14] + 100.0);
}

#[test]
fn placing_jumps_without_throwing() {
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 50.0))]);
    l.place(0, &translate(900.0, 0.0, 300.0));
    assert_eq!(l.world(0)[12], 900.0);
    l.release(0);
    assert_eq!(l.velocity(0), [0.0; 3]);
    run(&mut l, 1.5);
    assert!((l.world(0)[12] - 900.0).abs() < 20.0 && (l.world(0)[14] - 50.0).abs() < 5.0);
}

#[test]
fn a_walker_stays_upright_and_is_stopped_by_a_wall() {
    // 高 100 的牆擋在前面
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 50.0)), fixed(translate(200.0, 0.0, 50.0))]);
    l.walk(0);
    for _ in 0..120 {
        let z = l.velocity(0)[2];
        l.set_velocity(0, [400.0, 0.0, z]);
        l.advance(FRAME);
    }
    let w = l.world(0);
    assert!((w[12] - 100.0).abs() < 2.0, "停在牆前：{}", w[12]);
    assert!((w[14] - 50.0).abs() < 1.0 && (w[10] - 1.0).abs() < 1e-9, "站直、不爬牆：{w:?}");
    assert!(l.touching(0, Touch::Body(1)));
}

#[test]
fn a_copy_falls_and_is_hit_like_its_source_and_its_slot_is_reused() {
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 50.0))]);
    let i = l.spawn(0, [300.0, 0.0, 200.0], None).unwrap();
    assert_eq!((i, l.len()), (1, 2));
    assert!((l.world(1)[12] - 300.0).abs() < 1e-6 && (l.world(1)[14] - 250.0).abs() < 1e-6);
    let mut hit = false;
    for _ in 0..120 {
        hit |= l.advance(FRAME).contains(&(1, Touch::Ground));
    }
    assert!(hit && (l.world(1)[14] - 50.0).abs() < 1.0, "掉到地面：{}", l.world(1)[14]);
    l.set_present(1, false);
    assert_eq!(l.spawn(0, [0.0, 0.0, 400.0], Some(1)).unwrap(), 1);
    assert_eq!(l.len(), 2);
    assert!((l.world(1)[14] - 450.0).abs() < 1e-6 && l.velocity(1) == [0.0; 3]);
}

#[test]
fn a_fast_shot_hits_a_thin_wall_even_at_point_blank() {
    for (gap, speed) in [(400.0, 50_000.0), (0.0, 1000.0)] {
        let wall = PhysBody::new(cube(10.0), translate(105.0 + gap, 0.0, 500.0), PhysBodyKind::Fixed);
        let mut l = live(vec![PhysBody { kind: PhysBodyKind::Fixed, ..dynamic_cube(translate(-900.0, 0.0, 500.0)) }, wall]);
        l.advance(FRAME);
        let i = l.spawn(0, [950.0, 0.0, 0.0], None).unwrap();
        l.launch(i, [speed, 0.0, 0.0]).unwrap();
        assert!(run(&mut l, 0.3).contains(&(1, Touch::Body(2))), "距離 {gap} mm");
    }
}

#[test]
fn a_hidden_body_stays_out_of_the_way_after_it_starts_moving() {
    let mut l = live(vec![dynamic_cube(translate(0.0, 0.0, 50.0)), fixed(translate(-300.0, 0.0, 60.0))]);
    l.set_present(1, false);
    for k in 1..=60 {
        l.carry(1, &translate(-300.0 + 5.0 * k as f64, 0.0, 60.0));
        l.advance(FRAME);
    }
    assert!(l.world(0)[12].abs() < 1.0, "{}", l.world(0)[12]);
}
