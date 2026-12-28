//! 試玩中複製與刪除物件的整套流程，走每幀流程。

use super::super::state::App;
use crate::chrome::Act;
use session::Command;
use egui::vec2;
use egui_kittest::Harness;
use geom::{PrimKind, Transform};
use std::time::Duration;

fn steps(h: &mut Harness<'static, App>, n: usize) {
    for _ in 0..n {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 畫面上每個實體的（編號, 高度）。
fn shown(app: &App) -> Vec<(String, f32)> {
    app.collect_solid_pick_targets().iter().map(|t| (t.solid_id.to_owned(), t.model.w_axis.z)).collect()
}

fn button(h: &mut Harness<'static, App>, name: &str) {
    let play = h.state_mut().interact.play_mut().unwrap();
    play.events.push(logic_run::Event::Button { name: name.into() });
    steps(h, 5);
}

/// 開好程式，在 `places`（X, Y）各放一個方塊。
fn boxes(places: &[[f64; 2]]) -> Harness<'static, App> {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(vec2(1362.0, 872.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    steps(&mut h, 3);
    for [x, y] in places {
        let t = Transform { p: [*x, *y, 0.0], ..Default::default() };
        h.state_mut().exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t });
    }
    for _ in 0..2000 {
        if shown(h.state()).len() == places.len() && h.state().camera.anim.is_none() {
            break;
        }
        steps(&mut h, 1);
    }
    h
}

#[test]
fn copies_fall_and_are_deleted_and_stopping_restores_everything() {
    let mut h = boxes(&[[0.0, 0.0], [300.0, 0.0]]);
    let ids: Vec<String> = shown(h.state()).into_iter().map(|s| s.0).collect();
    let (table, ball) = (&ids[0], &ids[1]);
    let num = |name: &str, v: f64| {
        format!(r#""{name}":{{"shadow":{{"type":"math_number","id":"{name}","fields":{{"NUM":{v}}}}}}}"#)
    };
    let at = [num("DX", 0.0), num("DY", 0.0), num("DZ", 400.0)].join(",");
    let workspace = format!(
        r#"{{"blocks":{{"blocks":[
        {{"type":"d123_on_start","id":"e","fields":{{"AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_set_body","id":"m","fields":{{"OBJ":"{ball}","BODY":"move"}},"next":{{"block":
        {{"type":"d123_delete","id":"d","fields":{{"OBJ":"{ball}"}},"next":{{"block":
        {{"type":"d123_physics","id":"p","fields":{{"RUN":"start"}},"next":{{"block":
        {{"type":"d123_spawn","id":"s","fields":{{"OBJ":"{ball}","AT":"{table}"}},"inputs":{{{at}}}}}}}}}}}}}}}}}}}}},
        {{"type":"d123_on_button","id":"b","fields":{{"LABEL":"清掉","AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_delete","id":"x","fields":{{"OBJ":"{ball}"}}}}}}}}]}}}}"#
    );
    h.state_mut().exec(Command::SetInteractLogic { workspace });
    let ctx = h.ctx.clone();
    h.state_mut().run_act(Act::InteractBlocks, egui::Rect::NOTHING, &ctx);
    steps(&mut h, 3);
    h.state_mut().play_start();
    let copy = |app: &App| shown(app).into_iter().find(|s| s.0.starts_with('@'));
    for _ in 0..2000 {
        if copy(h.state()).is_some() {
            break;
        }
        steps(&mut h, 1);
    }
    let first = copy(h.state()).expect("有複製品").1;
    assert_eq!(shown(h.state()).len(), 2, "原本的刪掉了，只剩桌子和複製品");
    for _ in 0..600 {
        steps(&mut h, 1);
        if copy(h.state()).unwrap().1 < first - 100.0 {
            break;
        }
    }
    assert!(copy(h.state()).unwrap().1 < first - 100.0, "複製品照原物件掉下來");
    button(&mut h, "清掉");
    assert_eq!(shown(h.state()).len(), 1);
    h.state_mut().interact_stop();
    steps(&mut h, 3);
    assert_eq!(shown(h.state()).len(), 2, "停止後全部還原");
}

#[test]
fn a_shot_flies_where_the_player_looks_and_the_target_vanishes() {
    let mut h = boxes(&[[0.0, 0.0], [600.0, 0.0], [0.0, 2000.0]]);
    let ids: Vec<String> = shown(h.state()).into_iter().map(|s| s.0).collect();
    let (me, target, bullet) = (&ids[0], &ids[1], &ids[2]);
    let num = |name: &str, v: f64| {
        format!(r#""inputs":{{"{name}":{{"shadow":{{"type":"math_number","id":"{name}","fields":{{"NUM":{v}}}}}}}}}"#)
    };
    // 打到靶子，靶子和子彈都消失
    let workspace = format!(
        r#"{{"blocks":{{"blocks":[
        {{"type":"d123_on_start","id":"e","fields":{{"AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_camera_first","id":"f","fields":{{"OBJ":"{me}"}},{}}}}}}},
        {{"type":"d123_on_button","id":"b","fields":{{"LABEL":"射","AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_shoot","id":"s","fields":{{"AT":"{me}","OBJ":"{bullet}"}},{}}}}}}},
        {{"type":"d123_on_hit","id":"t","fields":{{"OBJ":"{bullet}","OTHER":"{target}","AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_delete","id":"x","fields":{{"OBJ":"@other"}},"next":{{"block":
        {{"type":"d123_delete","id":"y","fields":{{"OBJ":"@this"}}}}}}}}}}}}]}}}}"#,
        num("SPEED", 100.0),
        num("FAST", 5000.0)
    );
    h.state_mut().exec(Command::SetInteractLogic { workspace });
    let ctx = h.ctx.clone();
    h.state_mut().run_act(Act::InteractBlocks, egui::Rect::NOTHING, &ctx);
    steps(&mut h, 3);
    h.state_mut().play_start();
    for _ in 0..2000 {
        if h.state().shots_walking() {
            break;
        }
        steps(&mut h, 1);
    }
    let there = |app: &App, id: &str| shown(app).iter().any(|s| s.0 == id);
    // 先背對靶子射，靶子還在；再轉過去射
    for (x, left) in [(-1.0, true), (1.0, false)] {
        let camera = &mut h.state_mut().camera;
        camera.target = camera.pos + glam::Vec3::new(x, 0.0, 0.0) * (camera.target - camera.pos).length();
        steps(&mut h, 2);
        button(&mut h, "射");
        assert!(shown(h.state()).iter().any(|s| s.0.starts_with('@')) || !left, "射出一顆");
        steps(&mut h, 60);
        assert_eq!(there(h.state(), target), left, "往 {x} 射");
    }
    assert!(!there(h.state(), "@2"), "打中的子彈也消失");
}
