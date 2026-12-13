//! 左側圖示欄與右側屬性面板（V0.24 階段 4，設計稿 ⑤）。
//!
//! 左側圖示欄是場景／零件庫／共用孔／螺紋孔四個入口，開關的是原本
//! 的視窗（場景＝物件樹與爆炸圖視窗、三個庫＝階段 3 的共用管理面板），
//! 行為與工具列「物件樹」下拉選單完全相同（共用 `run_act`），下拉
//! 選單保留並存。
//!
//! 右側屬性面板只在 3D 點選到一顆螺紋孔時出現：規格、同規格使用數、
//! 換規格範圍（只改這顆／全部 N 顆）與規格庫連結。換規格沿用既有
//! 指令：只改這顆是 `SetHoleSpec`，全部是 `ReplaceHoleSpec`（整個
//! 檔案，含零件庫模板），與螺紋孔規格視窗的單顆改規格、「全部改為」
//! 完全同一條路徑。零件庫、共用孔、螺紋孔的資料與指令仍各自獨立，
//! 這裡只共用版面位置。

use crate::App;
use crate::chrome::{Act, NAVBAR_TOP_OFFSET, floating_frame};
use crate::holes::{collect_hole_uses, trim_num};
use doc::HoleSpec;
use eframe::egui::{
    self, Align2, Color32, Context, CornerRadius, FontId, Frame, Id, Margin, Order,
    PopupCloseBehavior, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2,
};
use glam::DVec3;
use session::{Command, HoleSpecScope};
use ui_kit::LIGHT_CAD;

/// 右側屬性面板寬度（設計稿 320px）。
const PROPS_WIDTH: f32 = 320.0;
/// 屬性面板與右側視角列的間距（視角列寬 56）。
const PROPS_RIGHT_GAP: f32 = 66.0;
/// 同規格提示框的橘色（與 3D 標示同色）。
pub(crate) const HOLE_ORANGE: Color32 = Color32::from_rgb(0xE8, 0x7A, 0x1E);
const ORANGE_BG: Color32 = Color32::from_rgb(0xFD, 0xF1, 0xE6);

/// 屬性面板的換規格範圍與規格搜尋（換一顆孔就重設成「只改這顆」）。
#[derive(Default)]
pub(crate) struct HolePropsState {
    /// 目前面板對應的孔（`hole_id`），換孔時重設範圍與搜尋。
    for_hole: Option<String>,
    pub(crate) scope_all: bool,
    search: String,
}

/// 依宿主分組計數：「底板 4・夾爪 2」，照場景順序。
pub(crate) fn group_by_host(names: impl IntoIterator<Item = String>) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for name in names {
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, c)) => *c += 1,
            None => out.push((name, 1)),
        }
    }
    out
}

