//! 互動節點的整套操作：真正的面板按鈕與滑鼠拖拉，走每幀流程。
//!
//! 設環境變數 `D123_FLOW_SHOTS=<資料夾>` 會把每一步的畫面存成 PNG（需要顯示卡）。

use super::*;
use crate::chrome::Act;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;
use geom::interact::Dof;
use std::time::Duration;

struct Ui {
    h: Harness<'static, App>,
    box_id: String,
}

impl Ui {
    fn new() -> Self {
        let mut frame = eframe::Frame::_new_kittest();
        let h = Harness::builder()
            .with_size(vec2(1362.0, 872.0))
            .with_context_setup(ui_kit::configure_style_and_fonts)
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
        let mut out = Self { h, box_id: String::new() };
        out.steps(3);
        out.box_id = out.add_box([100.0, 100.0, 0.0]);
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

    /// 放在格線中央附近，才不會被左上角的面板蓋住。
    fn add_box(&mut self, p: [f64; 3]) -> String {
        let count = self.app().collect_solid_pick_targets().len();
        let t = geom::Transform { p, ..Default::default() };
        self.h.state_mut().exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t });
        for _ in 0..2000 {
            if self.app().collect_solid_pick_targets().len() > count && self.app().camera.anim.is_none() {
                self.steps(2);
                return self.app().selection()[0].clone();
            }
            self.steps(1);
        }
        panic!("等不到網格：{}", self.app().status());
    }

    /// 方塊頂面中心。
    fn top(&self, i: usize) -> Vec3 {
        let targets = self.app().collect_solid_pick_targets();
        let b = targets[i].mesh.bbox;
        let mid = |k: usize| (b.min[k] + b.max[k]) as f32 * 0.5;
        targets[i].model.transform_point3(Vec3::new(mid(0), mid(1), b.max[2] as f32))
    }

    fn at(&self, p: Vec3) -> Pos2 {
        let stage = self.app().chrome.last_stage.expect("3D 畫面應已畫出");
        let s = self.app().camera.world_to_screen(p, stage.width(), stage.height()).expect("要在畫面內");
        stage.min + vec2(s[0], s[1])
    }

    fn event(&mut self, e: Event) {
        self.h.event(e);
        self.steps(1);
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }

    fn click_at(&mut self, p: Vec3) {
        let pos = self.at(p);
        self.event(Event::PointerMoved(pos));
        self.button(pos, true);
        self.button(pos, false);
        self.steps(20);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.event(Event::PointerMoved(from));
        self.button(from, true);
        for i in 1..=8 {
            self.event(Event::PointerMoved(from + (to - from) * (i as f32 / 8.0)));
        }
        self.button(to, false);
        self.steps(2);
    }

    fn press(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.steps(3);
    }

    fn open_panel(&mut self) {
        let ctx = self.h.ctx.clone();
        self.h.state_mut().run_act(Act::InteractNodes, egui::Rect::NOTHING, &ctx);
        self.steps(3);
        assert!(self.app().interact.open);
    }

    fn saved(&self) -> String {
        self.app().doc().to_project_json().expect("序列化")
    }

    fn undo_len(&self) -> usize {
        self.app().history_undo_len()
    }
}

