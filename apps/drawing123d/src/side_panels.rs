//! 螺紋孔屬性浮動面板（V0.24 階段 4，設計稿 ⑤）。0.24.1 起左側圖示欄由左右停靠面板取代（見 dock.rs）。
//!
//! 這個面板只在 3D 點選到一顆螺紋孔時出現：規格、同規格使用數、
//! 換規格範圍（只改這顆／全部 N 顆）與規格庫連結。換規格沿用既有
//! 指令：只改這顆是 `SetHoleSpec`，全部是 `ReplaceHoleSpec`（整個
//! 檔案，含零件庫模板），與螺紋孔規格視窗的單顆改規格、「全部改為」
//! 完全同一條路徑。零件庫、共用孔、螺紋孔的資料與指令仍各自獨立，
//! 這裡只共用版面位置。

use doc::Doc;
use i18n::I18n;
use crate::chrome::{NAVBAR_TOP_OFFSET, floating_frame};
use crate::holes::collect_hole_uses;
use doc::HoleSpec;
use eframe::egui::{
    self, Color32, Context, CornerRadius, Frame, Id, Margin, Order,
    PopupCloseBehavior, Rect, RichText, Stroke, pos2,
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


/// 孔屬性面板唯讀 core：文件、語系、單位，加上 adapter 先蒸餾好的
/// 點選孔、孔特徵、宿主名、顯示世界矩陣與編輯中旗標。面板不碰
/// chrome／holes／shared／parts 等其他領域狀態，開窗走出口。
pub(crate) struct HolePropsCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    pub(crate) unit: geom::LengthUnit,
    pub(crate) capturing: bool,
    pub(crate) picked: Option<crate::hole_pick::PickedHole>,
    pub(crate) feature: Option<(doc::HoleFeature, usize)>,
    pub(crate) host: Option<String>,
    pub(crate) world: Option<glam::DMat4>,
    pub(crate) shared_editing: bool,
    pub(crate) part_editing: bool,
}

/// 孔屬性面板出口：換規格指令與開各管理視窗由 adapter 依序執行，
/// 單筆 Undo 與開窗守衛（編輯中不開）不變。
pub(crate) enum HolePropsExit {
    Exec(Command),
    OpenAddHoleSpec,
    OpenHoles,
    OpenShared,
    OpenParts,
}

pub(crate) struct HolePropsCtx<'a> {
    pub(crate) state: &'a mut HolePropsState,
    pub(crate) core: HolePropsCore<'a>,
    pub(crate) exits: &'a mut Vec<HolePropsExit>,
}

impl<'a> HolePropsCtx<'a> {
    fn doc(&self) -> &'a Doc {
        self.core.doc
    }
    fn tr(&self, key: &'a str) -> &'a str {
        self.core.i18n.t(key)
    }
    fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }
    fn unit(&self) -> geom::LengthUnit {
        self.core.unit
    }
    fn exec(&mut self, cmd: Command) {
        self.exits.push(HolePropsExit::Exec(cmd));
    }
}

