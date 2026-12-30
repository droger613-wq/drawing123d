//! 觀看解說的整套操作：真正的畫面，走每幀流程。

use super::*;
use eframe::egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;
use geom::anim::AnimTarget;
use geom::guide::{Choice, Guide, Next};
use geom::interact::CameraShot;

type Bench = Harness<'static, App>;

/// 新出現的說明與按鈕第一幀只量大小，要再幾幀才看得到。
fn settle(h: &mut Bench) {
    for _ in 0..4 {
        h.step();
    }
}

fn until(h: &mut Bench, what: &str, ok: impl Fn(&App) -> bool) {
    for _ in 0..2000 {
        if ok(h.state()) {
            return settle(h);
        }
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("等不到：{what}");
}

fn press(h: &mut Bench, label: &str) {
    h.get_by_label(label).click();
    settle(h);
}

fn active(h: &Bench) -> String {
    h.state().session.doc.scenes().active().to_owned()
}

/// 兩個場景三個步驟：方塊、方塊換個角度、廚房的球；解說面板開著。
fn bench(width: f32) -> (Bench, String, String) {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(vec2(width, 872.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    h.step();
    let first = active(&h);
    let app = h.state_mut();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() });
    let cube = AnimTarget::node(app.session.doc.nodes[0].id());
    app.exec(Command::AddScene { name: Some("廚房".into()), copy_of: None, share: false });
    app.exec(Command::AddPrim { kind: PrimKind::Sphere, params: Default::default(), t: Default::default() });
    let kitchen = app.session.doc.scenes().active().to_owned();
    app.exec(Command::SwitchScene { id: first.clone() });
    let step = |id: &str, scene: &str, x: f64, text: &str| GuideStep {
        id: id.into(),
        scene: scene.into(),
        text: text.into(),
        secs: Some(0.5),
        view: Some(CameraShot { id: id.into(), name: String::new(), pos: [x, -300.0, 80.0], target: [0.0; 3], fov: 40.0, flat: false, roll: 0.0, path: None }),
        ..Default::default()
    };
    let steps = vec![
        GuideStep { mark: Some(cube), ..step("a", &first, 50.0, "這是方塊") },
        step("b", &first, 200.0, "換個角度看"),
        step("c", &kitchen, 70.0, "這是廚房"),
    ];
    app.exec(Command::SetGuide { guide: Guide { steps, ..Default::default() } });
    app.guide_toggle();
    until(&mut h, "形狀", |app| !app.collect_solid_pick_targets().is_empty());
    (h, first, kitchen)
}

fn arrived(x: f32) -> impl Fn(&App) -> bool {
    move |app| (app.camera.pos.x - x).abs() < 1e-2 && app.guide.watch.as_ref().is_some_and(|w| w.phase == Phase::Show && w.glide.is_none())
}

#[test]
fn watching_shows_only_the_model_and_walks_through_the_steps() {
    let (mut h, first, kitchen) = bench(1362.0);
    let undo = h.state().session.history.undo_len();
    press(&mut h, "觀看");
    until(&mut h, "第一步", arrived(50.0));
    assert!(h.query_by_label("＋ 新步驟").is_none() && h.query_by_label("廚房").is_none(), "面板與場景分頁都收起來");
    assert!(h.query_by_label("這是方塊").is_some() && h.query_by_label("上一步").is_none());
    assert!(!h.state().guide.lit.is_empty());
    press(&mut h, "下一步");
    assert!(h.state().guide.watch.as_ref().unwrap().glide.is_some(), "同一個場景，鏡頭移過去");
    until(&mut h, "第二步", arrived(200.0));
    assert!(h.state().guide.lit.is_empty());
    h.key_press(Key::ArrowRight);
    until(&mut h, "廚房", arrived(70.0));
    assert_eq!(active(&h), kitchen);
    press(&mut h, "上一步");
    until(&mut h, "回到第二步", arrived(200.0));
    assert_eq!(active(&h), first);
    h.key_press(Key::Escape);
    settle(&mut h);
    let app = h.state();
    assert!(!app.watching() && app.guide.open && app.guide.current.as_deref() == Some("b"), "停在剛看的步驟");
    assert!(h.query_by_label("＋ 新步驟").is_some());
    assert_eq!(h.state().session.history.undo_len(), undo, "觀看不留復原紀錄");
}

#[test]
fn auto_play_reaches_the_last_step_and_stops() {
    let (mut h, first, kitchen) = bench(1362.0);
    press(&mut h, "觀看");
    press(&mut h, "自動播放");
    until(&mut h, "播完", |app| app.guide.watch.as_ref().is_some_and(|w| w.at == "c" && w.phase == Phase::Show && !w.auto));
    assert_eq!(active(&h), kitchen);
    press(&mut h, "從頭看");
    until(&mut h, "回第一步", arrived(50.0));
    assert_eq!(active(&h), first);
    press(&mut h, "結束觀看");
    assert!(!h.state().watching());
}

#[test]
fn turning_the_view_takes_the_camera_over() {
    let (mut h, ..) = bench(1362.0);
    press(&mut h, "觀看");
    until(&mut h, "第一步", arrived(50.0));
    press(&mut h, "下一步");
    let at = eframe::egui::pos2(400.0, 300.0);
    h.drag_at(at);
    h.step();
    let watch = h.state().guide.watch.as_ref().unwrap();
    assert!(watch.free && watch.glide.is_none());
    h.drop_at(at);
    h.step();
    assert!(h.state().session.selection.is_empty(), "只能轉畫面，不選取");
}

#[test]
fn a_phone_fits_the_caption_and_buttons() {
    let (mut h, ..) = bench(400.0);
    h.state_mut().watch_start();
    until(&mut h, "第一步", arrived(50.0));
    for label in ["下一步", "自動播放", "結束觀看"] {
        let r = h.get_by_label(label).rect();
        assert!(r.left() >= 0.0 && r.right() <= 400.0 && r.height() >= 40.0, "{label}：{r:?}");
    }
}

#[test]
fn a_choice_branches_and_back_follows_the_way_taken() {
    let (mut h, first, kitchen) = bench(400.0);
    let mut guide = h.state().session.doc.guide.clone();
    let go = |text: &str, en: &str, to: Option<&str>| Choice { text: text.into(), text_en: en.into(), to: to.map(str::to_owned) };
    guide.steps[0].next = Next::Choice(vec![go("去廚房", "Kitchen", Some("c")), go("看完了", "Done", None)]);
    h.state_mut().exec(Command::SetGuide { guide });
    h.state_mut().watch_start();
    until(&mut h, "第一步", arrived(50.0));
    assert!(h.query_by_label("下一步").is_none(), "有選項時不給下一步");
    h.key_press(Key::ArrowRight);
    settle(&mut h);
    assert_eq!(h.state().guide.watch.as_ref().unwrap().at, "a");
    press(&mut h, "English");
    assert!(h.query_by_label("Kitchen").is_some_and(|b| b.rect().right() <= 400.0) && h.query_by_label("Auto play").is_some());
    press(&mut h, "中文");
    press(&mut h, "去廚房");
    until(&mut h, "廚房", arrived(70.0));
    assert_eq!(active(&h), kitchen);
    press(&mut h, "上一步");
    until(&mut h, "回到選項", arrived(50.0));
    assert_eq!(active(&h), first, "退回選的那一步，不是清單的前一步");
    press(&mut h, "看完了");
    assert!(!h.state().watching());
}

#[test]
fn tapping_the_highlighted_part_goes_on() {
    let (mut h, ..) = bench(1362.0);
    let mut guide = h.state().session.doc.guide.clone();
    guide.steps[0].next = Next::Mark;
    h.state_mut().exec(Command::SetGuide { guide });
    h.state_mut().watch_start();
    until(&mut h, "第一步", arrived(50.0));
    assert!(h.query_by_label("點亮起來的零件").is_some() && h.query_by_label("下一步").is_none());
    let tap = |h: &mut Bench, at: eframe::egui::Pos2| {
        h.drag_at(at);
        h.step();
        h.drop_at(at);
        settle(h);
    };
    tap(&mut h, eframe::egui::pos2(30.0, 60.0));
    assert_eq!(h.state().guide.watch.as_ref().unwrap().at, "a", "點空白不會換");
    // 鏡頭正對著方塊的底部中心
    let center = h.state().camera.world_to_screen(glam::Vec3::new(0.0, 0.0, 5.0), 1362.0, 872.0).unwrap();
    tap(&mut h, eframe::egui::pos2(center[0], center[1]));
    assert_eq!(h.state().guide.watch.as_ref().unwrap().at, "b");
}

#[test]
fn viewers_can_turn_the_sound_off() {
    let (mut h, ..) = bench(1362.0);
    press(&mut h, "觀看");
    assert!(h.query_by_label("聲音").is_none(), "沒有聲音就沒有開關");
    press(&mut h, "結束觀看");
    press(&mut h, "＋ 配樂");
    press(&mut h, "平靜");
    assert_eq!(h.state().session.doc.guide.music.as_ref().map(|m| m.sound.as_str()), Some("calm"));
    assert!(h.query_by_label("配樂：平靜").is_some());
    press(&mut h, "觀看");
    press(&mut h, "聲音");
    assert!(h.state().guide.watch.as_ref().unwrap().muted);
    press(&mut h, "聲音");
    assert!(!h.state().guide.watch.as_ref().unwrap().muted);
}
