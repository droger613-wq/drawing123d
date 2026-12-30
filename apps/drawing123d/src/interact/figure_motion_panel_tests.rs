use super::*;
use egui_kittest::Harness;

#[test]
fn a_playing_time_is_not_taken_as_a_drag() {
    // 秒數不是整齊的兩位小數，長度也不是
    let state = (0.123_456_f64, 1.033_333_f64, false);
    let mut h = Harness::builder()
        .with_accessibility_check(false)
        .build_ui_state(|ui, (at, secs, moved): &mut (f64, f64, bool)| *moved |= time_slider(ui, at, *secs), state);
    h.run();
    assert_eq!(*h.state(), state);
    h.state_mut().0 = 1.033;
    h.run();
    assert!(!h.state().2 && h.state().0 == 1.033);

    // 真的點在拉桿上就跳過去
    let bar = h.ctx.content_rect().left_top() + vec2(60.0, 18.0);
    h.drag_at(bar);
    h.run();
    h.drop_at(bar);
    h.run();
    assert!(h.state().2 && h.state().0 < 1.0, "{:?}", h.state());
}
