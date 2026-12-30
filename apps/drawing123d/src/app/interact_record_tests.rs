//! 錄製鏡頭的整套操作：真正按住控制球的按鈕，走每幀流程。

use super::*;
use crate::chrome::Act;
use crate::interact::camera_pad::SWITCH;
use egui::accesskit::Role;
use egui::{Event, Modifiers, PointerButton, Pos2, TouchPhase, Vec2};
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;
use std::time::Duration;

const PC: Vec2 = vec2(1362.0, 872.0);
const PHONE: Vec2 = vec2(390.0, 844.0);
/// 控制球各部分的順序，見 `camera_pad::KEYS`。
const RIGHT: usize = 0;
const UP: usize = 2;
const AHEAD: usize = 4;

struct Ui {
    h: Harness<'static, App>,
}

impl Ui {
    fn new(size: Vec2) -> Self {
        let mut frame = eframe::Frame::_new_kittest();
        let h = Harness::builder()
            .with_size(size)
            .with_step_dt(1.0 / 30.0)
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
        let ctx = out.h.ctx.clone();
        out.h.state_mut().run_act(Act::InteractCamera, egui::Rect::NOTHING, &ctx);
        out.steps(3);
        assert!(out.app().shots.open && out.app().shots.rig.pad.size > 0.0);
        out
    }

    fn app(&self) -> &App {
        self.h.state()
    }

    fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.h.step();
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn press(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.steps(3);
    }

    /// 送進輸入，和 eframe 一樣先經過 `raw_input_hook`。
    fn input(&mut self, events: Vec<Event>) {
        let ctx = self.h.ctx.clone();
        let mut raw = egui::RawInput { events, ..Default::default() };
        self.h.state_mut().rig_input(&ctx, &mut raw);
        for e in raw.events {
            self.h.event(e);
        }
    }

    fn mouse(&mut self, at: Pos2, pressed: bool) {
        let button = Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.input(vec![Event::PointerMoved(at), button]);
    }

    fn at(&self, part: usize) -> Pos2 {
        self.app().shots.rig.pad.key_at(part)
    }

    /// 拖曳中間的視角方塊。
    fn drag_cube(&mut self, by: Vec2) {
        let from = self.app().shots.rig.pad.center;
        self.mouse(from, true);
        self.steps(1);
        for k in 1..=5 {
            self.input(vec![Event::PointerMoved(from + by * (k as f32 / 5.0))]);
            self.steps(1);
        }
        self.mouse(from + by, false);
        self.steps(3);
    }

    /// 按住一個按鈕幾幀，放開後等它停下來。
    fn hold(&mut self, part: usize, frames: usize) {
        let at = self.at(part);
        self.mouse(at, true);
        assert_ne!(self.app().shots.rig.pad.push(), RigPush::default(), "按到第 {part} 個");
        self.steps(frames);
        self.mouse(at, false);
        self.steps(60);
    }

    /// 按圓鈕打開角度欄位。
    fn show_turns(&mut self) {
        let at = self.at(SWITCH);
        self.mouse(at, true);
        self.steps(1);
        self.mouse(at, false);
        self.steps(3);
    }

    /// 在欄位輸入角度（0 左右、1 上下、2 歪斜），等它轉完。
    fn turn(&mut self, which: usize, deg: f64) {
        self.h.state_mut().rig_turn(which, deg);
        for _ in 0..200 {
            self.steps(1);
            if self.app().shots.rig.turning.is_none() {
                return;
            }
        }
        panic!("一直轉不到 {deg}");
    }

    fn settle(&mut self) {
        for _ in 0..200 {
            if self.app().camera.anim.is_none() {
                break;
            }
            self.steps(1);
        }
        self.steps(2);
        assert!(self.app().camera.anim.is_none());
    }

    fn cam(&self) -> CameraAt {
        self.app().rig_at()
    }

    fn shots(&self) -> &[CameraShot] {
        &self.app().session.doc.interact.camera.shots
    }
}

fn gap(a: [f64; 3], b: [f64; 3]) -> f64 {
    len(sub(a, b))
}

