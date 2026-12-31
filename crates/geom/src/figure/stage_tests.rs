use super::*;
use crate::figure::{Body, Bone, Preset};

/// 一個人、兩個定點、一把鎚子和一個開關。
struct Room {
    rig: Arc<Rig>,
    base: DMat4,
}

const HAMMER: Bounds = ([1970.0, -20.0, 800.0], [2030.0, 20.0, 1100.0]);
const SWITCH: Bounds = ([-20.0, 1990.0, 1200.0], [20.0, 2000.0, 1280.0]);

fn person() -> Rig {
    let mut rig = Body::guess([-700.0, -150.0, 0.0], [700.0, 150.0, 1700.0]).rig("人".into());
    let sit = rig.motion_from_keys("坐下".into(), &Preset::Sit.keys()).unwrap();
    rig.motions.push(sit);
    rig
}

fn room() -> Room {
    Room { rig: Arc::new(person()), base: DMat4::IDENTITY }
}

impl World for Room {
    fn figure(&self, id: &str) -> Option<(Arc<Rig>, DMat4)> {
        (id == "g").then(|| (self.rig.clone(), self.base))
    }
    fn spot(&self, id: &str) -> Option<(Vec3, f64)> {
        match id {
            "bench" => Some(([1500.0, 0.0, 0.0], 0.0)),
            "wall" => Some(([0.0, 1500.0, 100.0], 90.0)),
            _ => None,
        }
    }
    fn object(&self, t: &AnimTarget) -> Option<(DMat4, Bounds)> {
        let bounds = match t.leaf_id() {
            "hammer" => HAMMER,
            "switch" => SWITCH,
            _ => return None,
        };
        Some((DMat4::from_translation(middle(bounds)), bounds))
    }
}

fn act() -> FigureAct {
    FigureAct { figure: "g".into(), ..Default::default() }
}

fn go(to: &str) -> FigureAct {
    FigureAct { go: Some(to.into()), ..act() }
}

fn hammer() -> AnimTarget {
    AnimTarget::node("hammer")
}

fn stage(room: &Room, before: &[&[FigureAct]], now: FigureAct) -> Stage {
    Stage::new(room, &["g".to_owned()], before, &[now])
}

fn still(_: &AnimTarget) -> DMat4 {
    DMat4::IDENTITY
}

/// 站的位置與面向哪裡。
fn feet(s: &Shown, room: &Room) -> (DVec3, DVec3) {
    let foot = Stature::of(&room.rig).foot;
    let w = s.figures[0].world;
    (w.transform_point3(foot), w.transform_vector3(DVec3::NEG_Y))
}

fn hand(s: &Shown, room: &Room, side: usize, touch: fn(&Arm) -> DVec3) -> DVec3 {
    let limbs = Limbs::of(&room.rig);
    let arm = limbs.arms[side].as_ref().unwrap();
    let f = &s.figures[0];
    (f.world * room.rig.placed(&f.pose)[arm.hand()]).transform_point3(touch(arm))
}

#[test]
fn a_person_walks_to_the_spot_and_turns() {
    let room = room();
    let s = stage(&room, &[], go("wall"));
    assert!(feet(&s.at(0.0, &still), &room).0.length() < 1e-6);
    let beats = s.parts[0].beats;
    let (halfway, front) = feet(&s.at((beats.walk.0 + beats.walk.1) * 0.5, &still), &room);
    assert!(halfway.distance(DVec3::new(0.0, 750.0, 50.0)) < 1e-6);
    assert!(front.y > 0.99, "走的時候面向前進的方向：{front}");
    let (at, front) = feet(&s.at(s.end(), &still), &room);
    assert!(at.distance(DVec3::new(0.0, 1500.0, 100.0)) < 1e-6);
    assert!(front.distance(DVec3::X) < 1e-6, "模型面朝 -Y，轉 90 度後朝 +X：{front}");
    assert_eq!(s.cue(), 0.0);
}

