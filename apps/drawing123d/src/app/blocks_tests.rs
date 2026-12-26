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

    /// 門的頂面中央在螢幕上的位置。
    fn top_of_door(&self) -> Pos2 {
        let (stage, camera) = (self.app().chrome.last_stage.unwrap(), &self.app().camera);
        let t = &self.app().collect_solid_pick_targets()[0];
        let b = &t.mesh.bbox;
        let mid = |k: usize| (b.min[k] + b.max[k]) as f32 * 0.5;
        let p = t.model.transform_point3(glam::Vec3::new(mid(0), mid(1), b.max[2] as f32));
        let s = camera.world_to_screen(p, stage.width(), stage.height()).unwrap();
        stage.min + vec2(s[0], s[1])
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
fn a_color_is_picked_or_typed_in_place() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    u.add("顏色", "d123_paint");
    let color = |u: &Ui| u.ws().stacks[0][0].input("COLOR")[0].text("COLOUR").to_owned();
    assert_eq!(color(&u), "#ff0000");
    let undo = u.undo_len();
    let at = u.block_at("colour_picker");
    u.click(at);
    // 第一個是輸入框，第二個是框裡的文字
    u.h.get_all_by_value("#ff0000").next().unwrap().click();
    u.steps(2);
    u.event(Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
    u.event(Event::Text("0A8".into()));
    u.key(Key::Enter);
    assert_eq!((color(&u).as_str(), u.undo_len()), ("#00aa88", undo + 1));
    // 按外面關掉，沒送出的字不留到下次
    u.click(at);
    u.click(at + vec2(300.0, 200.0));
    assert_eq!((color(&u).as_str(), u.app().blocks.menu_open()), ("#00aa88", false));
}

#[test]
fn a_new_block_scrolls_into_view() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    for _ in 0..8 {
        u.add("事件", "d123_on_start");
    }
    u.add("事件", "d123_on_click");
    let at = u.block_at("d123_on_click");
    assert!(at.y < 872.0, "{at:?}");
}

#[test]
fn a_function_is_made_and_called() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    u.add("函式", "procedures_defnoreturn");
    u.press("新增參數");
    let call = |u: &mut Ui| {
        let at = u.h.get_by_label("執行 函式").rect().min + vec2(5.0, 14.0);
        u.click(at);
    };
    call(&mut u);
    assert_eq!(u.kinds(), [["procedures_defnoreturn"], ["procedures_callnoreturn"]], "不放進自己裡面");
    u.add("事件", "d123_on_start");
    u.press("函式");
    call(&mut u);
    assert_eq!(u.kinds()[2], ["d123_on_start", "procedures_callnoreturn"]);
    let ws = u.ws();
    assert_eq!((ws.functions()[0].params.len(), ws.stacks[2][1].call_params()), (1, vec!["參數"]));
    assert_eq!(ws.stacks[2][1].input("ARG0").len(), 1);
}

