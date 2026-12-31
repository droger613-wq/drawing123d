use super::*;
use geom::figure::{Body, Preset, Role};

fn person() -> Rig {
    let mut rig = Body::guess([-500.0, -100.0, 0.0], [500.0, 100.0, 1800.0]).rig("人".into());
    for p in [Preset::Wave, Preset::Walk] {
        rig.motions.push(rig.motion_from_keys(p.name().into(), &p.keys()).unwrap());
    }
    rig
}

#[test]
fn each_figure_plays_its_own_motion_over_and_over() {
    let rig = person();
    let [wave, walk] = [0, 1].map(|i| rig.motions[i].id.clone());
    let mut play = FigurePlay::default();
    assert!(!play.tick(0.1) && play.placed("a", &rig).is_none());
    play.start("a", &rig.motions[0]).unwrap();
    play.start("b", &rig.motions[1]).unwrap();
    assert!((0..12).all(|_| play.tick(0.1)));
    assert!((play.of("a", &wave).unwrap().at - 1.2).abs() < 1e-9);
    assert!((play.of("b", &walk).unwrap().at - 0.2).abs() < 1e-9, "走路 1 秒，從頭來");
    let hand = |p: &FigurePlay| p.placed("a", &rig).unwrap()[Role::RightHand as usize].w_axis.z;
    assert!(hand(&play) > rig.placed(&rig.rest())[Role::RightUpperArm as usize].w_axis.z, "手舉起來");

    play.of("a", &wave).unwrap().paused = true;
    let before = hand(&play);
    play.tick(0.3);
    assert_eq!(hand(&play), before);
    // 換動作：同一個人物只播一個
    play.start("a", &rig.motions[1]).unwrap();
    assert!(play.of("a", &wave).is_none() && play.of("a", &walk).is_some());
    play.stop("a");
    assert!(play.placed("a", &rig).is_none() && play.placed("b", &rig).is_some());
}

#[test]
fn deleted_ones_stop_and_edited_ones_are_reloaded() {
    let mut rig = person();
    let wave = rig.motions[0].id.clone();
    let mut play = FigurePlay::default();
    play.start("a", &rig.motions[0]).unwrap();
    play.of("a", &wave).unwrap().at = 1.9;
    let mut short = rig.motion_from_keys("短".into(), &Preset::Walk.keys()).unwrap();
    short.id = wave.clone();
    rig.motions[0] = short;
    play.check(|_| Some(&rig));
    assert_eq!((play.of("a", &wave).unwrap().at, play.of("a", &wave).unwrap().secs()), (1.0, 1.0));
    rig.motions.remove(0);
    play.check(|_| Some(&rig));
    assert!(play.of("a", &wave).is_none());
    play.start("a", &rig.motions[0]).unwrap();
    play.check(|_| None);
    assert!(play.placed("a", &rig).is_none(), "人物刪掉了");
}

#[test]
fn bones_are_joined_to_their_parents() {
    let mut rig = person();
    let mut play = FigurePlay::default();
    let (mut lines, mut marks) = (Vec::new(), Vec::new());
    play.find_movers("a", &rig, vec![]);
    draw_bones(&rig, &rig.placed(&rig.rest()), play.movers("a").unwrap(), &mut lines, &mut marks);
    // 14 根接在上一層，頭、兩手、兩腳各多一段末端
    assert_eq!((lines.len(), marks.len()), (19, 15));

    // 匯入的骨架不知道哪根是哪根：只畫帶動身體的，中間跳過的接起來
    rig.bones.iter_mut().for_each(|b| (b.role, b.tip) = (None, None));
    let rest = rig.placed(&rig.rest());
    let on = [Role::Hips, Role::LeftUpperArm, Role::LeftHand].map(|r| r as u16);
    let skins = on.map(|b| Skin::rigid(b, DMat4::IDENTITY));
    play.find_movers("a", &rig, skins.iter().collect());
    lines.clear();
    marks.clear();
    draw_bones(&rig, &rest, play.movers("a").unwrap(), &mut lines, &mut marks);
    assert_eq!((lines.len(), marks.len()), (2, 3));
    let at = |r: Role| rest[r as usize].w_axis.truncate().as_vec3();
    assert_eq!((lines[1].a, lines[1].b), (at(Role::LeftUpperArm), at(Role::LeftHand)));
}