#[test]
fn add_a_hinge_then_drag_it_and_keep_the_pose() {
    let mut u = Ui::new();
    u.open_panel();
    let undo = u.undo_len();
    u.press("增加節點");
    assert!(u.app().interact.draft.is_some(), "{}", u.app().status());
    u.press("鉸鏈");
    assert_eq!(u.undo_len(), undo, "按完成前不改文件");
    u.press("完成");
    let node = u.app().doc().interact.nodes[0].clone();
    assert_eq!((node.dofs[5], node.dofs[0]), (Dof::Free, Dof::Fixed));
    assert_eq!(u.undo_len(), undo + 1);

    u.press("預覽拖拉");
    let before = u.saved();
    let c = u.top(0);
    let (from, to) = (u.at(c + Vec3::new(8.0, 0.0, 0.0)), u.at(c + Vec3::new(0.0, 8.0, 0.0)));
    u.drag(from, to);
    let turned = u.app().interact_values()[&node.id][5];
    assert!((turned - 90.0).abs() < 3.0, "應轉約 90 度：{turned}");
    assert_eq!(u.saved(), before, "預覽不改模型");
    assert_eq!(u.undo_len(), undo + 1);

    u.press("設為目前位置");
    assert_eq!(u.undo_len(), undo + 2, "{}", u.app().status());
    assert_ne!(u.saved(), before);
    assert!(u.app().interact.preview.is_some(), "寫入後可以接著拖");
    u.h.state_mut().exec(Command::Undo);
    u.steps(2);
    assert_eq!(u.saved(), before, "一次復原就回來");
    assert!(!u.app().interact.busy(), "復原後結束預覽");
    assert!(u.app().anim.interact_pose.is_none());
}