impl App {
    /// 左側圖示欄：四個入口開關各自的視窗，停用條件與工具列相同。
    pub(crate) fn side_rail_ui(&mut self, ctx: &Context, stage: Rect) {
        if self.chrome.capturing() {
            return;
        }
        let icons = self.chrome.icons(ctx);
        let editing_part = self.session.part_editing().is_some();
        let editing_shared = self.session.shared_hole_editing().is_some();
        let items = [
            (
                "select",
                "rail.scene",
                "rail.scene_tip",
                Act::Exploded,
                self.show_exploded,
                true,
            ),
            (
                "box",
                "rail.parts",
                "tool.parts_library.tip",
                Act::PartsLibrary,
                self.parts.open,
                !editing_part && !editing_shared,
            ),
            (
                "face-circle",
                "rail.shared",
                "tool.shared_holes.tip",
                Act::SharedHoles,
                self.shared.open,
                !editing_shared,
            ),
            (
                "thread",
                "rail.holes",
                "tool.thread_holes.tip",
                Act::ThreadHoles,
                self.holes.open,
                !editing_shared,
            ),
        ];
        let mut run = None;
        egui::Area::new(Id::unique("side_rail"))
            .order(Order::Middle)
            .fixed_pos(pos2(stage.left() + 10.0, stage.top() + NAVBAR_TOP_OFFSET))
            .show(ctx, |ui| {
                floating_frame().show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (icon, label, tip, act, active, enabled) in items {
                        let sense = if enabled {
                            Sense::click()
                        } else {
                            Sense::hover()
                        };
                        let (rect, resp) = ui.allocate_exact_size(vec2(52.0, 50.0), sense);
                        if enabled && (active || resp.hovered()) {
                            let (fill, stroke) = if active {
                                (ui_kit::icons::ACTIVE_FILL, ui_kit::icons::ACTIVE_STROKE)
                            } else {
                                (
                                    Color32::from_rgb(232, 240, 250),
                                    Color32::from_rgb(190, 208, 230),
                                )
                            };
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(6),
                                fill,
                                Stroke::new(1.0, stroke),
                                StrokeKind::Inside,
                            );
                        }
                        let alpha = if enabled { 1.0 } else { 0.38 };
                        icons.paint(
                            ui,
                            Rect::from_center_size(
                                pos2(rect.center().x, rect.top() + 18.0),
                                vec2(24.0, 24.0),
                            ),
                            icon,
                            alpha,
                        );
                        ui.painter().text(
                            pos2(rect.center().x, rect.bottom() - 9.0),
                            Align2::CENTER_CENTER,
                            self.tr(label),
                            FontId::proportional(11.0),
                            LIGHT_CAD.text.gamma_multiply(alpha),
                        );
                        let name = self.tr(label).to_owned();
                        resp.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::Button,
                                enabled,
                                active,
                                name.clone(),
                            )
                        });
                        let resp = resp.on_hover_text(self.tr(tip));
                        if resp.clicked() {
                            run = Some((act, resp.rect));
                        }
                    }
                });
            });
        if let Some((act, rect)) = run {
            self.run_act(act, rect, ctx);
        }
    }

    /// 右側屬性面板：只在 3D 點選到螺紋孔時顯示。
    pub(crate) fn hole_props_ui(&mut self, ctx: &Context, stage: Rect) {
        if self.chrome.capturing() {
            return;
        }
        let Some(picked) = self.picked_hole.clone() else {
            self.hole_props.for_hole = None;
            return;
        };
        let Some((feature, index)) = self.picked_hole_feature() else {
            return;
        };
        let Some(spec) = self
            .session
            .doc
            .hole_specs
            .iter()
            .find(|s| s.id == feature.spec_id)
            .cloned()
        else {
            return;
        };
        if self.hole_props.for_hole.as_deref() != Some(picked.hole_id.as_str()) {
            self.hole_props = HolePropsState {
                for_hole: Some(picked.hole_id.clone()),
                ..Default::default()
            };
        }
        let host = self.hole_host_name(&picked.target).unwrap_or_default();
        let uses = collect_hole_uses(
            &self.session.doc.nodes,
            &self.session.doc.part_library.parts,
            &spec,
        );
        let scene_count = uses.iter().filter(|u| u.template_part.is_none()).count();
        let template_count = uses.len() - scene_count;
        let groups = group_by_host(
            uses.iter()
                .filter(|u| u.template_part.is_none())
                .map(|u| u.host_name.clone()),
        );
        let world_pos = self
            .display_world(&picked.top_id, &picked.solid_id)
            .map(|w| w.transform_point3(DVec3::from_array(feature.position)));
        let depth = feature.effective_depth(&spec);

        let mut pick_spec: Option<String> = None;
        let mut add_spec = false;
        let mut open_holes = false;
        let mut open_shared = false;
        let mut open_parts = false;
        // 右上角是視角方塊，面板從視角列同高度開始、在視角列左邊；
        // 底部留給右下吸附欄位
        let top = stage.top() + NAVBAR_TOP_OFFSET;
        let max_h = (stage.bottom() - top - 90.0).max(120.0);
        egui::Area::new(Id::unique("hole_props_panel"))
            .order(Order::Middle)
            .fixed_pos(pos2(stage.right() - PROPS_RIGHT_GAP - PROPS_WIDTH, top))
            .show(ctx, |ui| {
                floating_frame()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(PROPS_WIDTH - 24.0);
                        egui::ScrollArea::vertical()
                            .max_height(max_h)
                            .show(ui, |ui| {
                                // 標頭：類型標籤、孔序號、宿主
                                Frame::NONE
                                    .fill(LIGHT_CAD.accent_bg)
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(self.tr("panel.props.thread_hole"))
                                                .size(11.0)
                                                .color(LIGHT_CAD.accent),
                                        );
                                    });
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(self.tr_args(
                                        "panel.holes.hole_row",
                                        &[("n", &(index + 1).to_string())],
                                    ))
                                    .size(18.0)
                                    .strong()
                                    .color(LIGHT_CAD.text),
                                );
                                ui.label(
                                    RichText::new(
                                        self.tr_args("panel.props.on_host", &[("host", &host)]),
                                    )
                                    .size(12.0)
                                    .color(LIGHT_CAD.muted),
                                );
                                ui.add_space(10.0);

                                // 規格下拉：搜尋、每條規格的摘要與使用數、新增
                                let spec_label = ui.label(
                                    RichText::new(self.tr("panel.holes.select_spec"))
                                        .size(12.0)
                                        .color(LIGHT_CAD.muted),
                                );
                                let combo = egui::ComboBox::from_id_salt("hole_props_spec")
                                    .selected_text(spec.name.as_str())
                                    .width(PROPS_WIDTH - 24.0)
                                    .height(320.0)
                                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                                    .show_ui(ui, |ui| {
                                        ui.set_min_width(PROPS_WIDTH - 40.0);
                                        let hint = self.tr("panel.props.search_spec").to_owned();
                                        let specs = &self.session.doc.hole_specs;
                                        if specs.len() >= crate::library_panel::SEARCH_MIN_ROWS {
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.hole_props.search,
                                                )
                                                .hint_text(hint)
                                                .desired_width(f32::INFINITY),
                                            );
                                        }
                                        let query = self.hole_props.search.trim().to_lowercase();
                                        for s in specs.iter().filter(|s| {
                                            query.is_empty()
                                                || s.name.to_lowercase().contains(&query)
                                        }) {
                                            let current = s.id == spec.id;
                                            let count = self.session.doc.hole_spec_ref_count(&s.id);
                                            let summary = short_spec_summary(s);
                                            let text = format!(
                                                "{}  {}  ·  {}{}",
                                                s.name,
                                                summary,
                                                self.tr_args(
                                                    "panel.props.count",
                                                    &[("count", &count.to_string())]
                                                ),
                                                if current { "  ✓" } else { "" },
                                            );
                                            if ui.selectable_label(current, text).clicked() {
                                                if !current {
                                                    pick_spec = Some(s.id.clone());
                                                }
                                                ui.close();
                                            }
                                        }
                                        ui.separator();
                                        if ui.button(self.tr("panel.props.add_spec")).clicked() {
                                            add_spec = true;
                                            ui.close();
                                        }
                                    });
                                let _ = combo.response.labelled_by(spec_label.id);
                                ui.add_space(8.0);

                                // 這顆孔的摘要：底孔、深度、牙型、位置
                                Frame::NONE
                                    .fill(Color32::from_rgb(241, 245, 249))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        let depth_text = match depth {
                                            None => self.tr("panel.props.through").to_owned(),
                                            Some(d) => self.tr_args(
                                                "panel.props.blind",
                                                &[("depth", &trim_num(d))],
                                            ),
                                        };
                                        let thread_text = if spec.thread_profile().is_some() {
                                            self.tr("panel.props.thread_modeled")
                                        } else {
                                            self.tr("panel.holes.detail_tap_only")
                                        };
                                        let bore = self.tr_args(
                                            "panel.props.bore",
                                            &[("diameter", &trim_num(spec.diameter))],
                                        );
                                        ui.label(
                                            RichText::new(self.tr_args(
                                                "panel.props.summary",
                                                &[
                                                    ("bore", &bore),
                                                    ("depth", &depth_text),
                                                    ("thread", thread_text),
                                                ],
                                            ))
                                            .size(12.0)
                                            .color(LIGHT_CAD.text),
                                        );
                                        if let Some(p) = world_pos {
                                            ui.label(
                                                RichText::new(self.tr_args(
                                                    "panel.props.position",
                                                    &[
                                                        ("x", &format!("{:.1}", p.x)),
                                                        ("y", &format!("{:.1}", p.y)),
                                                        ("z", &format!("{:.1}", p.z)),
                                                    ],
                                                ))
                                                .size(12.0)
                                                .color(LIGHT_CAD.muted),
                                            );
                                        }
                                    });
                                ui.add_space(8.0);

                                // 同規格使用數與換規格範圍
                                Frame::NONE
                                    .fill(ORANGE_BG)
                                    .stroke(Stroke::new(1.0, HOLE_ORANGE.gamma_multiply(0.6)))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        let breakdown = groups
                                            .iter()
                                            .map(|(n, c)| format!("{n} {c}"))
                                            .collect::<Vec<_>>()
                                            .join(self.tr("panel.props.host_sep"));
                                        ui.label(
                                            RichText::new(self.tr_args(
                                                "panel.props.uses",
                                                &[
                                                    ("count", &scene_count.to_string()),
                                                    ("hosts", &breakdown),
                                                ],
                                            ))
                                            .size(12.0)
                                            .color(LIGHT_CAD.text),
                                        );
                                        if scene_count + template_count >= 2 {
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                let one =
                                                    self.tr("panel.props.scope_one").to_owned();
                                                let all = self.tr_args(
                                                    "panel.props.scope_all",
                                                    &[("count", &scene_count.to_string())],
                                                );
                                                if ui
                                                    .selectable_label(
                                                        !self.hole_props.scope_all,
                                                        one,
                                                    )
                                                    .clicked()
                                                {
                                                    self.hole_props.scope_all = false;
                                                }
                                                if ui
                                                    .selectable_label(
                                                        self.hole_props.scope_all,
                                                        all,
                                                    )
                                                    .clicked()
                                                {
                                                    self.hole_props.scope_all = true;
                                                }
                                            });
                                            let hint = if self.hole_props.scope_all
                                                && template_count > 0
                                            {
                                                self.tr_args(
                                                    "panel.props.scope_templates",
                                                    &[("count", &template_count.to_string())],
                                                )
                                            } else {
                                                self.tr("panel.props.scope_hint").to_owned()
                                            };
                                            ui.label(
                                                RichText::new(hint)
                                                    .size(11.0)
                                                    .color(LIGHT_CAD.muted),
                                            );
                                        }
                                    });
                                ui.add_space(8.0);

                                // 規格庫連結（開原本的管理視窗）
                                if ui.link(self.tr("panel.props.manage_specs")).clicked() {
                                    open_holes = true;
                                }
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(self.tr("panel.props.goto"))
                                            .size(12.0)
                                            .color(LIGHT_CAD.muted),
                                    );
                                    if ui.link(self.tr("rail.shared")).clicked() {
                                        open_shared = true;
                                    }
                                    if ui.link(self.tr("rail.parts")).clicked() {
                                        open_parts = true;
                                    }
                                });
                            });
                    });
            });

        if let Some(to) = pick_spec {
            self.change_picked_hole_spec(&picked, &spec.id, to);
        }
        if add_spec {
            self.open_add_hole_spec_dialog();
        }
        if open_holes {
            self.holes.open = true;
        }
        if open_shared && self.session.shared_hole_editing().is_none() {
            self.shared.open = true;
        }
        if open_parts
            && self.session.part_editing().is_none()
            && self.session.shared_hole_editing().is_none()
        {
            self.parts.open = true;
        }
    }
}

