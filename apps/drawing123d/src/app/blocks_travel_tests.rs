//! 試玩走進別的場景再回來：真正的按鈕，走每幀流程。

use super::*;
use crate::chrome::Act;
use eframe::egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;
use geom::anim::AnimTarget;
use geom::interact::{Entry, Places};
use session::Command;
use std::time::Duration;

const START: &str = r#"{"variables":[{"name":"分數","id":"v"}],"blocks":{"blocks":[{"type":"d123_on_start","id":"a","fields":{"AGAIN":"ignore"},
"next":{"block":{"type":"variables_set","id":"b","fields":{"VAR":{"id":"v"}},"inputs":{"VALUE":{"block":{"type":"math_number","id":"n","fields":{"NUM":7}}}},
"next":{"block":{"type":"d123_go_scene","id":"c","fields":{"ENTRY":"KEY"},"inputs":{"SECS":{"block":{"type":"math_number","id":"m","fields":{"NUM":0.2}}}}}}}}}]}}"#;
const NEXT: &str = r#"{"variables":[{"name":"分數","id":"w"}],"blocks":{"blocks":[{"type":"d123_on_start","id":"a","fields":{"AGAIN":"ignore"},
"next":{"block":{"type":"d123_show_text","id":"b","inputs":{"TEXT":{"block":{"type":"variables_get","id":"g","fields":{"VAR":{"id":"w"}}}}}}}}]}}"#;

struct Trip {
    h: Harness<'static, App>,
    next: String,
}

impl Trip {
    /// 兩個場景：第一個開始就去第二個的入口，第二個顯示帶過來的分數。
    fn new() -> Self {
        let mut frame = eframe::Frame::_new_kittest();
        let h = Harness::builder()
            .with_size(vec2(1362.0, 872.0))
            .with_context_setup(ui_kit::configure_style_and_fonts)
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
        let mut out = Self { h, next: String::new() };
        out.steps(3);
        let app = out.h.state_mut();
        app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() });
        app.exec(Command::AddScene { name: Some("森林".into()), copy_of: Some(doc::MAIN_SCENE.into()), share: false });
        out.next = app.session.doc.scenes().active().to_owned();
        let object = Some(AnimTarget::node(app.session.doc.nodes[0].id()));
        let entry = Entry { id: "en".into(), name: "南邊".into(), at: [500.0, 0.0, 0.0], turn: 0.0, object };
        app.exec(Command::SetInteractPlaces { places: Places { entries: vec![entry], ..Default::default() }, logic: Some(NEXT.into()) });
        assert!(!app.status_is_err(), "{}", app.status());
        app.exec(Command::SwitchScene { id: doc::MAIN_SCENE.into() });
        let workspace = START.replace("KEY", &format!("{}/en", out.next));
        app.exec(Command::SetInteractLogic { workspace });
        assert!(!app.status_is_err(), "{}", app.status());
        out.until("形狀", |app| !app.collect_solid_pick_targets().is_empty() && app.camera.anim.is_none());
        let ctx = out.h.ctx.clone();
        out.h.state_mut().run_act(Act::InteractBlocks, egui::Rect::NOTHING, &ctx);
        out.steps(3);
        out
    }

    fn app(&self) -> &App {
        self.h.state()
    }

    fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        for _ in 0..3000 {
            if done(self.app()) {
                return;
            }
            self.steps(1);
        }
        panic!("等不到{what}：{}", self.app().status());
    }

    fn arrive(&mut self) {
        self.h.get_by_label("試玩").click();
        self.until("新場景開始", |app| app.session.visiting() && app.interact.play().is_some());
        self.steps(3);
    }
}

#[test]
fn playing_walks_into_the_next_scene_and_stopping_restores_the_file() {
    let mut t = Trip::new();
    let before = t.app().session.doc.to_project_json().unwrap();
    let (undo, eye) = (t.app().session.history.undo_len(), t.app().camera.pos);
    t.arrive();
    let app = t.app();
    assert_eq!(app.session.doc.scenes().active(), t.next);
    assert_eq!(app.interact.play().unwrap().out.text, "7", "變數跟著走");
    let at = app.session.doc.flatten(false)[0].world.w_axis;
    assert!((at.x - 500.0).abs() < 1e-6, "從入口出現 {at}");
    assert_eq!(app.session.home().to_project_json().unwrap(), before, "存檔存的是自己的文件");
    t.until("淡入", |app| app.blocks.travel.is_none());
    t.h.get_by_label("停止").click();
    t.steps(3);
    let app = t.app();
    assert!(!app.session.visiting() && app.interact.play().is_none());
    assert_eq!(app.session.doc.to_project_json().unwrap(), before);
    assert_eq!((app.session.history.undo_len(), app.camera.pos), (undo, eye));
    assert_eq!(app.scenes_active(), doc::MAIN_SCENE);
}

#[test]
fn opening_or_saving_while_away_uses_the_real_file() {
    let mut t = Trip::new();
    let before = t.app().session.doc.to_project_json().unwrap();
    t.arrive();
    t.h.state_mut().exec(Command::Undo);
    assert!(t.app().status_is_err(), "不能在別的場景裡改");
    let ctx = t.h.ctx.clone();
    t.h.state_mut().run_act(Act::Undo, egui::Rect::NOTHING, &ctx);
    assert!(!t.app().session.visiting() && !t.app().status_is_err(), "先停下來再復原");
    t.h.state_mut().run_act(Act::Redo, egui::Rect::NOTHING, &ctx);
    assert_eq!(t.app().session.doc.to_project_json().unwrap(), before);
    t.steps(2);
    t.arrive();
    t.h.state_mut().apply_open_d123_text(Ok(before.clone()), None, "x");
    assert!(!t.app().session.visiting());
    t.steps(3);
    assert_eq!(t.app().session.doc.to_project_json().unwrap(), before);
}

#[test]
fn a_missing_destination_stops_with_a_reason() {
    let mut t = Trip::new();
    let workspace = START.replace("KEY", "沒有");
    t.h.state_mut().exec(Command::SetInteractLogic { workspace });
    t.h.get_by_label("試玩").click();
    t.until("停下來", |app| app.status_is_err());
    assert!(t.app().interact.play().is_none() && !t.app().session.visiting());
}
