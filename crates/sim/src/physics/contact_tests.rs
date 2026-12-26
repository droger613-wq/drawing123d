use super::super::tests::{cube, dynamic_cube, translate, wake_cube};
use super::super::{Live, PhysSettings, Touch, simulate};
use super::*;

/// 一步的時間（秒）。
const STEP: f64 = 1.0 / 240.0;

fn settings(ground: Option<f64>) -> PhysSettings {
    PhysSettings { ground_height_mm: ground, duration: 0.5, dt: STEP, ..Default::default() }
}

fn live(bodies: Vec<PhysBody>, ground: Option<f64>) -> Live {
    Live::new(bodies, &[], &settings(ground)).unwrap()
}

#[test]
fn a_gap_is_not_a_hit() {
    // 兩個都放在地上，隔著空隙不會叫醒；貼著的會
    for (gap, woke) in [(10.0, false), (1.0, false), (0.0, true)] {
        let bodies = [dynamic_cube(translate(0.0, 0.0, 50.0)), wake_cube(translate(100.0 + gap, 0.0, 50.0))];
        let r = simulate(&bodies, &[], &settings(Some(0.0)), None).unwrap();
        assert_eq!(r.woke, [false, woke], "間隔 {gap} mm");
    }
}

#[test]
fn a_carried_body_passing_by_wakes_nothing() {
    for speed in [600.0, 3000.0] {
        let pusher = PhysBody::new(cube(100.0), translate(-300.0, 110.0, 200.0), PhysBodyKind::Fixed);
        let mut l = live(vec![pusher, wake_cube(translate(0.0, 0.0, 200.0))], None);
        for k in 1..=(600.0 / speed / STEP) as usize {
            l.carry(0, &translate(-300.0 + speed * STEP * k as f64, 110.0, 200.0));
            l.advance(STEP);
        }
        let at = l.world(1);
        assert!(at[12].abs() < 0.01 && at[13].abs() < 0.01 && (at[14] - 200.0).abs() < 0.01, "{speed}：{at:?}");
    }
}

/// 斜著、轉著、會彈的，真的撞上都要觸發。
#[test]
fn no_real_hit_is_missed() {
    for k in 0..60 {
        let t = f64::from(k);
        let speed = 200.0 + 80.0 * t;
        let mut pusher = dynamic_cube(translate(-250.0, (t * 7.0) % 120.0 - 60.0, 200.0 + (t * 11.0) % 120.0 - 60.0));
        pusher.linvel = [speed, 0.0, 0.0];
        pusher.angvel = [t % 7.0 - 3.0, t % 5.0 - 2.0, t % 3.0 - 1.0];
        pusher.restitution = (t % 11.0) / 10.0;
        let mut waits = wake_cube(translate(0.0, 0.0, 200.0));
        waits.restitution = pusher.restitution;
        let set = PhysSettings { gravity_mm_s2: [0.0; 3], duration: 400.0 / speed, ..settings(None) };
        assert!(simulate(&[pusher, waits], &[], &set, None).unwrap().woke[1], "第 {k} 種");
    }
}

#[test]
fn waking_happens_on_contact() {
    let mut pusher = dynamic_cube(translate(-300.0, 0.0, 200.0));
    pusher.linvel = [600.0, 0.0, 0.0];
    let mut waits = wake_cube(translate(0.0, 0.0, 200.0));
    waits.bounce_dir = Some([0.0, 1.0, 0.0]);
    let mut l = Live::new(vec![pusher, waits], &[], &PhysSettings { gravity_mm_s2: [0.0; 3], ..settings(None) }).unwrap();
    let hit = (0..240).any(|_| {
        l.advance(STEP);
        l.velocity(1)[1] > 500.0
    });
    let gap = l.world(1)[12] - l.world(0)[12] - 100.0;
    assert!(hit && gap.abs() < 1.0, "碰到 {hit}，間隔 {gap}");
}

#[test]
fn redirecting_happens_on_the_ground() {
    for drop in [5.0, 50.0, 200.0, 500.0] {
        let mut b = dynamic_cube(translate(0.0, 0.0, 50.0 + drop));
        b.bounce_dir = Some([1.0, 0.0, 0.0]);
        let mut l = live(vec![b], Some(0.0));
        let hit = (0..240).any(|_| {
            l.advance(STEP);
            l.velocity(0)[0] > 500.0
        });
        let height = l.world(0)[14] - 50.0;
        assert!(hit && height.abs() < 2.0, "從 {drop} mm：碰到 {hit}，離地 {height}");
        assert!(l.touching(0, Touch::Ground));
    }
}
