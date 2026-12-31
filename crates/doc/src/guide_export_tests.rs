use super::*;
use crate::scenes_export::ScenesChoice;
use geom::anim::bake::BakeOpts;
use geom::anim::{AnimTarget, LoopMode};
use geom::guide::Guide;
use geom::interact::{CameraAbout, CameraPath, CameraShot};
use geom::{Geom, PrimKind, Transform};

const ONLY: Interactive = Interactive { nodes: false, logic: false, physics: false, camera: false, guide: true, motions: false };

fn step(id: &str, scene: &str) -> GuideStep {
    GuideStep { id: id.into(), scene: scene.into(), ..Default::default() }
}

fn cube(doc: &mut Doc, name: &str) -> String {
    let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
    doc.add_solid(geom, Transform::default(), name, None)
}

fn clip(id: &str) -> AnimClip {
    AnimClip { id: id.into(), name: id.into(), actions: vec![], start_poses: vec![], play: Default::default() }
}

/// 鏡頭跟著 `object` 錄了兩秒。
fn follow(object: &str) -> CameraShot {
    CameraShot {
        id: "v".into(),
        name: String::new(),
        pos: [0.0, -500.0, 0.0],
        target: [0.0; 3],
        fov: 40.0,
        flat: false,
        roll: 0.0,
        path: Some(CameraPath {
            about: Some(CameraAbout { object: object.into(), first: false, at: [0.0; 3], carry: false }),
            frames: vec![[0.0, 0.0, -500.0, 0.0, 0.0, 0.0, 0.0, 0.0], [2.0, 9.0, -500.0, 0.0, 0.0, 0.0, 0.0, 0.0]],
        }),
    }
}

/// 「外觀」「倉庫」「廚房」，解說只用到頭尾兩個。
fn house() -> Doc {
    let mut doc = Doc::default();
    cube(&mut doc, "牆");
    let roof = cube(&mut doc, "屋頂");
    doc.anim_clips = vec![clip("a"), clip("b")];
    let store = doc.add_scene(Some("倉庫"), None, false).unwrap();
    doc.switch_scene(&store).unwrap();
    cube(&mut doc, "箱子");
    let kitchen = doc.add_scene(Some("廚房"), None, false).unwrap();
    doc.switch_scene(&kitchen).unwrap();
    let fridge = cube(&mut doc, "冰箱");
    let first = GuideStep {
        view: Some(follow(&roof)),
        clip: Some("b".into()),
        mark: Some(AnimTarget::node(&roof)),
        text: "掀開屋頂".into(),
        ..step("s1", "main")
    };
    let last = GuideStep { mark: Some(AnimTarget::node(&fridge)), secs: Some(9.0), ..step("s2", &kitchen) };
    doc.set_guide(Guide { steps: vec![first, last], ..Default::default() }).unwrap();
    doc
}

fn choice(clips: bool, content: Interactive) -> ScenesChoice<'static> {
    ScenesChoice { clips, sequence: None, content, unnamed: "Scene 1" }
}