#[test]
fn a_question_waits_for_the_answer() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    let ask = r#"{"type":"text_prompt","id":"q","fields":{"TYPE":"NUMBER","TEXT":"幾度？"}}"#;
    let show = format!(r#"{{"type":"d123_show_text","id":"s","inputs":{{"TEXT":{{"block":{ask}}}}}}}"#);
    let start = r#"{"type":"d123_on_start","id":"e","fields":{"AGAIN":"ignore"}"#;
    let workspace = format!(r#"{{"blocks":{{"blocks":[{start},"next":{{"block":{show}}}}}]}}}}"#);
    u.h.state_mut().exec(Command::SetInteractLogic { workspace });
    u.steps(2);
    u.press("試玩");
    u.steps(2);
    assert!(u.app().interact.play().unwrap().out.ask.as_ref().is_some_and(|a| a.number));
    u.event(Event::Text("４２".into()));
    u.key(Key::Enter);
    u.steps(2);
    let out = &u.app().interact.play().unwrap().out;
    assert_eq!((out.text.as_str(), out.ask.is_none()), ("42", true));
}

#[test]
fn a_blockly_file_is_imported_and_runs() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    let (xml, undo) = (r#"<xml><block type="variables_set" x="5" y="5"><field name="VAR">n</field><value name="VALUE">
        <block type="math_number"><field name="NUM">7</field></block></value></block>
        <block type="text_print" x="5" y="9"><value name="TEXT"><block type="variables_get"><field name="VAR">n</field></block></value></block></xml>"#, u.undo_len());
    u.h.state_mut().blocks_import("a.xml".into(), xml.as_bytes());
    u.steps(2);
    assert_eq!(u.kinds(), [["d123_on_start", "variables_set", "text_print"]]);
    assert_eq!(u.undo_len(), undo + 1);
    assert!(u.app().status().contains("開始時"), "{}", u.app().status());
    u.press("試玩");
    u.steps(2);
    assert_eq!(u.app().interact.play().unwrap().out.text, "7");
    u.press("停止");

    // 已經有積木：先問；取消不改，放下面時兩份不重疊
    u.h.state_mut().blocks_import("a.xml".into(), xml.as_bytes());
    u.steps(2);
    let before = u.ws();
    u.press("取消");
    assert_eq!((u.ws(), u.undo_len(), u.app().blocks.incoming.is_none()), (before, undo + 1, true));
    u.h.state_mut().blocks_import("a.xml".into(), xml.as_bytes());
    u.steps(2);
    u.press("放在下面");
    let ws = u.ws();
    assert_eq!((ws.stacks.len(), ws.variables.len(), u.undo_len()), (2, 1, undo + 2));
    let top = |i: usize| logic_ast::position(ws.stacks[i].first()).unwrap().1;
    assert!(top(1) > top(0) + 90.0, "{} {}", top(0), top(1));

    // 匯出再取代，內容不變；讀不懂的檔案不改
    let model = u.h.state_mut().blocks_model();
    let text = model.ws.export(&model.look.names());
    u.h.state_mut().blocks_import("b.json".into(), text.as_bytes());
    u.steps(2);
    u.press("取代現有的");
    assert_eq!(u.kinds().concat(), ws.stacks.iter().flatten().map(|b| b.kind.clone()).collect::<Vec<_>>());
    let undo = u.undo_len();
    for bad in ["{}", "<html/>", "abc"] {
        u.h.state_mut().blocks_import("c".into(), bad.as_bytes());
        assert!(u.app().status_is_err() && u.app().blocks.incoming.is_none(), "{bad}");
    }
    assert_eq!(u.undo_len(), undo);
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
    let at = u.top_of_door();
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

/// 點門就轉 60 度並變色；按 A 出現文字。
const DOOR_SCRIPT: &str = r##"{"blocks":{"blocks":[
 {"type":"d123_on_click","id":"a","fields":{"OBJ":"DOOR","AGAIN":"ignore"},"next":{"block":
  {"type":"d123_node_to","id":"b","fields":{"NODE":"node_1","AXIS":"rz"},"inputs":{
    "VALUE":{"block":{"type":"math_number","id":"n1","fields":{"NUM":60}}},
    "SECS":{"block":{"type":"math_number","id":"n2","fields":{"NUM":0.2}}}},"next":{"block":
   {"type":"d123_set_color","id":"c","fields":{"OBJ":"DOOR","COLOR":"#d93025"}}}}}},
 {"type":"d123_on_key","id":"d","fields":{"KEY":"A","AGAIN":"ignore"},"next":{"block":
  {"type":"d123_show_text","id":"e","inputs":{"TEXT":{"block":{"type":"text","id":"t","fields":{"TEXT":"按到 A"}}}}}}}
]}}"##;

impl Ui {
    fn with_door_script() -> Self {
        let mut u = Self::new(vec2(1362.0, 872.0));
        let workspace = DOOR_SCRIPT.replace("DOOR", &u.door);
        u.h.state_mut().exec(Command::SetInteractLogic { workspace });
        assert!(!u.app().status_is_err(), "{}", u.app().status());
        u.steps(2);
        u
    }

