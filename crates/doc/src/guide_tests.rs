use super::*;
use geom::anim::AnimClip;
use geom::{Geom, PrimKind, Transform};

fn step(id: &str, scene: &str) -> GuideStep {
    GuideStep { id: id.into(), scene: scene.into(), ..Default::default() }
}

/// 兩個場景；第一個有方塊和一段動畫。
fn two_scenes() -> (Doc, AnimTarget, String) {
    let mut doc = Doc::default();
    let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
    let cube = doc.add_solid(geom, Transform::default(), "屋頂", None);
    doc.upsert_anim_clip(AnimClip { id: "clip_1".into(), name: "掀開".into(), actions: vec![], start_poses: vec![], play: Default::default() });
    let next = doc.add_scene(Some("廚房"), None, false).unwrap();
    doc.switch_scene("main").unwrap();
    (doc, AnimTarget::node(&cube), next)
}

#[test]
fn steps_cross_scenes_and_are_saved_as_version_18() {
    let (mut doc, roof, next) = two_scenes();
    assert!(doc.to_project_json().unwrap().contains("\"version\":17"), "沒有步驟時舊版還讀得到");
    let first = GuideStep { clip: Some("clip_1".into()), mark: Some(roof), text: "掀開屋頂".into(), ..step("st_1", "main") };
    let guide = Guide { steps: vec![first, GuideStep { secs: Some(9.0), ..step("st_2", &next) }], ..Default::default() };
    assert!(doc.set_guide(guide.clone()).unwrap());
    assert!(!doc.set_guide(guide.clone()).unwrap());
    assert_eq!(doc.guide_secs(), 11.5);
    // 換場景時步驟不變
    doc.switch_scene(&next).unwrap();
    assert_eq!(doc.guide, guide);
    assert!(doc.guide.steps.iter().all(|s| !doc.step_look(s).lost()));
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":18"));
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.guide, guide);
}

#[test]
fn deleting_things_keeps_the_step_and_its_text() {
    let (mut doc, roof, next) = two_scenes();
    let first = GuideStep { clip: Some("clip_1".into()), mark: Some(roof.clone()), text: "掀開屋頂".into(), ..step("st_1", "main") };
    doc.set_guide(Guide { steps: vec![first, step("st_2", &next)], ..Default::default() }).unwrap();
    doc.remove_anim_clip("clip_1");
    doc.remove(&[roof.leaf_id().to_owned()]);
    doc.delete_scene(&next).unwrap();
    let look: Vec<_> = doc.guide.steps.iter().map(|s| doc.step_look(s)).collect();
    assert!(look[0].clip_lost && look[0].mark_lost && !look[0].scene_lost);
    assert!(look[1].scene_lost);
    // 還是可以改說明；新選不存在的東西就不行
    let mut guide = doc.guide.clone();
    guide.steps[0].text = "改過".into();
    assert!(doc.set_guide(guide.clone()).unwrap());
    guide.steps[0].clip = Some("沒有".into());
    assert!(doc.set_guide(guide.clone()).is_err());
    guide.steps[0] = step("st_3", "沒有");
    assert!(doc.set_guide(guide).is_err());
    assert_eq!(doc.guide.steps[0].text, "改過", "壞資料不能蓋掉原來的");
}

#[test]
fn a_choice_can_only_lead_to_a_step_that_is_there() {
    let (mut doc, ..) = two_scenes();
    let ask = |to: &str| Next::Choice(vec![geom::guide::Choice { text: "去".into(), to: Some(to.into()), ..Default::default() }]);
    let steps = vec![GuideStep { next: ask("st_2"), ..step("st_1", "main") }, step("st_2", "main")];
    assert!(doc.set_guide(Guide { steps: steps.clone(), ..Default::default() }).unwrap());
    assert_eq!(doc.guide_secs(), 2.5, "只問去哪裡的那一步不算");
    assert_eq!(doc.guide_shown().map(|(i, s)| (i, s.id.as_str())).collect::<Vec<_>>(), [(1, "st_2")]);
    // 去的步驟刪掉後，選項留著並標出來
    assert!(doc.set_guide(Guide { steps: steps[..1].to_vec(), ..Default::default() }).unwrap());
    assert!(doc.step_look(&doc.guide.steps[0]).choice_lost);
    assert!(doc.set_guide(Guide { steps: vec![GuideStep { next: ask("沒有"), ..steps[0].clone() }], ..Default::default() }).is_err());
}
