//! 定義管理面板：零件庫、共用孔、螺紋孔三個庫共用的介面版型。
//!
//! 版型由上而下：主要動作（呼叫端放）、搜尋、定義清單（每條定義一列，
//! 可展開看已用位置）、選取項動作區（呼叫端放）。三個庫的資料與指令
//! 仍各自管理（硬性要求）：呼叫端先把自己的定義算成 [`DefRow`]，這裡
//! 只畫並回報點了哪一列的哪個按鈕（[`DefEvent`]），呼叫端再對應回
//! 自己的動作。這裡不碰文件、不發指令。

use doc::Doc;
use i18n::I18n;
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, Vec2};
use ui_kit::LIGHT_CAD;

/// 定義數達到這個數目才顯示搜尋框（少的時候一眼就看得完）。
pub(crate) const SEARCH_MIN_ROWS: usize = 4;

/// 定義列名稱前的小標記。
pub(crate) enum DefBadge {
    None,
    /// 零件庫：顏色方塊（`hover` 是滑過時的說明）。
    Swatch {
        color: Option<String>,
        hover: String,
    },
    /// 共用孔：灰底小標籤。
    Tag(String),
}

/// 定義列上的一個按鈕。`active` 有值時畫成可切換的選取標籤
/// （例如共用孔的「使用」，待挖中呈選取色），否則是小按鈕。
pub(crate) struct DefButton {
    pub(crate) label: String,
    pub(crate) hover: Option<String>,
    pub(crate) active: Option<bool>,
}

impl DefButton {
    pub(crate) fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            hover: None,
            active: None,
        }
    }

    pub(crate) fn hover(mut self, hover: impl Into<String>) -> Self {
        self.hover = Some(hover.into());
        self
    }

    pub(crate) fn toggle(mut self, active: bool) -> Self {
        self.active = Some(active);
        self
    }
}

/// 已用位置（管理樹）的一列。
pub(crate) struct DefUse {
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) selected: bool,
    /// 可點選定位（零件模板不在場景中，不可點）。
    pub(crate) pickable: bool,
    /// 有刪除按鈕。
    pub(crate) deletable: bool,
}

/// 定義清單的一列（呼叫端先算好，UI 只收集點擊）。
pub(crate) struct DefRow {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) badge: DefBadge,
    pub(crate) buttons: Vec<DefButton>,
    pub(crate) detail: String,
    /// 已用位置展開標題（例如「已用 3 處」）。
    pub(crate) uses_header: String,
    pub(crate) uses: Vec<DefUse>,
}

/// 清單用到的文字（呼叫端用自己的 key 翻好）。
pub(crate) struct DefTexts {
    /// 清單上方的小標題；`None` 不畫。
    pub(crate) heading: Option<String>,
    pub(crate) empty: String,
    pub(crate) empty_hint: String,
    pub(crate) delete_use: String,
    /// 使用處在左側物件樹的顯示前綴（例如「螺紋孔」）。有值時依宿主分組、
    /// 每列寫成「前綴 序號・定義名」；沒有值時直接列出每一項的名稱。
    pub(crate) use_prefix: Option<String>,
    /// 左側物件樹沒有任何項目時的提示。
    pub(crate) uses_empty: String,
}

/// 定義清單的畫法：右側停靠面板畫定義，左側物件樹畫使用處（已套用的物件）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DefView {
    /// 只畫定義（搜尋、按鈕、明細），不畫使用處。
    Defs,
    /// 只畫使用處，依宿主分組。
    Uses,
}

/// 清單上的一次點擊。索引是 `rows` 裡的位置（不受搜尋過濾影響）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DefEvent {
    Button { row: usize, button: usize },
    PickUse { row: usize, item: usize },
    DeleteUse { row: usize, item: usize },
}

/// 搜尋過濾：名稱不分大小寫包含關鍵字。定義數不到
/// [`SEARCH_MIN_ROWS`] 時不顯示搜尋框，也不過濾。
pub(crate) fn matches_search(rows: &[DefRow], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    rows.iter()
        .enumerate()
        .filter(|(_, r)| {
            rows.len() < SEARCH_MIN_ROWS || q.is_empty() || r.name.to_lowercase().contains(&q)
        })
        .map(|(i, _)| i)
        .collect()
}

/// 停靠面板內的捲動區：內容超出高度時才捲動，不再有浮動視窗外框。
pub(crate) fn dock_scroll(ui: &mut egui::Ui, scroll_salt: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::vertical()
        .id_salt(scroll_salt)
        .auto_shrink([false, false])
        .show(ui, body);
}

/// 管理樹點選使用處的出口：選取、定位、狀態列由 adapter 依序執行，
/// 選取語義（組裝實例／一般選取）與原 App 方法一致。
pub(crate) enum LibraryExit {
    SelectAssemblyInstance(String, String),
    SelectOne(String),
    FocusOnFlat(String, f64),
    SetOk(String),
}