    fn turned(&self) -> f64 {
        self.app().interact_values()["node_1"][5]
    }
}

#[test]
fn trying_out_runs_the_blocks_and_leaves_the_model_alone() {
    let mut u = Ui::with_door_script();
    let (undo, rev) = (u.undo_len(), u.app().doc_rev);
    let at = u.top_of_door();
    u.press("試玩");
    assert_eq!(u.turned(), 0.0);
    u.click(at);
    for _ in 0..200 {
        u.steps(1);
        if u.app().anim.play_color(&u.door).is_some() {
            break;
        }
    }
    assert!((u.turned() - 60.0).abs() < 1e-6, "{}", u.turned());
    let door = &crate::anim_ctrl::display_solids(u.app().doc(), &u.app().anim, 0.0)[0];
    assert_eq!((door.color.as_ref(), door.world.x_axis.y > 0.8), ("#d93025", true));

    u.key(Key::A);
    u.steps(2);
    assert_eq!(u.app().interact.play().unwrap().out.text, "按到 A");
    assert!(u.app().interact.editable_preview().is_none(), "試玩時節點面板不能套用");

    u.key(Key::Escape);
    assert!(u.app().interact.play().is_none() && u.app().anim.interact_pose.is_none());
    assert_eq!((u.undo_len(), u.app().doc_rev), (undo, rev), "試玩不留痕");
}

#[test]
fn editing_while_trying_out_stops_it() {
    let mut u = Ui::with_door_script();
    u.press("試玩");
    u.add("時間", "d123_wait");
    assert_eq!(u.kinds().len(), 3, "真的加進去了");
    assert!(u.app().interact.play().is_none());
}

#[test]
fn blocks_have_their_own_export() {
    let mut u = Ui::with_door_script();
    u.press("匯出 HTML…");
    let d = u.app().anim_output.anim_export_dialog.as_ref().unwrap();
    assert_eq!((d.logic, d.interact), (Some(true), Some(false)));
    assert!(d.html && d.clips.iter().all(|c| !c.2));
}

#[test]
fn physics_blocks_run_and_stop_without_touching_the_model() {
    let mut u = Ui::new(vec2(1362.0, 872.0));
    let workspace = PHYSICS_SCRIPT.replace("DOOR", &u.door);
    u.h.state_mut().exec(Command::SetInteractLogic { workspace });
    assert!(!u.app().status_is_err(), "{}", u.app().status());
    u.steps(2);
    let (undo, rev) = (u.undo_len(), u.app().doc_rev);
    let height = |u: &Ui| crate::anim_ctrl::display_solids(u.app().doc(), &u.app().anim, 0.0)[0].world.w_axis.z;
    let start = height(&u);
    u.press("試玩");
    for _ in 0..3000 {
        u.steps(1);
        std::thread::sleep(Duration::from_millis(2));
        if height(&u) > start + 5.0 {
            break;
        }
    }
    assert!(height(&u) > start + 5.0, "推上去了 {}", u.app().status());
    u.key(Key::Escape);
    assert_eq!((height(&u), u.undo_len(), u.app().doc_rev), (start, undo, rev), "停止就還原，模型不變");
    assert!(u.app().blocks.prep.is_none() && u.app().interact.play().is_none());
}

const PHYSICS_SCRIPT: &str = r#"{"blocks":{"blocks":[{"type":"d123_on_start","id":"a","fields":{"AGAIN":"ignore"},
"next":{"block":{"type":"d123_set_body","id":"b","fields":{"OBJ":"DOOR","BODY":"move"},
"next":{"block":{"type":"d123_set_gravity","id":"c","inputs":{"PCT":{"block":{"type":"math_number","id":"n","fields":{"NUM":0}}}},
"next":{"block":{"type":"d123_physics","id":"d","fields":{"RUN":"start"},
"next":{"block":{"type":"d123_push","id":"e","fields":{"OBJ":"DOOR","DIR":"z"},
"inputs":{"SPEED":{"block":{"type":"math_number","id":"m","fields":{"NUM":300}}}}}}}}}}}}}]}}"#;