#[test]
fn only_the_scenes_and_clips_the_steps_use_go_in() {
    let doc = house();
    let plan = doc.scenes_export_plan(choice(false, ONLY), &BakeOpts::default()).unwrap();
    assert_eq!(plan.scenes.len(), 2);
    let first = &plan.scenes[0].plan;
    assert_eq!(first.clips.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b"]);
    assert_eq!(first.animations[0].extras["d123_logic_only"], true, "不列在段落選單");
    let guide = plan.guide.unwrap();
    let steps = guide["steps"].as_array().unwrap();
    assert_eq!((&steps[0]["scene"], &steps[1]["scene"]), (&json!(0), &json!(1)));
    assert_eq!((&steps[0]["clip"], &steps[0]["text"], &steps[1]["secs"]), (&json!(0), &json!("掀開屋頂"), &json!(9.0)));
    let name = |v: &Value| first.nodes[v["node"].as_u64().unwrap() as usize].name.clone();
    assert!(name(&steps[0]["mark"]).starts_with("屋頂") && steps[0]["mark"]["name"].as_str().unwrap().starts_with("屋頂"));
    assert!(name(&steps[0]["view"]["about"]).starts_with("屋頂"));
    assert_eq!(steps[0]["view"]["frames"].as_array().unwrap().len(), 2, "錄好的鏡頭移動");
    assert!(steps[1].get("view").is_none() && steps[1].get("clip").is_none());
}

#[test]
fn it_goes_together_with_everything_else() {
    let doc = house();
    let plan = doc.scenes_export_plan(choice(true, ONLY), &BakeOpts::default()).unwrap();
    assert_eq!(plan.scenes.len(), 3, "放了別的內容就每個場景都要");
    assert_eq!(plan.scenes[0].plan.clips.len(), 2);
    let guide = plan.guide.unwrap();
    assert_eq!((&guide["steps"][0]["clip"], &guide["steps"][1]["scene"]), (&json!(1), &json!(2)));
    // 段落接成一段時，解說還是播自己那一段
    let joined = ScenesChoice { sequence: Some("全部"), ..choice(true, ONLY) };
    let plan = doc.scenes_export_plan(joined, &BakeOpts::default()).unwrap();
    let index = plan.guide.unwrap()["steps"][0]["clip"].as_u64().unwrap() as usize;
    assert_eq!(plan.scenes[0].plan.clips[index].id, "b");
    assert_eq!(plan.scenes[0].plan.clips[index].loop_mode, LoopMode::Once);
    let without = doc.scenes_export_plan(choice(true, Interactive::default()), &BakeOpts::default()).unwrap();
    assert!(without.guide.is_none());
}

#[test]
fn one_scene_alone_keeps_its_own_steps() {
    let mut doc = house();
    doc.switch_scene("main").unwrap();
    let mut plan = doc.scene_export_plan(&[], &|_, _| true, &BakeOpts::default(), ONLY).unwrap();
    let guide = doc.guide_viewer(&mut [("main", &mut plan)]).unwrap();
    assert_eq!(guide["steps"].as_array().unwrap().len(), 1);
    // 只匯出牆：屋頂不在檔案裡，不標示
    let wall = doc.nodes[0].id().to_owned();
    let mut plan = doc.scene_export_plan(&[], &|top, _| top == wall, &BakeOpts::default(), ONLY).unwrap();
    assert!(doc.guide_viewer(&mut [("main", &mut plan)]).unwrap()["steps"][0].get("mark").is_none());
    assert!(doc.guide_viewer(&mut [("別的", &mut plan)]).is_none());
}

#[test]
fn choices_point_at_steps_in_the_file() {
    use geom::guide::{Choice, Next};
    let mut doc = house();
    let go = |text: &str, to: Option<&str>| Choice { text: text.into(), to: to.map(str::to_owned), ..Default::default() };
    let mut guide = doc.guide.clone();
    guide.steps[0].next = Next::Choice(vec![go("看冰箱", Some("s2")), go("結束", None)]);
    guide.steps[0].text_en = "Lift the roof".into();
    guide.steps[1].next = Next::Mark;
    doc.set_guide(guide).unwrap();
    let plan = doc.scenes_export_plan(choice(false, ONLY), &BakeOpts::default()).unwrap();
    let steps = &plan.guide.unwrap()["steps"];
    assert_eq!((&steps[0]["leave"], &steps[1]["leave"]), (&json!("choice"), &json!("end")), "最後一步就是結束");
    assert_eq!((&steps[0]["choices"][0]["to"], &steps[0]["choices"][1]["to"]), (&json!(1), &Value::Null));
    assert_eq!(steps[0]["text_en"], "Lift the roof");
    // 只放一個場景：去別的場景的選項拿掉
    doc.switch_scene("main").unwrap();
    let mut plan = doc.scene_export_plan(&[], &|_, _| true, &BakeOpts::default(), ONLY).unwrap();
    let guide = doc.guide_viewer(&mut [("main", &mut plan)]).unwrap();
    assert_eq!(guide["steps"][0]["choices"].as_array().unwrap().len(), 1);
}

#[test]
fn sounds_go_along_once_and_only_when_used() {
    use geom::guide_sound::{GuideMusic, SoundClip};
    let mut doc = house();
    let mut guide = doc.guide.clone();
    guide.sounds = ["a", "b", "m"].map(|id| SoundClip::new(id.into(), String::new(), 9.0, id.as_bytes())).to_vec();
    (guide.steps[0].voice, guide.steps[0].voice_en) = (Some("b".into()), Some("a".into()));
    guide.music = Some(GuideMusic { sound: "calm".into(), volume: 40.0 });
    doc.set_guide(guide.clone()).unwrap();
    assert_eq!(doc.guide.sounds.len(), 2, "沒用到的不存");
    let secs = doc.step_look(&doc.guide.steps[0]).auto;
    assert!(secs >= 9.5, "旁白說得完：{secs}");
    let html = |doc: &Doc| doc.scenes_export_plan(choice(false, ONLY), &BakeOpts::default()).unwrap().guide.unwrap();
    let out = html(&doc);
    assert_eq!((&out["steps"][0]["voice"], &out["steps"][0]["voice_en"]), (&json!(1), &json!(0)));
    assert_eq!((&out["sounds"], &out["music"]), (&json!(["YQ==", "Yg=="]), &json!({ "sound": "calm", "volume": 0.4 })));
    guide.music = Some(GuideMusic { sound: "m".into(), volume: 100.0 });
    guide.steps[0].voice = None;
    doc.set_guide(guide).unwrap();
    assert_eq!(html(&doc)["music"], json!({ "sound": 1, "volume": 1.0 }));
}
