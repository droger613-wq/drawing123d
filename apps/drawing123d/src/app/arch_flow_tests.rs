//! 建築CAD模式的整套操作：用滑鼠與鍵盤事件走真正的每幀流程，
//! 從畫矩形、推拉成實體，到上色、橡皮擦與復原。
//!
//! 平常不需要顯示卡；設環境變數 `D123_FLOW_SHOTS=<資料夾>` 會把每一步的畫面存成 PNG。

use super::state::App;
use crate::UiProfile;
use crate::input::Armed;
use doc::SceneNode;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::Harness;
use geom::LengthUnit;
use glam::Vec3;
use std::time::Duration;

struct Flow {
    h: Harness<'static, App>,
    shots: Option<std::path::PathBuf>,
}

impl Flow {
    fn new() -> Self {
        let mut app = App::new();
        app.apply_profile(UiProfile::Architectural, LengthUnit::M);
        let shots = std::env::var_os("D123_FLOW_SHOTS").map(std::path::PathBuf::from);
        let mut builder = Harness::builder()
            .with_size(vec2(1362.0, 872.0))
            .with_context_setup(ui_kit::configure_style_and_fonts)
            .with_accessibility_check(false)
            .allow_missing_glyphs();
        if shots.is_some() {
            let state = egui_kittest::wgpu::create_render_state(
                egui_kittest::wgpu::default_wgpu_setup(),
                egui_wgpu_options(),
            );
            viewport_egui::init_gpu_viewport(&state);
            builder = builder.renderer(egui_kittest::wgpu::WgpuTestRenderer::from_render_state(state));
        }
        let mut frame = eframe::Frame::_new_kittest();
        let h = builder.build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), app);
        let mut flow = Self { h, shots };
        flow.steps(3);
        flow
    }

    fn app(&self) -> &App {
        self.h.state()
    }

    /// 走幾幀；背景幾何運算在別的執行緒，每幀留一點時間給它。
    fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        for _ in 0..2000 {
            if done(self.app()) {
                return;
            }
            self.steps(1);
        }
        panic!("等不到：{what}（{}）", self.app().status());
    }

    fn at(&self, x: f32, y: f32, z: f32) -> Pos2 {
        let stage = self.app().chrome.last_stage.expect("3D 畫面應已畫出");
        let p = self
            .app()
            .camera
            .world_to_screen(Vec3::new(x, y, z), stage.width(), stage.height())
            .expect("要在畫面內");
        stage.min + vec2(p[0], p[1])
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
        self.steps(2);
        // 隔開兩次點擊，避免被當成雙擊
        std::thread::sleep(Duration::from_millis(5));
        self.steps(20);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.event(Event::PointerMoved(from));
        self.button(from, true);
        for i in 1..=6 {
            self.event(Event::PointerMoved(from + (to - from) * (i as f32 / 6.0)));
        }
    }

    fn key(&mut self, key: Key) {
        self.event(Event::ModifiersChanged(Modifiers::NONE));
        for pressed in [true, false] {
            self.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
        }
        self.steps(1);
    }

    fn shot(&mut self, name: &str) {
        if let Some(dir) = &self.shots {
            self.h.render().expect("算圖").save(dir.join(format!("{name}.png"))).expect("存圖");
        }
    }

    fn solids(&self) -> usize {
        self.app().doc().nodes.iter().filter(|n| matches!(n, SceneNode::Solid(_))).count()
    }

    fn sketch_lines(&self) -> usize {
        let lines = |n: &SceneNode| if let SceneNode::Sketch(s) = n { s.entities.len() } else { 0 };
        self.app().doc().nodes.iter().map(lines).sum()
    }

    /// 按 R，在地面畫一個矩形。
    fn draw_rect(&mut self, a: [f32; 2], b: [f32; 2]) {
        self.key(Key::R);
        assert!(matches!(self.app().input.armed, Some(Armed::SketchPlane(_))), "按 R 後要先選平面");
        let start = self.at(a[0] + 5.0, a[1] - 5.0, 0.0);
        self.click(start);
        assert!(self.app().sketch_session.is_some(), "點地面後應進入草圖：{}", self.app().status());
        self.wait("鏡頭轉正", |a| a.camera.anim.is_none());
        let (pa, pb) = (self.at(a[0], a[1], 0.0), self.at(b[0], b[1], 0.0));
        self.click(pa);
        self.click(pb);
    }
}

fn egui_wgpu_options() -> eframe::egui_wgpu::RendererOptions {
    Default::default()
}

#[test]
fn rectangle_push_pull_paint_and_erase() {
    let mut f = Flow::new();
    f.draw_rect([80.0, 85.0], [120.0, 115.0]);
    f.shot("1_rect");

    // 不離開草圖直接推拉：點矩形內部，輸入高度
    f.key(Key::P);
    f.wait("鏡頭停下", |a| a.camera.anim.is_none());
    let inside = f.at(100.0, 100.0, 0.0);
    f.click(inside);
    assert!(f.app().feature_session.is_some(), "點區域後應開始推拉：{}", f.app().status());
    f.shot("2_push");
    f.key(Key::Enter);
    f.wait("推拉成實體", |a| a.doc().nodes.iter().any(|n| matches!(n, SceneNode::Solid(_))));
    f.wait("實體網格", |a| !a.collect_solid_pick_targets().is_empty());
    assert_eq!(f.solids(), 1);

    // 顏料桶
    f.key(Key::B);
    f.wait("鏡頭停下", |a| a.camera.anim.is_none());
    assert_eq!(f.app().input.armed, Some(Armed::Paint));
    f.h.state_mut().mat.picker.color_hex = "#d9534f".into();
    let bbox = f.app().collect_solid_pick_targets()[0].mesh.bbox;
    let top = f.at(100.0, 100.0, bbox.max[2] as f32);
    f.click(top);
    assert_eq!(f.app().doc().flatten(false)[0].color, "#d9534f", "{}", f.app().status());
    f.steps(3);
    f.shot("3_paint");

    // 橡皮擦：點實體
    f.key(Key::E);
    f.click(top);
    assert_eq!(f.solids(), 0, "{}", f.app().status());
    f.h.state_mut().exec(session::Command::Undo);
    f.steps(2);
    assert_eq!(f.solids(), 1, "一次復原就回來");
}

#[test]
fn eraser_drags_across_sketch_lines() {
    let mut f = Flow::new();
    f.draw_rect([80.0, 85.0], [120.0, 115.0]);
    f.key(Key::E);
    assert_eq!(f.app().input.armed, Some(Armed::Erase), "草圖中也能直接換橡皮擦");
    f.wait("鏡頭停下", |a| a.camera.anim.is_none());
    let before = f.sketch_lines();
    assert!(before >= 1, "離開草圖後線要留著");
    let (from, to) = (f.at(100.0, 75.0, 0.0), f.at(100.0, 95.0, 0.0));
    f.drag(from, to);
    f.shot("4_erase_drag");
    assert_eq!(f.sketch_lines(), before, "放開前不改文件");
    f.button(to, false);
    f.steps(2);
    assert_eq!(f.sketch_lines(), before - 1, "{}", f.app().status());
    f.shot("5_erased");
}