impl App {
    /// 屬性面板換規格：只改這顆走 `SetHoleSpec`（與螺紋孔視窗的
    /// 單顆改規格同一指令），全部走 `ReplaceHoleSpec` 全檔案範圍
    /// （與「全部改為」同一指令）。都是單筆 Undo。
    pub(crate) fn change_picked_hole_spec(
        &mut self,
        picked: &crate::hole_pick::PickedHole,
        from: &str,
        to: String,
    ) {
        if self.hole_props.scope_all {
            self.exec(Command::ReplaceHoleSpec {
                from_spec_id: from.to_owned(),
                to_spec_id: to,
                scope: HoleSpecScope::All,
            });
        } else {
            self.exec(Command::SetHoleSpec {
                target: picked.target.clone(),
                hole_id: picked.hole_id.clone(),
                spec_id: to,
            });
        }
    }
}

/// 規格下拉每列的簡短摘要：「Ø5.0 · P1.0」（底孔徑、螺距）。
fn short_spec_summary(spec: &HoleSpec) -> String {
    let mut s = format!("Ø{}", one_decimal(spec.diameter));
    if let Some(p) = spec.pitch {
        s.push_str(&format!(" · P{}", one_decimal(p)));
    }
    s
}

/// 至少一位小數：5 → "5.0"、1.25 → "1.25"。
fn one_decimal(v: f64) -> String {
    let t = trim_num(v);
    if t.contains('.') { t } else { format!("{t}.0") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_grouped_in_scene_order() {
        let g = group_by_host(["底板", "夾爪", "底板", "底板", "夾爪", "底板"].map(String::from));
        assert_eq!(g, vec![("底板".to_owned(), 4), ("夾爪".to_owned(), 2)]);
    }

    #[test]
    fn spec_summary_shows_bore_and_pitch() {
        let mut spec = HoleSpec {
            id: "s".into(),
            name: "M6".into(),
            diameter: 5.0,
            thread: None,
            pitch: Some(1.0),
            depth: None,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        };
        assert_eq!(short_spec_summary(&spec), "Ø5.0 · P1.0");
        spec.pitch = Some(1.25);
        assert_eq!(short_spec_summary(&spec), "Ø5.0 · P1.25");
        spec.pitch = None;
        assert_eq!(short_spec_summary(&spec), "Ø5.0");
    }
}
