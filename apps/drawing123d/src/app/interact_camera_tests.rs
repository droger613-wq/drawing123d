//! 鏡頭面板的整套操作：真正的按鈕與拖曳，走每幀流程。

use super::*;
use crate::chrome::Act;
use egui::{Event, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;
use std::time::Duration;

const PC: Vec2 = vec2(1362.0, 872.0);

struct Ui {
    h: Harness<'static, App>,
}

impl Ui {
    fn new(size: Vec2) -> Self {
        let mut frame = eframe::Frame::_new_kittest();
        let h = Harness::builder()
            .with_size(size)
            .with_context_setup(ui_kit::configure_style_and_fonts)
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
        let mut out = Self { h };
        out.steps(3);
        out.h.state_mut().exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Default::default(),
        });
        for _ in 0..2000 {
            if !out.app().collect_solid_pick_targets().is_empty() && out.app().camera.anim.is_none() {
                break;
            }
            out.steps(1);
        }
        out.act(Act::InteractCamera);
        assert!(out.app().shots.open);
        out
    }

    fn app(&self) -> &App {
        self.h.state()
    }

    fn act(&mut self, act: Act) {
        let ctx = self.h.ctx.clone();
        self.h.state_mut().run_act(act, egui::Rect::NOTHING, &ctx);
        self.steps(3);
    }

    fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn press(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.steps(3);
    }

    fn event(&mut self, e: Event) {
        self.h.event(e);
        self.steps(1);
    }

    /// 在 3D 畫面的空白處按住左鍵拖曳；要避開右下角的控制球與底部的吸附列。
    fn drag(&mut self) {
        let stage = self.app().chrome.last_stage.expect("3D 畫面應已畫出");
        let from: Pos2 = stage.center_bottom() - vec2(130.0, 150.0);
        self.event(Event::PointerMoved(from));
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.event(button(from, true));
        for i in 1..=6 {
            self.event(Event::PointerMoved(from - vec2(12.0 * i as f32, 0.0)));
        }
        self.event(button(from - vec2(72.0, 0.0), false));
        self.steps(2);
    }

    fn pos(&self) -> Vec3 {
        self.app().camera.pos
    }

    fn settle(&mut self) {
        for _ in 0..200 {
            if self.app().camera.anim.is_none() {
                break;
            }
            self.steps(1);
        }
        assert!(self.app().camera.anim.is_none());
    }
}

#[test]
fn a_view_is_saved_shown_and_previewed_with_locks() {
    let mut u = Ui::new(PC);
    let undo = u.app().session.history.undo_len();
    u.press("把目前畫面存成鏡頭");
    let setup = u.app().doc().interact.camera.clone();
    assert_eq!((setup.shots.len(), setup.start.as_ref()), (1, Some(&setup.shots[0].id)), "第一個就是開場");
    assert_eq!(u.app().session.history.undo_len(), undo + 1);
    let shot = u.pos();

    // 面板開著時左鍵就是轉視角
    u.drag();
    let turned = u.pos();
    assert!((turned - shot).length() > 1.0);
    u.press("鏡頭 1");
    u.settle();
    assert!((u.pos() - shot).length() < 0.01);

    u.drag();
    let before = u.pos();
    u.press("轉動視角（單指拖曳）");
    assert!(u.app().doc().interact.camera.lock_turn);
    u.press("試看");
    assert!((u.pos() - shot).length() < 0.01, "從開場鏡頭開始");
    u.drag();
    assert!((u.pos() - shot).length() < 0.01, "玩家不能轉");
    u.press("結束試看");
    assert_eq!(u.pos(), before, "回到試看前的畫面");
    u.drag();
    assert_ne!(u.pos(), before, "結束後可以轉");
}

#[test]
fn trying_out_blocks_starts_at_the_opening_view() {
    let mut u = Ui::new(PC);
    u.press("把目前畫面存成鏡頭");
    let shot = u.pos();
    u.drag();
    let before = u.pos();
    let workspace = r#"{"blocks":{"blocks":[{"type":"d123_on_start","id":"e","fields":{"AGAIN":"ignore"}}]}}"#;
    u.h.state_mut().exec(Command::SetInteractLogic { workspace: workspace.into() });
    u.act(Act::InteractBlocks);
    assert!(!u.app().shots.open);
    u.h.state_mut().play_start();
    u.steps(3);
    assert!(u.app().interact.play().is_some(), "{}", u.app().status());
    assert!((u.pos() - shot).length() < 0.01);
    let stage = u.app().chrome.last_stage.unwrap();
    assert!(stage.height() > 200.0);
    u.drag();
    assert!((u.pos() - shot).length() > 1.0, "空白處拖曳可以轉視角");
    u.h.state_mut().interact_stop();
    u.steps(2);
    assert_eq!(u.pos(), before);
}