/// 定義清單：搜尋框＋每條定義一列（標記、名稱、按鈕、明細、
/// 已用位置展開）。`row_extra` 在每列明細與展開之後、分隔線之前
/// 呼叫，給個別庫放自己的列內控制（例如螺紋孔的批次換規格）。
/// 只需要語系取字，不碰 App 狀態。
// 為什麼自由函式：定義清單本來就不碰文件與指令（呼叫端先算好
// DefRow、事件回報呼叫端），只需要語系取字，不必掛在 App 上。
pub(crate) fn def_list_ui(
    i18n: &I18n,
    ui: &mut egui::Ui,
        texts: &DefTexts,
        rows: &[DefRow],
        search: &mut String,
        view: DefView,
        mut row_extra: impl FnMut(&mut egui::Ui, usize),
    ) -> Option<DefEvent> {
        let mut event = None;
        if view == DefView::Uses {
            return def_uses_ui(ui, texts, rows);
        }
        if let Some(heading) = &texts.heading {
            ui.separator();
            ui.label(RichText::new(heading.as_str()).strong().size(12.5));
        }
        if rows.is_empty() {
            ui.weak(texts.empty.as_str());
            ui.label(
                RichText::new(texts.empty_hint.as_str())
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
            return None;
        }
        if rows.len() >= SEARCH_MIN_ROWS {
            ui.add(
                egui::TextEdit::singleline(search)
                    .hint_text(i18n.t("panel.library.search"))
                    .desired_width(f32::INFINITY),
            );
        }
        let shown = matches_search(rows, search);
        if shown.is_empty() {
            ui.label(
                RichText::new(i18n.t("panel.library.no_match"))
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
        }
        for &i in &shown {
            let row = &rows[i];
            ui.horizontal_wrapped(|ui| {
                match &row.badge {
                    DefBadge::None => {}
                    DefBadge::Swatch { color, hover } => color_swatch(ui, color.as_deref(), hover),
                    DefBadge::Tag(tag) => {
                        ui.label(
                            RichText::new(tag.as_str())
                                .size(10.5)
                                .color(LIGHT_CAD.muted)
                                .background_color(LIGHT_CAD.panel_stroke),
                        );
                    }
                }
                ui.label(RichText::new(row.name.as_str()).strong().size(12.5));
                for (b, button) in row.buttons.iter().enumerate() {
                    let resp = match button.active {
                        Some(active) => ui.selectable_label(active, button.label.as_str()),
                        None => ui.small_button(button.label.as_str()),
                    };
                    let resp = match &button.hover {
                        Some(h) => resp.on_hover_text(h.as_str()),
                        None => resp,
                    };
                    if resp.clicked() {
                        event = Some(DefEvent::Button { row: i, button: b });
                    }
                }
            });
            ui.label(
                RichText::new(row.detail.as_str())
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
            // 已用位置改由左側物件樹管理（依分頁篩選），這裡只放定義本身。
            row_extra(ui, i);
            ui.separator();
        }
        event
    }

    /// 左側物件樹的使用處：有 `use_prefix` 時依宿主分組（宿主名稱灰字、底下每顆孔一列，
    /// 點一列選取並定位、可刪除）；沒有時每個定義一個小標題，底下直接列出各項。
fn def_uses_ui(ui: &mut egui::Ui, texts: &DefTexts, rows: &[DefRow]) -> Option<DefEvent> {
        let mut event = None;
        let total: usize = rows.iter().map(|r| r.uses.len()).sum();
        if total == 0 {
            ui.label(RichText::new(texts.uses_empty.as_str()).size(11.5).color(LIGHT_CAD.muted));
            return None;
        }
        let item_ui = |ui: &mut egui::Ui, text: String, row: usize, k: usize, item: &DefUse, event: &mut Option<DefEvent>| {
            ui.horizontal_wrapped(|ui| {
                if !item.pickable {
                    ui.label(RichText::new(text.as_str()).size(11.5).color(LIGHT_CAD.muted));
                    return;
                }
                if ui.selectable_label(item.selected, text.as_str()).on_hover_text(item.detail.as_str()).clicked() {
                    *event = Some(DefEvent::PickUse { row, item: k });
                }
                if item.deletable && ui.small_button(texts.delete_use.as_str()).clicked() {
                    *event = Some(DefEvent::DeleteUse { row, item: k });
                }
            });
        };
        match &texts.use_prefix {
            Some(prefix) => {
                // 依宿主名稱分組，保持第一次出現的順序
                let mut hosts: Vec<(&str, Vec<(usize, usize)>)> = Vec::new();
                for (i, row) in rows.iter().enumerate() {
                    for (k, item) in row.uses.iter().enumerate() {
                        match hosts.iter_mut().find(|(h, _)| *h == item.label.as_str()) {
                            Some((_, v)) => v.push((i, k)),
                            None => hosts.push((item.label.as_str(), vec![(i, k)])),
                        }
                    }
                }
                for (host, members) in hosts {
                    ui.label(RichText::new(host).size(12.0).color(LIGHT_CAD.muted));
                    ui.indent(host, |ui| {
                        for (n, (i, k)) in members.into_iter().enumerate() {
                            let item = &rows[i].uses[k];
                            let text = format!("{prefix} {}（{}）", n + 1, rows[i].name);
                            item_ui(ui, text, i, k, item, &mut event);
                        }
                    });
                }
            }
            None => {
                for (i, row) in rows.iter().enumerate() {
                    if row.uses.is_empty() {
                        continue;
                    }
                    ui.label(RichText::new(format!("{}  {}", row.name, row.uses_header)).strong().size(12.0));
                    ui.indent(row.id.as_str(), |ui| {
                        for (k, item) in row.uses.iter().enumerate() {
                            item_ui(ui, item.label.clone(), i, k, item, &mut event);
                        }
                    });
                }
            }
        }
        event
    }

/// 孔（共用孔、螺紋孔）已用位置的顯示名：零件模板、組裝實例或場景節點。
pub(crate) fn hole_use_label(
    doc: &Doc,
    i18n: &I18n,
    template_part: Option<&str>,
        assembly_id: Option<&str>,
        focus_id: Option<&str>,
        host_name: &str,
    ) -> String {
        match (template_part, assembly_id) {
            (Some(part), _) => i18n.t_args("panel.shared.template_row", &[("part", part)]),
            (None, Some(aid)) => focus_id
                .and_then(|iid| crate::assembly_ctrl::assembly_instance_label(doc, i18n, aid, iid))
                .unwrap_or_else(|| host_name.to_owned()),
            (None, None) => focus_id
                .and_then(|id| doc.find(id))
                .map(|n| crate::panels::node_label(n, i18n))
                .unwrap_or_else(|| host_name.to_owned()),
        }
    }

/// 孔已用位置的明細：位置與貫穿／盲孔深。
pub(crate) fn hole_use_detail(i18n: &I18n, position: [f64; 3], depth: Option<f64>) -> String {
    let depth_text = match depth {
        None => i18n.t("panel.shared.through").to_owned(),
        Some(d) => i18n.t_args("panel.shared.blind_depth", &[("depth", &format!("{d:.1}"))]),
    };
    i18n.t_args(
            "panel.shared.use_detail",
            &[
                ("x", &format!("{:.1}", position[0])),
                ("y", &format!("{:.1}", position[1])),
                ("z", &format!("{:.1}", position[2])),
                ("depth", depth_text.as_str()),
            ],
        )
    }

/// 管理樹點選一個已用位置：選取（組裝實例選實例，否則選 `select_id`），
/// 定位到 `focus_id`（網格未就緒時維持選取、狀態列提示，不亂動視角），
/// 狀態列顯示 `msg_key`（佔位符 `name`）。動作走出口佇列依序執行。
pub(crate) fn pick_def_use(
    i18n: &I18n,
    exits: &mut Vec<LibraryExit>,
    assembly_id: Option<&str>,
        instance_id: Option<&str>,
        select_id: Option<&str>,
        focus_id: Option<&str>,
        label: &str,
        msg_key: &str,
        now_sec: f64,
    ) {
    match (assembly_id, instance_id) {
        (Some(aid), Some(iid)) => {
            exits.push(LibraryExit::SelectAssemblyInstance(aid.to_owned(), iid.to_owned()))
        }
        _ => {
            if let Some(id) = select_id {
                exits.push(LibraryExit::SelectOne(id.to_owned()));
            }
        }
    }
    if let Some(focus_id) = focus_id {
        exits.push(LibraryExit::FocusOnFlat(focus_id.to_owned(), now_sec));
    }
    let msg = i18n.t_args(msg_key, &[("name", label)]);
    exits.push(LibraryExit::SetOk(msg));
}

/// 零件庫顏色方塊（沒有顏色時畫空框）。
pub(crate) fn color_swatch(ui: &mut egui::Ui, color: Option<&str>, hover: &str) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
    let fill = match color {
        Some(hex) => {
            let rgb = geom::material::parse_hex_color(hex);
            Color32::from_rgb(
                (rgb[0] * 255.0) as u8,
                (rgb[1] * 255.0) as u8,
                (rgb[2] * 255.0) as u8,
            )
        }
        None => Color32::TRANSPARENT,
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        fill,
        Stroke::new(1.0, LIGHT_CAD.panel_stroke),
        egui::StrokeKind::Inside,
    );
    let _ = resp.on_hover_text(hover);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str) -> DefRow {
        DefRow {
            id: name.to_owned(),
            name: name.to_owned(),
            badge: DefBadge::None,
            buttons: vec![],
            detail: String::new(),
            uses_header: String::new(),
            uses: vec![],
        }
    }

    #[test]
    fn search_filters_by_name_only_when_list_is_long() {
        let short = vec![row("M6"), row("M4")];
        assert_eq!(matches_search(&short, "zzz"), vec![0, 1]);
        let long = vec![
            row("M6 螺孔"),
            row("M4 螺孔"),
            row("Tr12×3"),
            row("m6 細牙"),
        ];
        assert_eq!(matches_search(&long, ""), vec![0, 1, 2, 3]);
        assert_eq!(matches_search(&long, " m6 "), vec![0, 3]);
        assert_eq!(matches_search(&long, "螺孔"), vec![0, 1]);
        assert!(matches_search(&long, "zzz").is_empty());
    }
}
