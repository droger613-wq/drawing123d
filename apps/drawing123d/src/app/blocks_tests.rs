//! 互動積木編輯器的整套操作：真正的按鈕、拖曳與鍵盤，走每幀流程。

use super::*;
use crate::chrome::Act;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;
use geom::interact::{InteractNode, Preset};
use logic_ast::Block;
use std::time::Duration;

struct Ui {
    h: Harness<'static, App>,
    door: String,
}

impl Ui {
    fn new(size: egui::Vec2) -> Self {
        let mut frame = eframe::Frame::_new_kittest();
        let h = Harness::builder()
            .with_size(size)
            .with_context_setup(ui_kit::configure_style_and_fonts)
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
        let mut out = Self { h, door: String::new() };
        out.steps(3);
        let app = out.h.state_mut();
        app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() });
        let door = app.selection()[0].clone();
        let mut node = InteractNode::new("node_1", AnimTarget::node(&door));
        node.dofs = Preset::Hinge.dofs();
        app.exec(Command::UpsertInteractNode { node });
        out.door = door;
        for _ in 0..2000 {
            if !out.app().collect_solid_pick_targets().is_empty() && out.app().camera.anim.is_none() {
                break;
            }
            out.steps(1);
        }
        let ctx = out.h.ctx.clone();
        out.h.state_mut().run_act(Act::InteractBlocks, egui::Rect::NOTHING, &ctx);
        out.steps(3);
        assert!(out.app().blocks.open);
        out
    }

    fn app(&self) -> &App {
        self.h.state()
    }

    fn ws(&self) -> Workspace {
        Workspace::from_json(&self.app().doc().interact.logic).unwrap_or_default()
    }

    /// 每一串的積木種類。
    fn kinds(&self) -> Vec<Vec<String>> {
        self.ws().stacks.iter().map(|s| s.iter().map(|b| b.kind.clone()).collect()).collect()
    }

    fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn event(&mut self, e: Event) {
        self.h.event(e);
        self.steps(1);
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }

    fn click(&mut self, pos: Pos2) {
        self.event(Event::PointerMoved(pos));
        self.button(pos, true);
        self.button(pos, false);
        self.steps(3);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.event(Event::PointerMoved(from));
        self.button(from, true);
        for i in 1..=8 {
            self.event(Event::PointerMoved(from + (to - from) * (i as f32 / 8.0)));
        }
        self.button(to, false);
        self.steps(3);
    }

    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
        }
        self.steps(2);
    }

    fn press(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.steps(3);
    }

    /// 清單裡這種積木的位置（靠左上角，一定是積木本體）。
    fn item(&self, kind: &str) -> Pos2 {
        let name = self.app().i18n().t(&format!("panel.blocks.name.{kind}")).to_owned();
        self.h.get_by_label(&name).rect().min + vec2(5.0, 14.0)
    }

    fn add(&mut self, tab: &str, kind: &str) {
        self.press(tab);
        let at = self.item(kind);
        self.click(at);
    }

    fn block_at(&mut self, kind: &str) -> Pos2 {
        let ws = self.ws();
        let id = ws.blocks().into_iter().find(|b: &&Block| b.kind == kind).unwrap().id.clone();
        let ctx = self.h.ctx.clone();
        self.h.state_mut().with_blocks(|c| c.corner_of(&ctx, &id)).unwrap() + vec2(3.0, 12.0)
    }

    fn undo_len(&self) -> usize {
        self.app().history_undo_len()
    }
}

#[test]
fn tap_drag_delete_and_undo() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    let undo = u.undo_len();
    u.add("事件", "d123_on_click");
    u.add("動作", "d123_node_to");
    assert_eq!(u.kinds(), [["d123_on_click", "d123_node_to"]]);
    assert_eq!(u.undo_len(), undo + 2, "每加一塊佔一筆復原");
    let ws = u.ws();
    // 選取的物件與它的節點已經填好，沒有問題要處理
    assert_eq!((ws.stacks[0][0].text("OBJ"), ws.stacks[0][1].text("NODE")), (u.door.as_str(), "node_1"));
    let model = u.h.state_mut().blocks_model();
    assert!(model.issues.is_empty(), "{:?}", model.issues);
    assert!(u.app().blocks.marks.contains(&u.door), "用到的物件要亮起");

    // 從清單拖一塊「等待」到兩塊中間
    u.press("時間");
    let (from, to) = (u.item("d123_wait"), u.block_at("d123_node_to"));
    u.drag(from, to);
    assert_eq!(u.kinds(), [["d123_on_click", "d123_wait", "d123_node_to"]]);

    // 拖起中間那塊，下面的一起走；放在空白處變成另一串
    let from = u.block_at("d123_wait");
    u.drag(from, from + vec2(260.0, 90.0));
    assert_eq!(u.kinds(), [vec!["d123_on_click"], vec!["d123_wait", "d123_node_to"]]);
    // 拖回清單就是刪除
    let (from, bin) = (u.block_at("d123_wait"), u.item("d123_wait"));
    u.drag(from, bin);
    assert_eq!(u.kinds(), [["d123_on_click"]]);

    // 鍵盤刪除的是積木，不是 3D 物件
    let at = u.block_at("d123_on_click");
    u.click(at);
    u.key(Key::Delete);
    assert!(u.kinds().is_empty());
    assert_eq!(u.app().doc().nodes.len(), 1);
    u.h.state_mut().exec(Command::Undo);
    u.steps(2);
    assert_eq!(u.kinds(), [["d123_on_click"]]);
}