#[test]
fn blocks_move_the_camera_and_hold_the_player() {
    let mut u = Ui::new(PC);
    let apart = |u: &Ui| (u.app().camera.pos - u.app().camera.target).length();
    let (before, far) = (u.pos(), apart(&u));
    // 沒有任何鏡頭設定的專案也能用
    let num = |n: f64| format!(r#"{{"block":{{"type":"math_number","id":"n{n}","fields":{{"NUM":{n}}}}}}}"#);
    let workspace = format!(
        r#"{{"blocks":{{"blocks":[{{"type":"d123_on_start","id":"e","fields":{{"AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_camera_player","id":"p","fields":{{"ALLOW":"off","WHAT":"turn"}},"next":{{"block":
        {{"type":"d123_camera_zoom","id":"z","inputs":{{"SCALE":{},"SECS":{}}}}}}}}}}}}}]}}}}"#,
        num(2.0),
        num(0.5)
    );
    u.h.state_mut().exec(Command::SetInteractLogic { workspace });
    u.act(Act::InteractBlocks);
    u.h.state_mut().play_start();
    for _ in 0..300 {
        if (apart(&u) - far / 2.0).abs() < 0.01 {
            break;
        }
        u.steps(1);
    }
    assert!((apart(&u) - far / 2.0).abs() < 0.01, "拉近兩倍：{} → {}", far, apart(&u));
    let held = u.pos();
    u.drag();
    assert_eq!(u.pos(), held, "積木關掉了轉動");
    u.h.state_mut().interact_stop();
    u.steps(2);
    assert_eq!(u.pos(), before, "停止後回到原來的畫面");
    assert!(!u.app().camera.lock.turn);
}

#[test]
fn a_phone_sees_the_same_middle_as_a_wide_screen() {
    let mut u = Ui::new(vec2(390.0, 844.0));
    u.press("把目前畫面存成鏡頭");
    let shot = u.app().doc().interact.camera.shots[0].clone();
    // 拖曳時面板收起，放開再出現
    let stage = u.app().chrome.last_stage.unwrap();
    let from = stage.left_top() + vec2(40.0, 40.0);
    let button = |pressed| Event::PointerButton { pos: from, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    u.event(Event::PointerMoved(from));
    u.event(button(true));
    u.event(Event::PointerMoved(from + vec2(40.0, 0.0)));
    u.steps(2);
    assert!(u.h.query_by_label("試看").is_none());
    u.event(button(false));
    u.steps(2);
    assert!(u.h.query_by_label("試看").is_some());
    assert!(shot.fov < f64::from(u.app().camera.fov_deg), "直式畫面以寬度為準");
    let wide = u.app().camera.fov_deg;
    u.steps(2);
    assert!((u.app().camera.fov_deg - wide).abs() < 0.01, "存完畫面不變");
    u.press("試看");
    assert!((u.app().camera.fov_deg - wide).abs() < 0.01);
    u.press("結束試看");
    u.act(Act::InteractCamera);
    assert!(!u.app().shots.open && u.app().shots.viewing.is_none());
    assert_eq!(u.app().camera.fov_deg, Camera::default().fov_deg);
}

#[test]
fn blocks_follow_an_object_and_show_the_stick() {
    let mut u = Ui::new(PC);
    let before = u.pos();
    let id = u.app().selection()[0].clone();
    let workspace = format!(
        r#"{{"blocks":{{"blocks":[
        {{"type":"d123_on_start","id":"e","fields":{{"AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_camera_follow","id":"f","fields":{{"OBJ":"{id}","SIDE":"top"}}}}}}}},
        {{"type":"d123_on_button","id":"b","fields":{{"LABEL":"停","AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_show_text","id":"t","inputs":{{"TEXT":{{"block":{{"type":"d123_stick","id":"s","fields":{{"WAY":"up"}}}}}}}},
        "next":{{"block":{{"type":"d123_camera_stay","id":"y"}}}}}}}}}}]}}}}"#
    );
    u.h.state_mut().exec(Command::SetInteractLogic { workspace });
    u.act(Act::InteractBlocks);
    u.h.state_mut().play_start();
    let above = |u: &Ui| {
        let d = u.app().camera.pos - u.app().camera.target;
        d.z / d.length()
    };
    for _ in 0..300 {
        if above(&u) > 0.999 {
            break;
        }
        u.steps(1);
    }
    assert!(above(&u) > 0.999, "轉到正上方：{}", above(&u));
    // 按著搖桿往上推，另一根手指按按鈕
    let ctx = u.h.ctx.clone();
    let pad = &u.app().interact.play().unwrap().pad;
    let stick = pad.center;
    let stage = u.app().chrome.last_stage.unwrap();
    let touch = |id, phase, pos| Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(id), phase, pos, force: None };
    let events = vec![
        touch(1, egui::TouchPhase::Start, stick),
        touch(1, egui::TouchPhase::Move, stick - vec2(0.0, 500.0)),
        touch(2, egui::TouchPhase::Start, stage.right_bottom() - vec2(90.0, 90.0)),
    ];
    let mut raw = egui::RawInput { events, ..Default::default() };
    u.h.state_mut().pad_input(&ctx, &mut raw);
    assert!(raw.events.is_empty(), "手指被搖桿與按鈕收走：{:?}", raw.events);
    u.steps(2);
    let play = u.app().interact.play().unwrap();
    assert_eq!((play.out.text.as_str(), play.pad.down.len()), ("1", 1));
    assert!(!u.app().shots.playing.as_ref().unwrap().director.following(), "停止跟隨");
    u.h.state_mut().interact_stop();
    u.steps(2);
    assert_eq!(u.pos(), before, "停止後回到原來的畫面");
}