#[test]
fn holding_an_arrow_keeps_moving_and_letting_go_stops() {
    let mut u = Ui::new(PC);
    let from = u.cam();
    u.hold(RIGHT, 10);
    let short = gap(u.cam().pos, from.pos);
    assert!(short > 5.0 && (gap(u.cam().pos, from.pos) - gap(u.cam().target, from.target)).abs() < 0.01, "平移：{short}");
    let from = u.cam();
    u.hold(RIGHT, 30);
    assert!(gap(u.cam().pos, from.pos) > short * 1.8, "按越久走越遠");
    let still = u.cam();
    u.steps(20);
    assert_eq!(u.cam(), still);
    let from = u.cam();
    u.drag_cube(vec2(60.0, 0.0));
    assert!(gap(u.cam().pos, from.pos) > 5.0 && gap(u.cam().target, from.target) < 0.01, "繞著中心轉");
    u.turn(2, 20.0);
    assert_eq!(u.cam().roll, 20.0);
    u.press("擺正");
    assert_eq!(u.cam().roll, 0.0);
    assert!(u.shots().is_empty(), "沒按錄製不會存");
}

#[test]
fn a_recorded_move_is_saved_in_one_step_and_plays_back() {
    let mut u = Ui::new(PC);
    let undo = u.app().history_undo_len();
    let start = u.cam();
    u.press("從目前畫面開始錄製");
    u.hold(AHEAD, 15);
    u.turn(2, 20.0);
    let end = u.cam();
    u.press("停止錄製");
    assert_eq!(u.app().history_undo_len(), undo + 1);
    let shot = u.shots()[0].clone();
    let path = shot.path.clone().unwrap();
    assert!(path.secs() > 2.5 && path.about.is_none(), "{}", path.secs());
    assert_eq!(u.app().session.doc.interact.camera.start.as_ref(), Some(&shot.id), "第一個就是開場");
    assert!(gap(shot.pos, start.pos) < 0.01, "從按下錄製時的畫面開始");

    u.press("播放");
    assert!(gap(u.cam().pos, start.pos) < 1.0, "從起點播");
    for _ in 0..600 {
        if u.app().shots.rig.run.is_none() {
            break;
        }
        u.steps(1);
    }
    assert!(u.app().shots.rig.run.is_none(), "播完自己停");
    assert!(gap(u.cam().pos, end.pos) < 0.5 && (u.cam().roll - end.roll).abs() < 0.1);

    // 重錄：取代同一段
    u.press("重錄");
    u.hold(UP, 10);
    u.press("停止錄製");
    assert_eq!(u.shots().len(), 1);
    assert!(u.shots()[0].path.as_ref().unwrap().secs() < path.secs());
    u.h.state_mut().shots_close();
    u.steps(2);
    assert_eq!(u.cam().roll, 0.0, "關掉面板後不留傾斜");
}

#[test]
fn a_saved_view_can_be_the_starting_point() {
    let mut u = Ui::new(PC);
    u.press("把目前畫面存成鏡頭");
    let start = u.cam();
    u.hold(RIGHT, 20);
    u.press("從這裡錄製");
    assert!(gap(u.app().shots.rig.run.as_ref().map_or([0.0; 3], first_sample), start.pos) < 0.01, "回到存下的畫面");
    u.hold(UP, 10);
    u.h.key_press(Key::Escape);
    u.steps(3);
    assert_eq!(u.shots().len(), 1);
    assert!(u.shots()[0].path.is_some(), "Esc 也會存");
}

fn first_sample(run: &Run) -> [f64; 3] {
    match run {
        Run::Record { samples, .. } => samples[0].1.pos,
        Run::Play { .. } => panic!("應該在錄製"),
    }
}