#[test]
fn escape_while_dragging_changes_nothing() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    u.add("事件", "d123_on_start");
    let (undo, before) = (u.undo_len(), u.ws());
    let from = u.block_at("d123_on_start");
    u.event(Event::PointerMoved(from));
    u.button(from, true);
    for i in 1..=5 {
        u.event(Event::PointerMoved(from + vec2(30.0, 10.0) * i as f32));
    }
    assert!(u.app().blocks.drag.is_some());
    u.key(Key::Escape);
    assert!(u.app().blocks.drag.is_none());
    u.button(from + vec2(150.0, 50.0), false);
    u.steps(2);
    assert_eq!((u.undo_len(), u.ws()), (undo, before));
}

#[test]
fn numbers_are_typed_in_place() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    u.add("時間", "d123_wait");
    let at = u.block_at("math_number");
    u.click(at);
    u.event(Event::Text("2.5".into()));
    u.key(Key::Enter);
    let ws = u.ws();
    assert_eq!(ws.stacks[0][0].input("SECS")[0].number("NUM"), Some(2.5));
    u.click(at);
    u.event(Event::Text("9".into()));
    u.key(Key::Escape);
    assert_eq!(u.ws(), ws, "Esc 不改");
}

#[test]
fn an_object_is_picked_in_the_view() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    u.h.state_mut().session.selection.clear();
    u.steps(2);
    u.add("事件", "d123_on_click");
    assert_eq!(u.ws().stacks[0][0].text("OBJ"), "");
    let block = u.ws().stacks[0][0].id.clone();
    u.h.state_mut().blocks.picking = Some(FieldAt { block, field: "OBJ".into() });
    u.steps(1);
    let (stage, camera) = (u.app().chrome.last_stage.unwrap(), &u.app().camera);
    let t = &u.app().collect_solid_pick_targets()[0];
    let b = &t.mesh.bbox;
    let mid = |k: usize| (b.min[k] + b.max[k]) as f32 * 0.5;
    let p = t.model.transform_point3(glam::Vec3::new(mid(0), mid(1), b.max[2] as f32));
    let s = camera.world_to_screen(p, stage.width(), stage.height()).unwrap();
    let at = stage.min + vec2(s[0], s[1]);
    u.click(at);
    u.steps(20);
    assert_eq!(u.ws().stacks[0][0].text("OBJ"), u.door);
    assert!(u.app().blocks.picking.is_none() && u.app().selection().is_empty(), "只填欄位，不改選取");
}

#[test]
fn a_phone_sized_window_can_build_a_script() {
    let mut u = Ui::new(vec2(390.0, 844.0));
    u.add("事件", "d123_on_click");
    u.add("動作", "d123_set_color");
    u.add("邏輯", "controls_ifelse");
    assert_eq!(u.kinds(), [["d123_on_click", "d123_set_color", "controls_ifelse"]]);
    u.press("說明與變數");
    u.press("刪除");
    assert_eq!(u.kinds(), [["d123_on_click", "d123_set_color"]]);
}

#[test]
fn deleting_the_object_marks_the_block() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    u.add("事件", "d123_on_click");
    u.add("動作", "d123_set_color");
    let id = u.door.clone();
    u.h.state_mut().exec(Command::Delete { ids: vec![id] });
    u.steps(2);
    let model = u.h.state_mut().blocks_model();
    assert_eq!(model.issues.len(), 2);
    assert_eq!(u.kinds()[0].len(), 2, "積木留著，等使用者重新選");
}
