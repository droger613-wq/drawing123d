//! 實體邊浮動列：選到邊／頂點時的微調、圓角、倒角等入口。

use super::context_bar::{bar_metrics, est_tile_width};
use super::widgets::TITLE;
use crate::chrome::{floating_frame, group_separator, Act};
use crate::{App, SubSelection};
use egui::{vec2, Align2, Context, Id, Margin, Order, Rect, RichText, Ui};
use glam::Vec3;
use ui_kit::icons::{tool_tile, Icons, Tile};

impl App {
    // 邊／頂點子選取時的浮動列；與情境列互斥顯示，
    // 網格體不進這裡（三角邊不是 B-rep 邊，見 is_mesh_node）。
    pub(super) fn edge_bar_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let (anchor, tag, has_edges) = match &self.sub_sel {
            Some(SubSelection::Edges { edges, points, .. }) => (
                points
                    .last()
                    .map(|p| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)),
                self.i18n.t_args(
                    "panel.sel.edge_count",
                    &[("count", &edges.len().to_string())],
                ),
                !edges.is_empty(),
            ),
            Some(SubSelection::Vertex { point, .. }) => (
                Some(*point),
                self.i18n.t_args(
                    "panel.sel.point",
                    &[
                        ("x", &format!("{:.2}", point.x)),
                        ("y", &format!("{:.2}", point.y)),
                        ("z", &format!("{:.2}", point.z)),
                    ],
                ),
                false,
            ),
            _ => return,
        };
        let Some(screen) = anchor.and_then(|a| {
            self.camera
                .world_to_screen(a, stage.width(), stage.height())
        }) else {
            return;
        };
        let m = bar_metrics(stage.width());
        let sep_h = m.tile_icon + m.font_size + 10.0;
        // 標籤＋7 顆 tile＋2 分隔線估總寬，窄寬同樣縮 tile＋換行
        let avail = (stage.width() - 20.0).max(200.0);
        let total = est_tile_width(&tag, 0.0, 11.0) + 16.0 + 7.0 * (m.tile_min_width + 14.0);
        let wrap = total > avail;
        let mut fired = None;
        egui::Area::new(Id::unique("edge_bar"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(stage.min + vec2(screen[0], screen[1] - 22.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                floating_frame()
                    .inner_margin(Margin::symmetric(4, 3))
                    .show(ui, |ui| {
                        if wrap {
                            ui.set_max_width(avail);
                        }
                        let mut draw = |ui: &mut Ui| {
                            ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                            ui.label(RichText::new(&tag).size(11.0).strong().color(TITLE));
                            group_separator(ui, sep_h);
                            for (icon, label, tip, act) in [
                                (
                                    "edgetweak",
                                    "tool.ctx_edgetweak.label",
                                    "tool.ctx_edgetweak.tip",
                                    Act::EdgeTweak,
                                ),
                                (
                                    "fillet",
                                    "tool.ctx_fillet.label",
                                    "tool.ctx_fillet.tip",
                                    Act::Fillet,
                                ),
                                (
                                    "chamfer",
                                    "tool.ctx_chamfer.label",
                                    "tool.ctx_chamfer.tip",
                                    Act::Chamfer,
                                ),
                            ] {
                                // 端點選取只能微調拉伸；圓角／倒角需要選邊
                                let enabled = has_edges || act == Act::EdgeTweak;
                                let tile = Tile {
                                    icon,
                                    label: self.i18n.t(label),
                                    caret: false,
                                    active: false,
                                    enabled,
                                    icon_size: m.tile_icon,
                                    min_width: m.tile_min_width + 4.0,
                                    font_size: m.font_size,
                                };
                                let r = tool_tile(ui, icons, tile).on_hover_text(self.i18n.t(tip));
                                if r.clicked() {
                                    fired = Some((act, r.rect));
                                }
                            }
                            // 邊／端點浮動列取代下方情境列期間，常用物體操作
                            // 也要在這裡找得到，不必先 Esc 取消邊選取
                            group_separator(ui, sep_h);
                            for (icon, label, tip, act) in [
                                (
                                    "move",
                                    "tool.ctx_move.label",
                                    "tool.ctx_move.tip",
                                    Act::ToggleGizmo,
                                ),
                                (
                                    "visibility",
                                    "tool.ctx_hide.label",
                                    "tool.ctx_hide.tip",
                                    Act::Hide,
                                ),
                                (
                                    "copy",
                                    "tool.ctx_copy.label",
                                    "tool.ctx_copy.tip",
                                    Act::Duplicate,
                                ),
                                (
                                    "delete",
                                    "tool.ctx_delete.label",
                                    "tool.ctx_delete_body.tip",
                                    Act::Delete,
                                ),
                            ] {
                                let tile = Tile {
                                    icon,
                                    label: self.i18n.t(label),
                                    caret: false,
                                    active: false,
                                    enabled: true,
                                    icon_size: m.tile_icon,
                                    min_width: m.tile_min_width + 4.0,
                                    font_size: m.font_size,
                                };
                                let r = tool_tile(ui, icons, tile).on_hover_text(self.i18n.t(tip));
                                if r.clicked() {
                                    fired = Some((act, r.rect));
                                }
                            }
                        };
                        if wrap {
                            ui.horizontal_wrapped(&mut draw);
                        } else {
                            ui.horizontal(&mut draw);
                        }
                    });
            });
        if let Some((act, rect)) = fired {
            self.run_act(act, rect, ctx);
        }
    }
}