#[test]
fn trying_it_out_plays_the_opening_recording_and_then_puts_the_view_back() {
    let mut u = Ui::new(PC);
    let start = u.cam();
    u.press("從目前畫面開始錄製");
    u.hold(AHEAD, 15);
    u.turn(2, 20.0);
    u.press("停止錄製");
    let end = u.cam();
    let secs = u.shots()[0].path.as_ref().unwrap().secs();
    u.press("擺正");
    u.hold(RIGHT, 10);
    let before = u.cam();
    u.press("試看");
    assert!(gap(u.cam().pos, start.pos) < 1.0 && u.cam().roll == 0.0, "從起點播");
    let playing = |u: &Ui| u.app().shots.playing.as_ref().is_some_and(|p| p.director.playing());
    let mut frames = 0;
    while playing(&u) && frames < 600 {
        u.steps(1);
        frames += 1;
    }
    assert!(f64::from(frames) / 30.0 > secs * 0.8, "照錄的速度播：{frames} 幀，錄了 {secs} 秒");
    assert!(gap(u.cam().pos, end.pos) < 0.5 && (u.cam().roll - end.roll).abs() < 0.1, "停在最後的畫面");
    u.press("結束試看");
    assert!(gap(u.cam().pos, before.pos) < 0.01 && u.cam().roll == 0.0);
}

#[test]
fn a_block_plays_a_recording_seen_from_an_object() {
    let mut u = Ui::new(PC);
    let target = rig_subjects(&u.h.state_mut().interact_scene())[0].1.clone();
    let ctx = u.h.ctx.clone();
    u.h.state_mut().rig_choose(&ctx, Some((target, true)));
    u.settle();
    let eye = u.cam().pos;
    u.press("從目前畫面開始錄製");
    u.drag_cube(vec2(60.0, 0.0));
    u.steps(20);
    u.press("停止錄製");
    let end = u.cam();
    u.h.state_mut().rig_choose(&ctx, None);
    let mut camera = u.app().session.doc.interact.camera.clone();
    let id = camera.shots[0].id.clone();
    camera.start = None;
    u.h.state_mut().exec(Command::SetInteractCamera { setup: camera });
    let workspace = format!(
        r#"{{"blocks":{{"blocks":[{{"type":"d123_on_start","id":"e","fields":{{"AGAIN":"ignore"}},"next":{{"block":
        {{"type":"d123_camera_play","id":"p","fields":{{"SHOT":"{id}"}},"next":{{"block":
        {{"type":"d123_show_text","id":"t","inputs":{{"TEXT":{{"block":{{"type":"text","id":"x","fields":{{"TEXT":"播完"}}}}}}}}}}}}}}}}}}]}}}}"#
    );
    u.h.state_mut().exec(Command::SetInteractLogic { workspace });
    u.h.state_mut().run_act(Act::InteractBlocks, egui::Rect::NOTHING, &ctx);
    u.h.state_mut().play_start();
    let shown = |u: &Ui| crate::anim_ctrl::display_solids(&u.app().session.doc, &u.app().anim, 0.0).len();
    let playing = |u: &Ui| u.app().shots.playing.as_ref().is_some_and(|p| p.director.playing());
    let wait = |u: &mut Ui, on: bool| {
        for _ in 0..2000 {
            if playing(u) == on {
                break;
            }
            u.steps(1);
        }
        assert_eq!(playing(u), on);
    };
    wait(&mut u, true);
    u.steps(2);
    assert!(gap(u.cam().pos, eye) < 0.01, "從眼睛看出去");
    assert_eq!(shown(&u), 0, "自己不畫");
    wait(&mut u, false);
    u.steps(3);
    assert_eq!(u.app().interact.play().unwrap().out.text, "播完", "播完才做下一塊");
    assert!(gap(u.cam().target, end.target) < 0.5, "停在最後的畫面");
    u.h.state_mut().interact_stop();
    u.steps(2);
    assert_eq!(shown(&u), 1);
}

/// 畫面上唯一一個實體的位置。
fn solid_at(u: &Ui) -> [f64; 3] {
    let solids = crate::anim_ctrl::display_solids(&u.app().session.doc, &u.app().anim, 0.0);
    solids[0].world.w_axis.truncate().to_array()
}

fn moved(u: &Ui) -> [f64; 3] {
    u.app().shots.rig.about.as_ref().unwrap().moved
}

