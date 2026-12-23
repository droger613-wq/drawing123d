//! 可拖曳搬位置的下方面板：抓住標題列拖動，連按兩下回到原位。
//! 只記相對原位的位移，視窗改變大小時仍跟著舞台走；關閉再開保留，重啟程式回到原位。

use egui::{pos2, vec2, Context, CursorIcon, Id, Pos2, Rect, Sense, Ui, Vec2};
use ui_kit::LIGHT_CAD;

#[derive(Clone, Copy, Default)]
struct Moved {
    offset: Vec2,
    /// 這次拖曳開始時的位移。
    start: Vec2,
}

/// 面板底邊中點目前該放的位置；`home` 是沒搬過時的位置。
pub(crate) fn moved_pos(ctx: &Context, id: Id, home: Pos2) -> Pos2 {
    home + ctx.data(|d| d.get_temp::<Moved>(id)).unwrap_or_default().offset
}

/// 標題列最左邊的六個小點，提示這裡可以抓。
pub(crate) fn drag_grip(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 24.0), Sense::hover());
    for x in [-2.5, 2.5] {
        for y in [-5.0, 0.0, 5.0] {
            ui.painter().circle_filled(rect.center() + vec2(x, y), 1.3, LIGHT_CAD.muted);
        }
    }
}

/// 讓面板上緣到標題列底部整條都能拖。要在面板內容畫完後呼叫，才會蓋在標題文字上面。
/// `panel` 是面板實際畫出的範圍（已被限制在舞台內）。
pub(crate) fn drag_header(ui: &Ui, id: Id, home: Pos2, panel: Rect, header_bottom: f32, tip: &str) {
    let area = Rect::from_min_max(panel.min, pos2(panel.right(), header_bottom));
    let resp = ui
        .interact(area, id.with("drag_header"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Grab);
    let ctx = ui.ctx();
    if resp.double_clicked() {
        ctx.data_mut(|d| d.remove::<Moved>(id));
        ctx.request_repaint();
        return;
    }
    if let Some(delta) = resp.total_drag_delta() {
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        let mut moved = ctx.data(|d| d.get_temp::<Moved>(id)).unwrap_or_default();
        if resp.drag_started() {
            // 從實際位置起算：上次拖出舞台外的部分不算，才不會抓了卻沒動
            moved.start = panel.center_bottom() - home;
        }
        moved.offset = moved.start + delta;
        ctx.data_mut(|d| d.insert_temp(id, moved));
        ctx.request_repaint();
    } else {
        resp.on_hover_text(tip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;

    const SIZE: Vec2 = vec2(800.0, 600.0);

    fn id() -> Id {
        Id::new("movable_test")
    }

    fn harness() -> Harness<'static> {
        let mut h = Harness::builder().with_size(SIZE).with_step_dt(0.02).build_ui(|ui| {
            let ctx = ui.ctx().clone();
            let stage = ui.max_rect();
            let home = pos2(stage.center().x, stage.bottom() - 14.0);
            egui::Area::new(id())
                .pivot(egui::Align2::CENTER_BOTTOM)
                .fixed_pos(moved_pos(&ctx, id(), home))
                .constrain_to(stage)
                .show(&ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(300.0, 200.0), Sense::hover());
                    drag_header(ui, id(), home, rect, rect.top() + 24.0, "tip");
                });
        });
        h.run_steps(3);
        h
    }

    fn rect(h: &Harness<'static>) -> Rect {
        h.ctx.memory(|m| m.area_rect(id())).expect("面板應已畫出")
    }

    fn drag(h: &mut Harness<'static>, from: Pos2, by: Vec2) {
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for part in [0.5, 1.0] {
            h.hover_at(from + by * part);
            h.run_steps(1);
        }
        h.drop_at(from + by);
        h.run_steps(3);
    }

    fn header(r: Rect) -> Pos2 {
        r.min + vec2(40.0, 12.0)
    }

    #[test]
    fn header_moves_the_panel_and_body_does_not() {
        let mut h = harness();
        let before = rect(&h);
        drag(&mut h, before.center(), vec2(-90.0, -60.0));
        assert_eq!(rect(&h), before, "只有標題列能拖");
        drag(&mut h, header(before), vec2(-90.0, -60.0));
        let moved = rect(&h).min - before.min;
        assert!((moved - vec2(-90.0, -60.0)).length() < 1.5, "{moved:?}");
    }

    #[test]
    fn stays_on_stage_and_can_be_grabbed_again() {
        let mut h = harness();
        let from = header(rect(&h));
        drag(&mut h, from, vec2(-2000.0, -2000.0));
        let corner = rect(&h);
        assert!(corner.left() >= 0.0 && corner.top() >= 0.0, "{corner:?}");
        // 拖過頭之後再拉回來要立刻跟著動
        drag(&mut h, header(corner), vec2(50.0, 40.0));
        let moved = rect(&h).min - corner.min;
        assert!((moved - vec2(50.0, 40.0)).length() < 1.5, "{moved:?}");
    }

    #[test]
    fn double_click_returns_home() {
        let mut h = harness();
        let home = rect(&h);
        drag(&mut h, header(home), vec2(-90.0, -60.0));
        let at = header(rect(&h));
        for _ in 0..2 {
            h.hover_at(at);
            h.drag_at(at);
            h.run_steps(1);
            h.drop_at(at);
            h.run_steps(1);
        }
        h.run_steps(3);
        assert_eq!(rect(&h), home);
    }
}
