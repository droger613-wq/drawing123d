//! 解說的人物走過去、拿工具、伸手：真正的面板，走每幀流程。

use crate::app::state::App;
use crate::chrome::Act;
use crate::interact::guide_panel::GuideExit;
use eframe::egui::{self, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use geom::anim::{AnimClip, AnimTarget};
use geom::figure::{Body, FigureAct, Grip, Hold};
use geom::guide::GuideStep;
use geom::interact::Entry;
use geom::{PrimKind, Transform};
use glam::DVec3;
use session::Command;
use std::collections::HashMap;

fn steps(h: &mut Harness<'static, App>, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

fn block(app: &mut App, size: [f64; 3], p: [f64; 3]) -> String {
    let params = [("w", size[0]), ("d", size[1]), ("h", size[2])].map(|(k, v)| (k.to_owned(), v)).into();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params, t: Transform { p, ..Default::default() } });
    app.session.doc.nodes.last().unwrap().id().to_owned()
}

/// 一個人、一把鎚子、一個定點，以及打開的解說面板；回傳人物與鎚子。
fn harness() -> (Harness<'static, App>, String, String) {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(vec2(1362.0, 872.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    steps(&mut h, 4);
    let app = h.state_mut();
    let body = block(app, [300.0, 200.0, 1700.0], [0.0; 3]);
    let hammer = block(app, [40.0, 40.0, 300.0], [2000.0, 0.0, 900.0]);
    let plan = doc::FigurePlan {
        ids: vec![body.clone()],
        name: "工人".into(),
        body: Body::guess([-700.0, -100.0, 0.0], [700.0, 100.0, 1700.0]),
        centers: HashMap::from([(body, [0.0, 0.0, 850.0])]),
        fixed: HashMap::new(),
    };
    app.exec(Command::BuildFigure { plan: Box::new(plan) });
    assert!(!app.status_is_err(), "{}", app.status());
    let figure = app.session.doc.figures()[0].node.id.clone();
    let mut places = app.session.doc.interact.places.clone();
    places.entries.push(Entry { id: "e1".into(), name: "工作台".into(), at: [1500.0, 0.0, 0.0], turn: 0.0, object: None });
    app.exec(Command::SetInteractPlaces { places, logic: None });
    for _ in 0..2000 {
        if h.state().collect_solid_pick_targets().len() == 2 && h.state().camera.anim.is_none() {
            break;
        }
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let ctx = h.ctx.clone();
    h.state_mut().run_act(Act::InteractGuide, egui::Rect::NOTHING, &ctx);
    steps(&mut h, 4);
    (h, figure, hammer)
}

fn exit(h: &mut Harness<'static, App>, exit: GuideExit) {
    let ctx = h.ctx.clone();
    h.state_mut().guide_exit(&ctx, exit);
    assert!(!h.state().status_is_err(), "{}", h.state().status());
}

fn set(h: &mut Harness<'static, App>, steps: Vec<GuideStep>) {
    let guide = geom::guide::Guide { steps, ..Default::default() };
    exit(h, GuideExit::Set(guide));
}

fn step(id: &str, acts: Vec<FigureAct>) -> GuideStep {
    GuideStep { id: id.into(), scene: "main".into(), acts, ..Default::default() }
}

/// 畫面上物件的位置。
fn at(app: &App, id: &str) -> DVec3 {
    let solids = app.collect_solid_pick_targets();
    solids.iter().find(|s| s.solid_id == id).unwrap().model.w_axis.truncate().as_dvec3()
}

fn body(app: &App) -> String {
    let figures = app.session.doc.figures();
    figures[0].node.children[0].id().to_owned()
}

#[test]
fn a_person_walks_over_and_carries_the_hammer_into_the_next_step() {
    let (mut h, figure, hammer) = harness();
    let take = FigureAct { figure: figure.clone(), go: Some("e1".into()), hold: Hold::Take(Grip::new(AnimTarget::node(&hammer))), ..Default::default() };
    set(&mut h, vec![step("a", vec![take]), step("b", vec![])]);
    let (home, me) = (at(h.state(), &hammer), body(h.state()));
    let start = at(h.state(), &me);
    exit(&mut h, GuideExit::Show("a".into()));
    steps(&mut h, 8);
    let walking = at(h.state(), &me);
    assert!(walking.x > start.x + 20.0 && walking.x < start.x + 1400.0, "還在走 {walking}");
    assert_eq!(at(h.state(), &hammer), home, "還沒拿起來");
    assert!(h.state().meshes.keys().any(|k| k.starts_with("__figure_")), "身體跟著動作彎");
    steps(&mut h, 80);
    assert!((at(h.state(), &me).x - start.x - 1500.0).abs() < 300.0);
    let held = at(h.state(), &hammer);
    assert!(held.distance(home) > 100.0, "拿在手上 {held}");
    // 下一步還在手上，停在同一個地方
    exit(&mut h, GuideExit::Show("b".into()));
    steps(&mut h, 40);
    assert!(at(h.state(), &hammer).distance(held) < 30.0);
    // 回到原位
    exit(&mut h, GuideExit::Home);
    steps(&mut h, 4);
    assert_eq!((at(h.state(), &hammer), at(h.state(), &me)), (home, start));
    assert!(!h.state().meshes.keys().any(|k| k.starts_with("__figure_")));
}

#[test]
fn the_animation_waits_for_the_hand() {
    let (mut h, figure, hammer) = harness();
    let kind = geom::anim::ActionKind::Move { delta: [0.0, 0.0, -100.0] };
    let action = geom::anim::AnimAction {
        id: "a1".into(),
        name: String::new(),
        targets: vec![AnimTarget::node(&hammer)],
        frame: Default::default(),
        kind,
        duration: 1.0,
        start: Default::default(),
        delay: 0.0,
        easing: Default::default(),
        disabled: false,
        reversed: false,
        stop: None,
    };
    let clip = AnimClip { id: "clip_1".into(), name: "敲".into(), actions: vec![action], start_poses: vec![], play: Default::default() };
    h.state_mut().exec(Command::UpsertAnimClip { clip });
    let reach = FigureAct { figure, go: Some("e1".into()), reach: Some(AnimTarget::node(&hammer)), ..Default::default() };
    set(&mut h, vec![GuideStep { clip: Some("clip_1".into()), ..step("a", vec![reach]) }]);
    exit(&mut h, GuideExit::Show("a".into()));
    steps(&mut h, 6);
    assert!(!h.state().anim.playing && h.state().anim.t < 0.2, "手還沒碰到");
    let mut played = false;
    for _ in 0..60 {
        h.step();
        played |= h.state().anim.playing;
    }
    assert!(played && h.state().anim.t > 0.9, "碰到之後播完 {}", h.state().anim.t);
}

#[test]
fn people_are_arranged_in_the_table() {
    let (mut h, figure, _) = harness();
    h.get_by_label("＋ 新步驟").click();
    steps(&mut h, 4);
    h.get_by_label("＋ 人物").click();
    steps(&mut h, 4);
    let acts = |h: &Harness<'static, App>| h.state().session.doc.guide.steps[0].acts.clone();
    assert_eq!(acts(&h), [FigureAct { figure: figure.clone(), ..Default::default() }]);
    assert!(h.query_by_label("＋ 人物").is_none(), "只有一個人物，加過就沒有了");
    h.get_by_label("左手").click();
    steps(&mut h, 4);
    assert!(acts(&h)[0].left);
    h.get_by_label("＋ 定點").click();
    steps(&mut h, 4);
    let spot = h.state().session.doc.interact.places.entries.last().unwrap().clone();
    assert_eq!((acts(&h)[0].go.as_ref(), spot.name.as_str()), (Some(&spot.id), "定點 1"));
    assert!(h.state().places.open, "可以直接拖定點");
    // 刪掉定點後，步驟標出來，其他內容留著
    let mut places = h.state().session.doc.interact.places.clone();
    places.entries.pop();
    h.state_mut().exec(Command::SetInteractPlaces { places, logic: None });
    steps(&mut h, 4);
    let doc = &h.state().session.doc;
    assert!(doc.step_look(&doc.guide.steps[0]).act_lost && acts(&h)[0].left);
}