#[test]
fn third_person_buttons_push_the_object_and_the_camera_follows() {
    let mut u = Ui::new(PC);
    let target = rig_subjects(&u.h.state_mut().interact_scene())[0].1.clone();
    let ctx = u.h.ctx.clone();
    u.h.state_mut().rig_choose(&ctx, Some((target.clone(), false)));
    u.settle();
    let center = u.app().shots.rig.about.as_ref().unwrap().size.center;
    let home = solid_at(&u);
    assert!(gap(u.cam().target, center) < 0.01);
    let from = u.cam();
    u.press("從目前畫面開始錄製");
    u.hold(AHEAD, 30);
    let by = moved(&u);
    let ahead = sub(from.target, from.pos);
    assert!(by[0].hypot(by[1]) > 5.0 && by[2].abs() < 1e-9, "沿地面走：{by:?}");
    assert!(by[0] * ahead[0] + by[1] * ahead[1] > 0.0, "往畫面裡面走");
    assert!(gap(solid_at(&u), add(home, by)) < 1e-6, "畫面上的物件真的移動了");
    assert!(gap(u.cam().target, add(center, by)) < 0.01);
    let dist = |c: CameraAt| gap(c.pos, c.target);
    assert!((dist(u.cam()) - dist(from)).abs() < 0.01, "不是拉近拉遠");
    u.drag_cube(vec2(60.0, 0.0));
    let turned = u.cam().pos;
    u.turn(0, 120.0);
    assert!(gap(u.cam().pos, turned) > 5.0 && gap(u.cam().target, add(center, by)) < 0.01, "輸入角度繞著它轉");
    assert_eq!(moved(&u), by, "轉視角不會推到物件");
    u.hold(UP, 10);
    let end = moved(&u);
    assert!(end[2] > 1.0);
    u.press("停止錄製");
    let shot = u.shots()[0].clone();
    let path = shot.path.unwrap();
    let about = path.about.clone().unwrap();
    assert!(about.object == object_id(&target) && !about.first && about.carry);
    assert!(gap(path.moved(0.0).unwrap(), [0.0; 3]) < 0.001 && gap(path.moved(99.0).unwrap(), end) < 0.001);
    assert!(gap(moved(&u), end) < 1e-9, "錄完留在原地，可以接著錄下一段");

    u.press("物件回原位");
    u.steps(2);
    assert!(gap(solid_at(&u), home) < 1e-9 && gap(u.cam().target, center) < 0.01);
    u.press("播放");
    for _ in 0..600 {
        if u.app().shots.rig.run.is_none() {
            break;
        }
        u.steps(1);
    }
    u.steps(1);
    assert!(gap(solid_at(&u), add(home, end)) < 0.01, "播放時物件跟著走");

    // 試看也一樣，結束後回到控制球推到的地方
    u.press("試看");
    assert!(gap(solid_at(&u), home) < 1.0, "從原位開始");
    for _ in 0..600 {
        if !u.app().shots.playing.as_ref().is_some_and(|p| p.director.playing()) {
            break;
        }
        u.steps(1);
    }
    assert!(gap(solid_at(&u), add(home, end)) < 0.01);
    u.press("結束試看");
    u.h.state_mut().shots_close();
    u.steps(2);
    assert!(gap(solid_at(&u), home) < 1e-9, "關掉面板就回原位");
    assert!(u.app().anim.interact_pose.is_none());
}

