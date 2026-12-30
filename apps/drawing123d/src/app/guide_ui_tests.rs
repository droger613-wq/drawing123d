//! 解說步驟的整套操作：真正的面板，走每幀流程。

use super::*;
use crate::chrome::Act;
use crate::interact::guide_next::Typed;
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;
use geom::anim::{AnimClip, AnimTarget};
use geom::guide::Choice;

fn harness(width: f32) -> Harness<'static, App> {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(vec2(width, 872.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    steps(&mut h);
    let app = h.state_mut();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() });
    for _ in 0..2000 {
        if !h.state().collect_solid_pick_targets().is_empty() && h.state().camera.anim.is_none() {
            break;
        }
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let ctx = h.ctx.clone();
    h.state_mut().run_act(Act::InteractGuide, egui::Rect::NOTHING, &ctx);
    steps(&mut h);
    h
}

fn steps(h: &mut Harness<'static, App>) {
    for _ in 0..4 {
        h.step();
    }
}

fn press(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    steps(h);
}

fn guide(h: &Harness<'static, App>) -> Guide {
    h.state().session.doc.guide.clone()
}

fn exit(h: &mut Harness<'static, App>, exit: GuideExit) {
    let ctx = h.ctx.clone();
    h.state_mut().guide_exit(&ctx, exit);
    assert!(!h.state().status_is_err(), "{}", h.state().status());
    steps(h);
}

#[test]
fn steps_are_added_reordered_and_deleted_in_the_table() {
    let mut h = harness(1362.0);
    let undo = h.state().session.history.undo_len();
    press(&mut h, "＋ 新步驟");
    press(&mut h, "＋ 新步驟");
    let ids: Vec<_> = guide(&h).steps.iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids.len(), 2);
    assert!(guide(&h).steps.iter().all(|s| s.view.is_some()), "用目前畫面當鏡頭");
    assert_eq!(h.state().session.history.undo_len(), undo + 2, "各一筆復原");
    assert_eq!(h.state().guide.current.as_ref(), Some(&ids[1]), "新的放在目前這一步後面");
    let up = h.get_all_by_label("↑").last().unwrap();
    up.click();
    steps(&mut h);
    assert_eq!(guide(&h).steps[0].id, ids[1]);
    let delete = h.get_all_by_label("✕").next().unwrap();
    delete.click();
    steps(&mut h);
    assert_eq!(guide(&h).steps.len(), 1);
    h.state_mut().exec(Command::Undo);
    steps(&mut h);
    assert_eq!(guide(&h).steps.len(), 2, "刪掉的救得回來");
}

#[test]
fn typing_is_kept_when_the_panel_closes() {
    let mut h = harness(1362.0);
    press(&mut h, "＋ 新步驟");
    let id = guide(&h).steps[0].id.clone();
    let lang = h.state().guide.lang;
    h.state_mut().guide.text = Some(Typed { step: id, choice: None, lang, text: "這是屋頂 ".into() });
    h.state_mut().guide_toggle();
    steps(&mut h);
    assert_eq!(guide(&h).steps[0].text, "這是屋頂");
    assert!(!h.state().guide.open);
}

#[test]
fn going_to_a_step_changes_scene_view_clip_and_mark() {
    let mut h = harness(1362.0);
    let first = h.state().session.doc.scenes().active().to_owned();
    let cube = AnimTarget::node(h.state().session.doc.nodes[0].id());
    let clip = AnimClip { id: "clip_1".into(), name: "掀開".into(), actions: vec![], start_poses: vec![], play: Default::default() };
    h.state_mut().exec(Command::UpsertAnimClip { clip });
    h.state_mut().exec(Command::AddScene { name: Some("廚房".into()), copy_of: None, share: false });
    steps(&mut h);
    let kitchen = h.state().session.doc.scenes().active().to_owned();
    let view = |id: &str, x: f64| {
        Some(CameraShot { id: id.into(), name: String::new(), pos: [x, -300.0, 80.0], target: [0.0; 3], fov: 40.0, flat: false, roll: 7.0, path: None })
    };
    let step = |id: &str, scene: &str, x: f64| GuideStep { id: id.into(), scene: scene.into(), view: view(id, x), ..Default::default() };
    let steps_ = vec![
        GuideStep { clip: Some("clip_1".into()), mark: Some(cube.clone()), ..step("a", &first, 50.0) },
        step("b", &first, 60.0),
        step("c", &kitchen, 70.0),
    ];
    exit(&mut h, GuideExit::Set(Guide { steps: steps_, ..Default::default() }));
    exit(&mut h, GuideExit::Show("a".into()));
    let app = h.state();
    assert_eq!(app.session.doc.scenes().active(), first);
    assert!((app.camera.pos.x - 50.0).abs() < 1e-3 && app.camera.roll == 7.0, "{:?}", app.camera.pos);
    assert!(app.anim.previewing && app.anim.solo && app.anim.clip.as_deref() == Some("clip_1"));
    assert!(app.guide.lit.contains(cube.leaf_id()));
    // 同場景的下一步沒有動畫：停在上一步播完的樣子，標示收起來
    exit(&mut h, GuideExit::Show("b".into()));
    let app = h.state();
    assert!(app.anim.previewing && !app.anim.playing && app.guide.lit.is_empty());
    exit(&mut h, GuideExit::Show("c".into()));
    let app = h.state();
    assert_eq!(app.session.doc.scenes().active(), kitchen);
    assert!(!app.anim.previewing && (app.camera.pos.x - 70.0).abs() < 1e-3);
    // 關掉面板：傾斜與視角範圍回到一般
    h.state_mut().guide_toggle();
    steps(&mut h);
    assert!(h.state().camera.roll == 0.0 && h.state().shots.viewing.is_none());
}