#[test]
fn feet_do_not_slide_much_while_walking() {
    let room = room();
    let s = stage(&room, &[], go("bench"));
    let (start, stop) = s.parts[0].beats.walk;
    let low = |t: f64| {
        let shown = s.at(t, &still);
        let f = &shown.figures[0];
        let placed = room.rig.placed(&f.pose);
        let foot = |i: usize| (f.world * placed[i]).w_axis.truncate();
        let feet = [foot(11), foot(14)];
        if feet[0].z < feet[1].z { (0, feet[0]) } else { (1, feet[1]) }
    };
    let (mut slid, mut n) = (0.0, 0);
    let steps = 60;
    let at = |i: usize| start + 0.3 + (stop - start - 0.6) * i as f64 / steps as f64;
    for i in 0..steps {
        let (a, b) = (low(at(i)), low(at(i + 1)));
        if a.0 == b.0 {
            slid += (b.1.x - a.1.x).abs();
            n += 1;
        }
    }
    let per = 1500.0 / (stop - start) * (at(1) - at(0));
    assert!(slid / f64::from(n) < per * 0.35, "踩地的腳平均滑 {} mm，身體走 {per} mm", slid / f64::from(n));
}

#[test]
fn a_hand_touches_the_switch_and_follows_it() {
    let room = room();
    for left in [false, true] {
        let s = stage(&room, &[], FigureAct { reach: Some(AnimTarget::node("switch")), left, ..go("wall") });
        let shown = s.at(s.end(), &still);
        let touch = hand(&shown, &room, usize::from(!left), Arm::touch);
        let outside = |p: DVec3| (p.clamp(SWITCH.0.into(), SWITCH.1.into()) - p).length();
        assert!(outside(touch) < 1.0, "手在 {touch}");
        assert!(feet(&shown, &room).1.y > 0.99, "轉過去面向開關");
        assert!(s.short().is_empty());
        assert_eq!(s.cue(), s.end());
        // 開關往下移，手跟著
        let down = |_: &AnimTarget| DMat4::from_translation(DVec3::new(0.0, 0.0, -80.0));
        let moved = hand(&s.at(s.end(), &down), &room, usize::from(!left), Arm::touch);
        assert!(moved.distance(touch - DVec3::Z * 80.0) < 1.0);
    }
    let far = stage(&room, &[], FigureAct { reach: Some(AnimTarget::node("switch")), ..go("bench") });
    assert_eq!(far.short(), ["g"], "站太遠構不到");
}

#[test]
fn a_tool_stays_in_the_hand_until_it_is_put_back() {
    let room = room();
    let take = FigureAct { hold: Hold::Take(Grip::new(hammer())), ..go("bench") };
    let s = stage(&room, &[], take.clone());
    assert!(s.at(0.5, &still).tools.is_empty(), "還沒走到");
    let held = |s: &Shown| s.tools[0].1 * (DMat4::from_translation(-middle(HAMMER))).transform_point3(Grip::new(hammer()).points(HAMMER).0).extend(1.0);
    let end = s.at(s.end(), &still);
    assert!(held(&end).truncate().distance(hand(&end, &room, 1, Arm::palm)) < 1e-6);
    assert!(s.short().is_empty());
    // 下一步走到別處，鎚子跟著
    let next = stage(&room, &[&[take.clone()]], go("wall"));
    let shown = next.at(next.end(), &still);
    assert!(held(&shown).truncate().distance(hand(&shown, &room, 1, Arm::palm)) < 1e-6);
    assert!(feet(&next.at(0.0, &still), &room).0.distance(DVec3::new(1500.0, 0.0, 0.0)) < 1e-6, "從上一步站的地方開始");
    // 再走回來放下
    let back = FigureAct { hold: Hold::Back, ..go("bench") };
    let last = stage(&room, &[&[take.clone()], &[go("wall")]], back.clone());
    let shown = last.at(last.end(), &still);
    assert!(shown.tools[0].1.abs_diff_eq(DMat4::from_translation(middle(HAMMER)), 1e-6));
    let after = stage(&room, &[&[take], &[back]], act());
    assert!(after.at(1.0, &still).tools.is_empty(), "放回去後照模型的位置");
}

#[test]
fn a_tool_on_the_floor_is_picked_up_by_bending_down() {
    let rig = person();
    let limbs = Limbs::of(&rig);
    let arm = limbs.arms[1].as_ref().unwrap();
    let goal = DVec3::new(-150.0, -350.0, 100.0);
    let (pose, reached) = limbs.reach(&rig, &rig.rest(), arm, arm.palm(), goal);
    let placed = rig.placed(&pose);
    assert!(reached && placed[arm.hand()].transform_point3(arm.palm()).distance(goal) < 1.0);
    let rest = rig.placed(&rig.rest());
    for foot in [11, 14] {
        assert!(placed[foot].w_axis.distance(rest[foot].w_axis) < 1.0, "腳留在原地");
    }
    assert!(placed[0].w_axis.z < rest[0].w_axis.z - 50.0, "蹲下去");
}