// 為什麼 core 蒸餾：宿主名與顯示世界矩陣要查 anim/組裝，adapter
// 先算好放進 core，面板只畫與收集旗標，換規格指令走出口。
impl<'a> HolePropsCtx<'a> {
    /// 右側屬性面板：只在 3D 點選到螺紋孔時顯示。
    pub(crate) fn hole_props_ui(&mut self, ctx: &Context, stage: Rect) {
        if self.core.capturing {
            return;
        }
        let Some(picked) = self.core.picked.clone() else {
            self.state.for_hole = None;
            return;
        };
        let Some((feature, index)) = self.core.feature.clone() else {
            return;
        };
        let Some(spec) = self.doc()
            .hole_specs
            .iter()
            .find(|s| s.id == feature.spec_id)
            .cloned()
        else {
            return;
        };
        let (host, groups, scene_count, template_count, world_pos, depth) =
            self.hole_props_prepare(&picked.hole_id, &feature, &spec);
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
                                self.hole_props_header(ui, index, &host);
                                self.hole_props_spec_combo(ui, &spec, &mut pick_spec, &mut add_spec);
                                self.hole_props_summary(ui, &spec, depth, world_pos);
                                self.hole_props_uses(ui, &groups, scene_count, template_count);
                                self.hole_props_links(ui, &mut open_holes, &mut open_shared, &mut open_parts);
                            });
                    });
            });

        if let Some(to) = pick_spec {
            self.change_picked_hole_spec(&picked, &spec.id, to);
        }
        if add_spec {
            self.exits.push(HolePropsExit::OpenAddHoleSpec);
        }
        if open_holes {
            self.exits.push(HolePropsExit::OpenHoles);
        }
        if open_shared && !self.core.shared_editing {
            self.exits.push(HolePropsExit::OpenShared);
        }
        if open_parts && !self.core.part_editing && !self.core.shared_editing {
            self.exits.push(HolePropsExit::OpenParts);
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// 孔屬性面板的資料準備：使用數統計與世界座標先算好，
    /// 面板 closure 內只做繪製與旗標收集，動作在 closure 外執行。
    fn hole_props_prepare(
        &mut self, hole_id: &str, feature: &doc::HoleFeature, spec: &HoleSpec,
    ) -> (String, Vec<(String, usize)>, usize, usize, Option<DVec3>, Option<f64>) {
        if self.state.for_hole.as_deref() != Some(hole_id) {
            *self.state = HolePropsState {
                for_hole: Some(hole_id.to_owned()),
                ..Default::default()
            };
        }
        let host = self.core.host.clone().unwrap_or_default();
        let uses = collect_hole_uses(
            &self.doc().nodes,
            &self.doc().part_library.parts,
            spec,
        );
        let scene_count = uses.iter().filter(|u| u.template_part.is_none()).count();
        let template_count = uses.len() - scene_count;
        let groups = group_by_host(
            uses.iter()
                .filter(|u| u.template_part.is_none())
                .map(|u| u.host_name.clone()),
        );
        let world_pos = self.core.world
            .map(|w| w.transform_point3(DVec3::from_array(feature.position)));
        let depth = feature.effective_depth(spec);
        (host, groups, scene_count, template_count, world_pos, depth)
    }

    fn hole_props_header(&self, ui: &mut egui::Ui, index: usize, host: &str) {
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
    }

    fn hole_props_spec_combo(
        &mut self, ui: &mut egui::Ui, spec: &HoleSpec,
        pick_spec: &mut Option<String>, add_spec: &mut bool,
    ) {
// 規格下拉：搜尋、每條規格的摘要與使用數、新增
let i18n = self.core.i18n;
let doc = self.core.doc;
let unit = self.core.unit;
let spec_label = ui.label(
    RichText::new(i18n.t("panel.holes.select_spec"))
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
        let hint = i18n.t("panel.props.search_spec").to_owned();
        if doc.hole_specs.len() >= crate::library_panel::SEARCH_MIN_ROWS {
            ui.add(
                egui::TextEdit::singleline(
                    &mut self.state.search,
                )
                .hint_text(hint)
                .desired_width(f32::INFINITY),
            );
        }
        let query = self.state.search.trim().to_lowercase();
        // 搜尋欄已畫完才借規格清單：doc() 與 &mut search 不能交錯
        let specs = &doc.hole_specs;
        for s in specs.iter().filter(|s| {
            query.is_empty()
                || s.name.to_lowercase().contains(&query)
        }) {
            let current = s.id == spec.id;
            let count = doc.hole_spec_ref_count(&s.id);
            let summary = short_spec_summary(s, unit);
            let text = format!(
                "{}  {}  ·  {}{}",
                s.name,
                summary,
                i18n.t_args(
                    "panel.props.count",
                    &[("count", &count.to_string())]
                ),
                if current { "  ✓" } else { "" },
            );
            if ui.selectable_label(current, text).clicked() {
                if !current {
                    *pick_spec = Some(s.id.clone());
                }
                ui.close();
            }
        }
        ui.separator();
        if ui.button(i18n.t("panel.props.add_spec")).clicked() {
            *add_spec = true;
            ui.close();
        }
    });
let _ = combo.response.labelled_by(spec_label.id);
ui.add_space(8.0);
    }

    fn hole_props_summary(
        &self, ui: &mut egui::Ui, spec: &HoleSpec,
        depth: Option<f64>, world_pos: Option<DVec3>,
    ) {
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
                &[("depth", &self.unit().format_mm(d)), ("unit", self.unit().code())],
            ),
        };
        let thread_text = if spec.thread_profile().is_some() {
            self.tr("panel.props.thread_modeled")
        } else {
            self.tr("panel.holes.detail_tap_only")
        };
        let bore = self.tr_args(
            "panel.props.bore",
            &[("diameter", &self.unit().format_mm(spec.diameter))],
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
                        ("x", &self.unit().format_mm(p.x)),
                        ("y", &self.unit().format_mm(p.y)),
                        ("z", &self.unit().format_mm(p.z)),
                        ("unit", self.unit().code()),
                    ],
                ))
                .size(12.0)
                .color(LIGHT_CAD.muted),
            );
        }
    });