#[test]
fn a_recorded_move_goes_into_the_step_and_plays_back() {
    let mut h = harness(1362.0);
    press(&mut h, "＋ 新步驟");
    let id = guide(&h).steps[0].id.clone();
    let from = h.state().camera.pos;
    press(&mut h, "錄移動");
    assert!(h.state().guide_running() && h.state().rig_on());
    for _ in 0..30 {
        h.state_mut().camera.pos.x += 2.0;
        h.step();
    }
    exit(&mut h, GuideExit::StopRecord);
    let view = guide(&h).steps[0].view.clone().unwrap();
    let path = view.path.as_ref().expect("錄好的移動要存進步驟");
    assert!(path.secs() > 0.2 && (view.pos[0] - f64::from(from.x)).abs() < 0.1);
    assert!(h.state().session.doc.interact.camera.is_empty(), "不會多出鏡頭");
    exit(&mut h, GuideExit::Show(id.clone()));
    assert!(matches!(h.state().shots.rig.run, Some(Run::Play { .. })), "到這一步就播錄好的移動");
    for _ in 0..200 {
        h.step();
    }
    assert!(h.state().shots.rig.run.is_none());
    assert!((h.state().camera.pos.x - from.x - 60.0).abs() < 3.0);
    // 用目前畫面就拿掉錄的移動
    exit(&mut h, GuideExit::UseView(id));
    assert!(guide(&h).steps[0].view.as_ref().unwrap().path.is_none());
}

#[test]
fn a_phone_shows_cards_that_fit() {
    let mut h = harness(400.0);
    press(&mut h, "＋ 新步驟");
    assert_eq!(guide(&h).steps.len(), 1);
    for label in ["錄移動", "用目前畫面", "✕"] {
        let r = h.get_by_label(label).rect();
        assert!(r.right() <= 400.0, "{label} 超出畫面：{r:?}");
    }
}

#[test]
fn choices_are_written_below_the_step_in_both_languages() {
    for width in [1362.0, 400.0] {
        let mut h = harness(width);
        press(&mut h, "＋ 新步驟");
        press(&mut h, "＋ 新步驟");
        let mut now = guide(&h);
        let last = now.steps[1].id.clone();
        now.steps[0].next = Next::Choice(vec![Choice { text: "再看".into(), to: Some(last.clone()), ..Default::default() }]);
        now.steps[1].next = Next::End;
        exit(&mut h, GuideExit::Set(now));
        h.get_by_label("＋ 選項").scroll_to_me();
        steps(&mut h);
        press(&mut h, "＋ 選項");
        assert_eq!(guide(&h).steps[0].next.choices().len(), 2);
        press(&mut h, "說明：中文");
        assert!(h.state().guide.lang == ViewerLang::En && h.query_by_label("說明：English").is_some());
        let typed = Typed { step: guide(&h).steps[0].id.clone(), choice: Some(0), lang: ViewerLang::En, text: "Again ".into() };
        h.state_mut().guide.text = Some(typed);
        h.state_mut().guide_keep_text();
        let choice = guide(&h).steps[0].next.choices()[0].clone();
        assert_eq!((choice.text.as_str(), choice.text_en.as_str(), choice.to), ("再看", "Again", Some(last)));
        // 接在結束的那一步後面：改由新的這一步結束
        press(&mut h, "＋ 新步驟");
        let steps = guide(&h).steps;
        assert_eq!((steps.len(), &steps[1].next, &steps[2].next), (3, &Next::Button, &Next::End));
        let delete = h.get_by_label("＋ 選項").rect();
        assert!(delete.right() <= width);
    }
}