#[test]
fn a_person_keeps_sitting_until_told_to_move() {
    let room = room();
    let sit = FigureAct { motion: Some("mo_1".into()), ..act() };
    let hips = |s: &Shown| room.rig.placed(&s.figures[0].pose)[0].w_axis.z;
    let first = stage(&room, &[], sit.clone());
    let low = hips(&first.at(first.end(), &still));
    let rest = Stage::new(&room, &["g".to_owned()], &[&[sit.clone()]], &[]);
    assert!((hips(&rest.at(2.0, &still)) - low).abs() < 1e-6);
    let up = stage(&room, &[&[sit]], go("wall"));
    assert!((hips(&up.at(0.0, &still)) - low).abs() < 1e-6, "從坐著的姿勢接過來");
    assert!(hips(&up.at(up.end(), &still)) > low + 100.0);
}

#[test]
fn an_imported_skeleton_is_found_by_name() {
    let names = [
        ("hips", None), ("chest", Some(0)), ("head", Some(1)),
        ("upperarm.l", Some(1)), ("lowerarm.l", Some(3)), ("wrist.l", Some(4)), ("hand.l", Some(5)), ("handslot.l", Some(6)),
        ("mixamorig:RightArm", Some(1)), ("mixamorig:RightForeArm", Some(8)), ("mixamorig:RightHand", Some(9)), ("handIK.r", None),
        ("upperleg.l", Some(0)), ("lowerleg.l", Some(12)), ("foot.l", Some(13)),
        ("mixamorig:RightUpLeg", Some(0)), ("mixamorig:RightLeg", Some(15)), ("mixamorig:RightFoot", Some(16)),
    ];
    let moves: [[f64; 3]; 18] = [
        [0.0, 0.0, 900.0], [0.0, 0.0, 200.0], [0.0, 0.0, 400.0],
        [180.0, 0.0, 300.0], [280.0, 0.0, 0.0], [250.0, 0.0, 0.0], [20.0, 0.0, 0.0], [60.0, 0.0, 0.0],
        [-180.0, 0.0, 300.0], [-280.0, 0.0, 0.0], [-250.0, 0.0, 0.0], [0.0; 3],
        [100.0, 0.0, 0.0], [0.0, 0.0, -430.0], [0.0, 0.0, -420.0],
        [-100.0, 0.0, 0.0], [0.0, 0.0, -430.0], [0.0, 0.0, -420.0],
    ];
    let bone = |((name, parent), p): (&(&str, Option<u16>), [f64; 3])| Bone {
        name: (*name).into(),
        parent: *parent,
        rest: Transform { p, ..Default::default() },
        ..Default::default()
    };
    let rig = Rig { bones: names.iter().zip(moves).map(bone).collect(), ..Default::default() };
    let limbs = Limbs::of(&rig);
    let [left, right] = [0, 1].map(|i| limbs.arms[i].as_ref().unwrap());
    assert_eq!((left.hand(), right.hand()), (6, 10));
    assert!(left.palm().distance(DVec3::X * 60.0) < 1e-6, "拿在掛點上");
    let goal = DVec3::new(200.0, -400.0, 1200.0);
    assert!(limbs.reach(&rig, &rig.rest(), left, left.palm(), goal).1);
    assert!(limbs.reach(&rig, &rig.rest(), right, right.palm(), goal * DVec3::new(-1.0, 1.0, 1.0)).1);
}

#[test]
fn a_scaled_and_turned_person_still_reaches() {
    let base = DMat4::from_scale_rotation_translation(DVec3::splat(0.9), DQuat::from_rotation_z(1.0), DVec3::new(300.0, 200.0, 0.0));
    let room = Room { rig: Arc::new(person()), base };
    let s = stage(&room, &[], FigureAct { hold: Hold::Take(Grip::new(hammer())), ..go("bench") });
    let end = s.at(s.end(), &still);
    assert!(feet(&end, &room).0.distance(DVec3::new(1500.0, 0.0, 0.0)) < 1e-6);
    let size = end.tools[0].1.to_scale_rotation_translation().0;
    assert!(size.distance(DVec3::ONE) < 1e-6, "工具大小不變");
}
