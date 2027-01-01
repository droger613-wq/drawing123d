use super::*;
use crate::sketch_ctrl::SketchSession;

const PX: f32 = 0.2;

/// 建築模式、格點 10 mm 的草圖。
fn session(tool: SketchTool, world: DMat4) -> SketchSession {
    let mut ss = SketchSession::enter("s".into(), 10.0, false);
    ss.set_tool(tool);
    ss.infer_setup(true, false, world, &[]);
    ss
}

/// 游標移到平面上的位置，回傳吸附後的點。
fn hover(ss: &mut SketchSession, ents: &[SketchEntity], p: [f64; 2]) -> [f64; 2] {
    let orig = Vec3::new(p[0] as f32, p[1] as f32, 100.0);
    ss.update_hover(orig, Vec3::NEG_Z, DMat4::IDENTITY, ents, PX, false, &[]);
    ss.hover_snap.as_ref().expect("要有落點").local
}

fn near(p: [f64; 2], q: [f64; 2]) -> bool {
    dist2(p, q) < 1e-4
}

fn line(a: [f64; 2], b: [f64; 2]) -> SketchEntity {
    SketchEntity::Line { id: "e".into(), a, b }
}

#[test]
fn drawing_near_an_axis_goes_straight_and_industrial_mode_does_not() {
    let mut ss = session(SketchTool::Polyline, DMat4::IDENTITY);
    ss.draft_pts.push([0.0, 0.0]);
    let p = hover(&mut ss, &[], [43.7, 1.1]);
    assert!(near(p, [43.7, 0.0]), "{p:?}");
    let (mut lines, mut dims) = (Vec::new(), Vec::new());
    ss.preview_infer(p, &|p| Vec3::new(p[0] as f32, p[1] as f32, 0.0), &mut lines, &mut dims, &I18n::with_external_dir("zh-TW", None));
    assert!(!lines.is_empty() && dims[0].text == "沿紅軸（X）", "{:?}", dims.first().map(|d| &d.text));
    ss.infer_setup(false, false, DMat4::IDENTITY, &[]);
    assert!(near(hover(&mut ss, &[], [43.7, 1.1]), [43.7, 1.1]), "工業模式維持原樣");
}

#[test]
fn a_touched_corner_lines_up_the_next_point() {
    let ents = [line([35.0, 0.0], [55.0, 8.0])];
    let mut ss = session(SketchTool::Polyline, DMat4::IDENTITY);
    ss.draft_pts.push([0.0, 24.0]);
    // 先碰一下角點，再移到它正上方、和前一點等高的地方
    assert!(near(hover(&mut ss, &ents, [35.2, 0.2]), [35.0, 0.0]));
    assert!(near(hover(&mut ss, &ents, [35.9, 24.8]), [35.0, 24.0]));
}

#[test]
fn a_locked_direction_follows_the_cursor_anywhere_for_one_segment() {
    let mut ss = session(SketchTool::Polyline, DMat4::IDENTITY);
    assert_eq!(ss.lockable(), [DirLock::Axis(0), DirLock::Axis(1)], "地面上沒有藍軸");
    assert!(!ss.toggle_lock(DirLock::Axis(2)));
    ss.draft_pts.push([0.0, 0.0]);
    assert!(ss.toggle_lock(DirLock::Axis(1)));
    assert!(near(hover(&mut ss, &[], [63.0, 34.0]), [0.0, 34.0]));
    // 沿鎖定方向碰到斜線時停在線上
    let slope = [line([-20.0, 20.0], [20.0, 60.0])];
    assert!(near(hover(&mut ss, &slope, [0.8, 40.9]), [0.0, 40.0]));
    ss.infer_placed([0.0, 40.0]);
    assert_eq!(ss.dir_lock(), None, "放下一點就放開");
}

#[test]
fn shift_holds_the_current_line_and_touched_edges_give_parallels() {
    let ents = [line([0.0, 50.0], [40.0, 80.0])];
    let mut ss = session(SketchTool::Polyline, DMat4::IDENTITY);
    ss.draft_pts.push([0.0, 0.0]);
    assert!(!ss.cycle_lock(), "還沒碰過線");
    hover(&mut ss, &ents, [12.3, 59.0]);
    assert!(ss.cycle_lock() && ss.dir_lock() == Some(DirLock::Parallel));
    let p = hover(&mut ss, &ents, [44.0, 30.0]);
    assert!((p[1] / p[0] - 0.75).abs() < 1e-6, "和碰過的線平行：{p:?}");
    assert!(ss.cycle_lock() && ss.dir_lock() == Some(DirLock::Perpendicular));
    assert!(ss.cycle_lock() && ss.dir_lock().is_none());
    hover(&mut ss, &[], [43.0, 0.9]);
    ss.infer_setup(true, true, DMat4::IDENTITY, &[]);
    assert!(near(hover(&mut ss, &[], [64.0, 33.0]), [64.0, 0.0]));
    ss.infer_setup(true, false, DMat4::IDENTITY, &[]);
    assert!(near(hover(&mut ss, &[], [64.0, 33.0]), [64.0, 33.0]), "放開 Shift 就自由了");
}

#[test]
fn guide_lines_on_the_plane_snap_in_both_modes() {
    let guides = [([0.0, 20.0, 0.0], [1.0, 0.0, 0.0]), ([33.0, 0.0, 0.0], [0.0, 1.0, 0.0]), ([5.0, 5.0, 0.0], [0.0, 0.0, 1.0])];
    for on in [true, false] {
        let mut ss = session(SketchTool::Rect, DMat4::IDENTITY);
        ss.infer_setup(on, false, DMat4::IDENTITY, &guides);
        assert!(near(hover(&mut ss, &[], [33.6, 20.7]), [33.0, 20.0]), "交點，on={on}");
        assert!(near(hover(&mut ss, &[], [64.0, 20.7]), [64.0, 20.0]), "線上，on={on}");
        assert!(near(hover(&mut ss, &[], [64.0, 36.0]), [64.0, 36.0]), "遠離時不受影響，on={on}");
    }
}

#[test]
fn a_wall_sketch_offers_the_blue_axis() {
    // 直立的平面：草圖的縱向就是世界的 Z
    let world = DMat4::from_rotation_x(std::f64::consts::FRAC_PI_2);
    let ss = session(SketchTool::Polyline, world);
    assert_eq!(ss.lockable(), [DirLock::Axis(0), DirLock::Axis(2)]);
    // 斜的平面只剩一條軸，另一條用草圖自己的方向
    let ss = session(SketchTool::Polyline, DMat4::from_rotation_x(0.5));
    assert_eq!(ss.lockable(), [DirLock::Axis(0)]);
    assert!(ss.infer.axes.contains(&([0.0, 1.0], InferKind::Plane)), "{:?}", ss.infer.axes);
}