#[test]
fn a_2d_view_is_saved_and_only_used_where_chosen() {
    let mut u = Ui::new(PC);
    u.press("把目前畫面存成鏡頭");
    u.press("2D（遠近一樣大）");
    assert!(u.app().camera.flat);
    u.press("把目前畫面存成鏡頭");
    let flat = |u: &Ui| u.app().doc().interact.camera.shots.iter().map(|s| s.flat).collect::<Vec<_>>();
    assert_eq!(flat(&u), [false, true]);
    u.press("鏡頭 1");
    u.settle();
    assert!(!u.app().camera.flat, "看立體的鏡頭就換回立體");
    u.press("鏡頭 2");
    u.settle();
    assert!(u.app().camera.flat);
    u.press("設為開場");
    u.press("鏡頭 1");
    u.settle();
    u.press("試看");
    assert!(u.app().camera.flat, "開場是 2D");
    u.press("結束試看");
    assert!(!u.app().camera.flat);
    u.press("鏡頭 2");
    u.settle();
    u.h.state_mut().shots_close();
    u.steps(2);
    assert!(!u.app().camera.flat, "關掉面板後照平常的立體畫面");
}

#[test]
fn first_person_looks_from_the_object_and_walks_with_keys() {
    let mut u = Ui::new(PC);
    let before = u.pos();
    let id = u.app().selection()[0].clone();
    let workspace = format!(
        r#"{{"blocks":{{"blocks":[
        {{"type":"d123_on_start","id":"e","fields":{{"AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_camera_first","id":"f","fields":{{"OBJ":"{id}"}},"inputs":{{"SPEED":{{"shadow":{{"type":"math_number","id":"n","fields":{{"NUM":200}}}}}}}}}}}}}},
        {{"type":"d123_on_button","id":"b","fields":{{"LABEL":"停","AGAIN":"ignore"}},"next":{{"block":{{"type":"d123_camera_stay","id":"y"}}}}}}]}}}}"#
    );
    let look = |u: &Ui| (u.app().camera.target - u.app().camera.pos).normalize();
    u.h.state_mut().exec(Command::SetInteractLogic { workspace });
    u.act(Act::InteractBlocks);
    u.h.state_mut().play_start();
    for _ in 0..2000 {
        if u.app().shots_walking() && look(&u).z.abs() < 1e-3 {
            break;
        }
        u.steps(1);
    }
    assert!(u.app().shots_walking() && look(&u).z.abs() < 1e-3, "平視");
    u.steps(60);
    let shown = |u: &Ui| crate::anim_ctrl::display_solids(&u.app().session.doc, &u.app().anim, 0.0).len();
    assert_eq!(shown(&u), 0, "自己不畫");
    let (at, way) = (u.pos(), look(&u));
    u.h.key_down(egui::Key::W);
    u.steps(60);
    u.h.key_up(egui::Key::W);
    u.steps(3);
    let went = u.pos() - at;
    assert!(went.length() > 2.0 && went.normalize().dot(way) > 0.99, "往看的方向走：{went}");
    let at = u.pos();
    u.steps(20);
    assert!((u.pos() - at).length() < 0.5, "放開就停");
    // 停止跟隨：退開，看得到自己
    u.h.state_mut().interact.play_mut().unwrap().events.push(logic_run::Event::Button { name: "停".into() });
    u.steps(3);
    assert!(!u.app().shots_walking() && (u.pos() - at).length() > 10.0);
    assert_eq!(shown(&u), 1);
    u.h.state_mut().interact_stop();
    u.steps(2);
    assert_eq!(u.pos(), before, "停止後回到原來的畫面");
}