ui.add_space(8.0);
    }

    fn hole_props_uses(
        &mut self, ui: &mut egui::Ui, groups: &[(String, usize)],
        scene_count: usize, template_count: usize,
    ) {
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
                        !self.state.scope_all,
                        one,
                    )
                    .clicked()
                {
                    self.state.scope_all = false;
                }
                if ui
                    .selectable_label(
                        self.state.scope_all,
                        all,
                    )
                    .clicked()
                {
                    self.state.scope_all = true;
                }
            });
            let hint = if self.state.scope_all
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
    }

    fn hole_props_links(
        &self, ui: &mut egui::Ui,
        open_holes: &mut bool, open_shared: &mut bool, open_parts: &mut bool,
    ) {
// 規格庫連結（開原本的管理視窗）
if ui.link(self.tr("panel.props.manage_specs")).clicked() {
    *open_holes = true;
}
ui.horizontal(|ui| {
    ui.label(
        RichText::new(self.tr("panel.props.goto"))
            .size(12.0)
            .color(LIGHT_CAD.muted),
    );
    if ui.link(self.tr("rail.shared")).clicked() {
        *open_shared = true;
    }
    if ui.link(self.tr("rail.parts")).clicked() {
        *open_parts = true;
    }
});
    }
}

impl<'a> HolePropsCtx<'a> {
    /// 屬性面板換規格：只改這顆走 `SetHoleSpec`（與螺紋孔視窗的
    /// 單顆改規格同一指令），全部走 `ReplaceHoleSpec` 全檔案範圍
    /// （與「全部改為」同一指令）。都是單筆 Undo。
    pub(crate) fn change_picked_hole_spec(
        &mut self,
        picked: &crate::hole_pick::PickedHole,
        from: &str,
        to: String,
    ) {
        if self.state.scope_all {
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
fn short_spec_summary(spec: &HoleSpec, unit: geom::LengthUnit) -> String {
    // 規格名不轉換；底孔徑／螺距數值跟隨顯示單位
    let mut s = format!("Ø{}", unit.format_mm(spec.diameter));
    if let Some(p) = spec.pitch {
        s.push_str(&format!(" · P{}", unit.format_mm(p)));
    }
    s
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
        assert_eq!(short_spec_summary(&spec, geom::LengthUnit::Mm), "Ø5 · P1");
        spec.pitch = Some(1.25);
        assert_eq!(short_spec_summary(&spec, geom::LengthUnit::Mm), "Ø5 · P1.25");
        spec.pitch = None;
        assert_eq!(short_spec_summary(&spec, geom::LengthUnit::Mm), "Ø5");
    }
}
