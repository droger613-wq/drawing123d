//! 按住 Shift 拖拉：移動走直線、旋轉每次 90°。

use crate::app::App;
use crate::gizmo_ctrl::GizmoController;
use crate::interact::dot::{DotDrag, Handle, Screen};
use geom::{PrimKind, Transform};
use glam::{DMat4, DVec3, Vec3};
use session::Command;
use viewport::Camera;
use viewport::gizmo::GizmoHandle;
use viewport::snap::SnapConfig;
use viewport_egui::DragMods;

const W: f32 = 1000.0;
const H: f32 = 700.0;
const FREE: DragMods = DragMods { alt: true, shift: false, copy: false };
const SHIFT: DragMods = DragMods { alt: false, shift: true, copy: false };

fn at(camera: &Camera, p: Vec3) -> [f32; 2] {
    camera.world_to_screen(p, W, H).expect("要在畫面內")
}

fn gizmo(camera: &Camera, handle: GizmoHandle, from: Vec3) -> GizmoController {
    let s = at(camera, from);
    let mut g = GizmoController::new();
    assert!(g.begin_drag(handle, camera, DVec3::ZERO, None, s[0], s[1], W, H, vec!["a".into()], Default::default()));
    g
}

#[test]
fn plane_handle_goes_straight_along_the_longer_side() {
    let (camera, cfg) = (App::new().camera, SnapConfig::default());
    let mut g = gizmo(&camera, GizmoHandle::Plane(2), Vec3::ZERO);
    let mut drag = |p: Vec3, mods| {
        let s = at(&camera, p);
        g.update_drag(&camera, s[0], s[1], W, H, mods, &cfg, &[]);
        g.drag.as_ref().unwrap().delta_vec
    };
    let free = drag(Vec3::new(30.0, 8.0, 0.0), FREE);
    assert!((free[0] - 30.0).abs() < 0.1 && (free[1] - 8.0).abs() < 0.1, "{free:?}");
    let x = drag(Vec3::new(30.0, 8.0, 0.0), SHIFT);
    assert!((x[0] - 30.0).abs() < 1e-3 && x[1] == 0.0 && x[2] == 0.0, "{x:?}");
    // 中途改往另一邊拖就換方向，不必放開
    let y = drag(Vec3::new(5.0, -40.0, 0.0), SHIFT);
    assert!(y[0] == 0.0 && (y[1] + 40.0).abs() < 1e-3, "{y:?}");
}

#[test]
fn rotating_with_shift_stops_every_quarter_turn() {
    let (camera, mut cfg) = (App::new().camera, SnapConfig::default());
    let on_ring = |deg: f32| Vec3::new(deg.to_radians().cos(), deg.to_radians().sin(), 0.0) * 30.0;
    let mut g = gizmo(&camera, GizmoHandle::Rotate(2), on_ring(0.0));
    let mut turn = |deg: f32, mods, cfg: &SnapConfig| {
        let s = at(&camera, on_ring(deg));
        g.update_drag(&camera, s[0], s[1], W, H, mods, cfg, &[]);
        g.drag.as_ref().unwrap().angle_deg
    };
    assert_eq!(turn(40.0, SHIFT, &cfg), 0.0);
    assert_eq!(turn(63.0, SHIFT, &cfg), 90.0);
    assert_eq!(turn(-100.0, SHIFT, &cfg), -90.0);
    // 關掉貼齊時也有效
    cfg.enabled = false;
    assert_eq!(turn(63.0, SHIFT, &cfg), 90.0);
    assert!((turn(63.0, FREE, &cfg) - 63.0).abs() < 0.1);
}

#[test]
fn dragging_an_object_with_shift_held_from_the_start_goes_straight() {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let id = app.selection()[0].clone();
    crate::select_tests::fill_display_meshes(&mut app);
    // 頂面中間偏一點，避開角點與邊
    let p = Vec3::new(3.0, 2.0, 20.0);
    let (a, b) = (at(&app.camera, p), at(&app.camera, p + Vec3::new(30.0, 9.0, 0.0)));
    app.scene_drag_start(a[0], a[1], W, H, true);
    app.scene_drag_move(b[0], b[1], W, H, SHIFT);
    app.scene_drag_end();
    let t = app.doc().get(&id).unwrap().transform().p;
    assert!((t[0] - 30.0).abs() < 1e-6 && t[1] == 0.0 && t[2] == 0.0, "{t:?}");
}

#[test]
fn the_node_centre_goes_straight_along_its_own_axis() {
    let camera = App::new().camera;
    // 節點轉了 30°，直線跟著節點自己的方向
    let frame = DMat4::from_rotation_z(30f64.to_radians());
    let dir = frame.x_axis.truncate().as_vec3();
    let screen = Screen { camera: &camera, w: W, h: H };
    let drag = DotDrag::begin(Handle::Center, frame, Vec3::ZERO, Vec3::Z).unwrap();
    let out = drag.straight(&screen, at(&camera, dir * 24.3), None, 1.0).unwrap();
    assert!((out.w_axis.truncate().as_vec3() - dir * 24.0).length() < 1e-3, "{out:?}");
    // 旁邊有吸附點：停在直線上正對它的位置
    let side = frame.y_axis.truncate().as_vec3() * 7.0;
    let out = drag.straight(&screen, at(&camera, dir * 24.3), Some(dir * 25.5 + side), 1.0).unwrap();
    assert!((out.w_axis.truncate().as_vec3() - dir * 25.5).length() < 1e-3, "{out:?}");
    assert_eq!(out.x_axis, frame.x_axis, "方向不變");
}