#[test]
fn first_person_walks_the_object_and_hides_it() {
    let mut u = Ui::new(PC);
    let target = rig_subjects(&u.h.state_mut().interact_scene())[0].1.clone();
    let ctx = u.h.ctx.clone();
    u.h.state_mut().rig_choose(&ctx, Some((target.clone(), false)));
    u.settle();
    let center = u.app().shots.rig.about.as_ref().unwrap().size.center;
    assert_eq!(u.app().build_render_instances().len(), 1);
    u.press("第一人稱");
    u.settle();
    let eye = u.cam().pos;
    assert!((eye[0] - center[0]).hypot(eye[1] - center[1]) < 0.01 && eye[2] > center[2]);
    assert!(u.app().build_render_instances().is_empty(), "自己不畫");
    u.press("從目前畫面開始錄製");
    u.drag_cube(vec2(60.0, 0.0));
    assert!(gap(u.cam().pos, eye) < 0.01 && moved(&u) == [0.0; 3], "原地轉頭");
    u.hold(AHEAD, 15);
    let by = moved(&u);
    assert!(gap(by, [0.0; 3]) > 1.0 && gap(u.cam().pos, add(eye, by)) < 0.01, "物件跟著走");
    u.press("停止錄製");
    let shot = u.shots()[0].clone();
    let path = shot.path.unwrap();
    let about = path.about.clone().unwrap();
    assert_eq!((about.object, about.first, about.carry), (object_id(&target), true, true));
    assert!(gap(path.moved(99.0).unwrap(), by) < 0.001);
    assert!((shot.fov - play::camera::EYE_FOV).abs() < 0.01);

    u.press("第三人稱");
    u.settle();
    assert!(gap(u.cam().target, add(center, by)) < 0.01, "換成第三人稱仍在走到的地方");
    u.h.state_mut().rig_choose(&ctx, None);
    u.steps(2);
    assert_eq!(u.app().build_render_instances().len(), 1, "回到全域就看得到");
    assert!(u.app().anim.interact_pose.is_none(), "物件也回原位");
}

#[test]
fn on_a_phone_two_fingers_push_two_arrows_beside_the_frame() {
    let mut u = Ui::new(PHONE);
    u.press("從目前畫面開始錄製");
    let stage = u.app().chrome.last_stage.unwrap();
    assert!(stage.contains_rect(u.app().shots.rig.pad.rect()), "整個控制球都在畫面裡");
    let touch = |id, phase, pos| Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(id), phase, pos, force: None };
    let (right, ahead) = (u.at(RIGHT), u.at(AHEAD));
    u.input(vec![touch(1, TouchPhase::Start, right), touch(2, TouchPhase::Start, ahead)]);
    assert_eq!(u.app().shots.rig.pad.push(), RigPush { right: 1.0, ahead: 1.0, ..Default::default() });
    let from = u.cam();
    u.steps(15);
    assert!(gap(u.cam().pos, from.pos) > 5.0);
    u.input(vec![touch(1, TouchPhase::End, right), touch(2, TouchPhase::End, ahead)]);
    u.steps(60);
    u.press("停止錄製");
    assert!(u.shots()[0].path.is_some());
}

#[test]
fn typing_an_angle_turns_the_view_there() {
    let mut u = Ui::new(PC);
    assert!(u.h.query_by_role_and_label(Role::SpinButton, "左右").is_none(), "平常收起來");
    u.show_turns();
    let from = u.cam();
    let at = u.h.get_by_role_and_label(Role::SpinButton, "左右").rect().center();
    u.mouse(at, true);
    u.steps(1);
    u.mouse(at, false);
    u.steps(3);
    let key = |pressed| Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    u.input(vec![Event::Text("90".into())]);
    u.steps(2);
    u.input(vec![key(true), key(false)]);
    u.steps(60);
    let to = u.cam();
    let away = sub(to.pos, to.target);
    assert!(away[0] > 1.0 && away[1].abs() < 0.01, "轉到右邊：{away:?}");
    assert!(gap(to.target, from.target) < 0.01 && (gap(to.pos, to.target) - gap(from.pos, from.target)).abs() < 0.01);

    u.turn(1, 90.0);
    u.turn(0, 0.0);
    let top = sub(u.cam().pos, u.cam().target);
    assert!(top[0].abs() < 0.05 && top[2] > 1.0, "正上方：{top:?}");

    // 轉到一半拖曳方塊，就照手指的
    u.h.state_mut().rig_turn(0, 90.0);
    u.steps(2);
    u.drag_cube(vec2(0.0, -80.0));
    let left = u.cam();
    u.steps(30);
    assert_eq!(u.cam(), left);
    u.show_turns();
    assert!(u.h.query_by_role_and_label(Role::SpinButton, "左右").is_none());
}