#[test]
fn the_dot_moves_by_its_arrow_and_escape_leaves_no_trace() {
    let mut u = Ui::new();
    u.open_panel();
    u.press("增加節點");
    let undo = u.undo_len();
    let frame = |u: &Ui| {
        let (_, scene) = u.app().interact.scene.clone().unwrap();
        u.app().interact.draft.as_ref().unwrap().frame(&scene).unwrap()
    };
    let start = frame(&u);
    let c = start.w_axis.truncate().as_vec3();
    let stage = u.app().chrome.last_stage.unwrap();
    let scale = gizmo_scale(&u.app().camera, c, stage.height());
    // 抓 X 箭頭靠外側的位置
    let grab = c + Vec3::X * scale * 0.9;
    let (from, to) = (u.at(grab), u.at(grab + Vec3::X * 10.0));
    u.drag(from, to);
    let moved = (frame(&u).w_axis - start.w_axis).truncate();
    assert!((moved.x - 10.0).abs() < 1.01 && moved.y.abs() < 1e-6 && moved.z.abs() < 1e-6, "{moved:?}");

    // 點頂面：圓點移到點到的面上，Z 軸朝上
    let top = u.top(0);
    u.click_at(top);
    let placed = frame(&u);
    assert!((placed.w_axis.z - f64::from(top.z)).abs() < 1e-3, "{placed:?}");
    assert!((placed.z_axis.z - 1.0).abs() < 1e-6);

    for pressed in [true, false] {
        u.event(Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
    }
    assert!(!u.app().interact.busy());
    assert!(u.app().doc().interact.is_empty());
    assert_eq!(u.undo_len(), undo);
}

#[test]
fn attached_object_is_picked_in_the_view() {
    let mut u = Ui::new();
    let second = u.add_box([130.0, 100.0, 0.0]);
    u.open_panel();
    u.press("增加節點");
    u.press("點選");
    let first_top = u.top(0);
    u.click_at(first_top);
    let attach = u.app().interact.draft.as_ref().unwrap().node.attach.clone();
    assert_eq!(attach, Some(AnimTarget::node(&u.box_id)));
    u.press("滑軌");
    u.press("完成");
    let n = &u.app().doc().interact.nodes[0];
    assert_eq!((&n.target, &n.attach), (&AnimTarget::node(second), &Some(AnimTarget::node(&u.box_id))));
}

#[test]
fn starting_another_tool_or_animation_ends_the_preview() {
    let mut u = Ui::new();
    let id = u.box_id.clone();
    let mut node = InteractNode::new("node_1", AnimTarget::node(id));
    node.dofs[0] = Dof::Free;
    u.h.state_mut().exec(Command::UpsertInteractNode { node });
    let ctx = u.h.ctx.clone();
    for act in [Act::Prim(PrimKind::Sphere), Act::Animation] {
        let app = u.h.state_mut();
        app.interact.open = true;
        app.interact_exit(InteractExit::StartPreview);
        assert!(app.anim.suppresses_explode() && app.interact.busy());
        app.run_act(act, egui::Rect::NOTHING, &ctx);
        assert!(!app.interact.busy() && app.anim.interact_pose.is_none(), "{act:?}");
    }
    // 動畫模式中整個功能灰顯並說明原因
    assert_eq!(u.app().interact_blocked(), Some("err.interact.animating"));
}

#[test]
fn export_button_opens_the_dialog_for_all_objects() {
    let mut u = Ui::new();
    let mut node = InteractNode::new("node_1", AnimTarget::node(u.box_id.clone()));
    node.dofs[0] = Dof::Free;
    u.h.state_mut().exec(Command::UpsertInteractNode { node });
    assert!(!u.app().selection().is_empty());
    u.open_panel();
    u.press("匯出 HTML…");
    let d = u.app().anim_output.anim_export_dialog.as_ref().unwrap();
    assert_eq!((d.html, d.interact, d.only_selected), (true, Some(true), Some(false)));
}

/// 節點放到和旁邊物件的接觸處，回傳座標系。
fn place_on_contact(u: &mut Ui, p: Vec3) -> DMat4 {
    let stage = u.app().chrome.last_stage.unwrap();
    let s = u.app().camera.world_to_screen(p, stage.width(), stage.height()).unwrap();
    let app = u.h.state_mut();
    app.interact_place_at(Cursor { x: s[0] + 3.0, y: s[1] - 2.0, w: stage.width(), h: stage.height() }, false);
    let scene = app.interact_scene();
    app.interact.draft.as_ref().unwrap().frame(&scene).unwrap()
}

#[test]
fn the_dot_snaps_to_the_face_two_boxes_share() {
    let mut u = Ui::new();
    u.add_box([120.0, 100.0, 0.0]);
    u.open_panel();
    u.press("增加節點");
    let list = u.h.state_mut().interact_contacts();
    assert_eq!(list.len(), 1, "{list:?}");
    assert!((list[0].center - Vec3::new(110.0, 100.0, 10.0)).length() < 1e-3, "{list:?}");
    assert_eq!((list[0].corners.len(), list[0].mids.len()), (4, 4));

    let f = place_on_contact(&mut u, list[0].center);
    assert!((f.w_axis.truncate().as_vec3() - list[0].center).length() < 1e-3, "{f:?}");
    assert!((f.z_axis.x - 1.0).abs() < 1e-6, "Z 軸對齊接觸面的法向：{f:?}");
    // 邊中點：X 軸沿著那條邊
    let f = place_on_contact(&mut u, Vec3::new(110.0, 100.0, 20.0));
    assert!((f.w_axis.truncate().as_vec3() - Vec3::new(110.0, 100.0, 20.0)).length() < 1e-3, "{f:?}");
    assert!((f.x_axis.y.abs() - 1.0).abs() < 1e-6 && (f.z_axis.x - 1.0).abs() < 1e-6, "{f:?}");
}

#[test]
fn the_dot_snaps_to_the_line_where_two_cylinders_touch() {
    let mut u = Ui::new();
    let params = || [("r".to_owned(), 10.0), ("h".to_owned(), 30.0)].into_iter().collect();
    for x in [140.0, 160.0] {
        let t = geom::Transform { p: [x, 60.0, 0.0], ..Default::default() };
        let count = u.app().collect_solid_pick_targets().len();
        u.h.state_mut().exec(Command::AddPrim { kind: PrimKind::Cylinder, params: params(), t });
        for _ in 0..2000 {
            if u.app().collect_solid_pick_targets().len() > count && u.app().camera.anim.is_none() {
                break;
            }
            u.steps(1);
        }
    }
    u.open_panel();
    u.press("增加節點");
    let list = u.h.state_mut().interact_contacts();
    assert_eq!(list.len(), 1, "{list:?}");
    let c = &list[0];
    assert!(c.line && (c.center - Vec3::new(150.0, 60.0, 15.0)).length() < 0.02, "{c:?}");
    let f = place_on_contact(&mut u, c.center);
    assert!((f.w_axis.truncate().as_vec3() - c.center).length() < 1e-3, "{f:?}");
    assert!((f.z_axis.z - 1.0).abs() < 1e-3, "Z 軸沿著接觸線：{f:?}");
}
