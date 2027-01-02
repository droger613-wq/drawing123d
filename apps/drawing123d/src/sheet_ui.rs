//! 圖紙編輯畫面（第 5 批 b PR C）：圖紙清單、紙張／方向／比例／標題、
//! 加平面／立面／剖面視圖、預覽畫布拖曳視圖位置、點兩點加尺寸、
//! 匯出 SVG／DXF／PDF。入口在「修改」工具列剖面顯示旁與建築模式
//! 「工具 > 檢查」子選單，常駐可見；編輯零件／共用孔時改動類按鈕
//! 灰顯＋原因，預覽與匯出照常。
//!
//! 預覽直接畫 `automation::sheet::sheet_content` 的格式無關圖元
//! （與三種匯出同一份），不新寫投影。拖曳只動把手與外框預覽，
//! 放開才送一筆 Command（單筆 Undo）；尺寸兩點相對視圖左下角，
//! 之後拖視圖尺寸跟著走。

use automation::{Api, Paths};
use doc::{Doc, Paper, Sheet, SheetDim, SheetDir, SheetView, SheetViewKind};
use eframe::egui::{self, Color32, RichText};
use geom::sheet::{SheetContent, SheetPrimKind, TextAlign};
use i18n::I18n;
use session::SheetEdit;
use ui_kit::num_field_value;

struct Drag {
    view_id: String,
    start: [f64; 2],
    cur: [f64; 2],
    /// 按下點相對視圖左下角的紙上偏移，拖曳時把手不跳。
    grab: [f64; 2],
}

pub(crate) struct SheetUiState {
    pub open: bool,
    sheet_id: Option<String>,
    view_id: Option<String>,
    /// 正在打的名稱／標題；圖紙變了就重讀（比照存檔剖面清單）。
    seen: Option<Sheet>,
    name: String,
    title: String,
    subtitle: String,
    new_dir: SheetDir,
    new_storey: Option<String>,
    new_section: Option<String>,
    /// 預覽快取：(doc_rev, sheet_id, 內容)。投影不便宜，沒變不重算。
    preview: Option<(u64, String, SheetContent)>,
    preview_err: Option<String>,
    drag: Option<Drag>,
    /// 剛按新建：等清單多一張就選它（失敗等兩幀就放棄）。
    pending_new: Option<(usize, u8)>,
    /// 加尺寸點選中：外層 Some 是模式開著，內層是已點的第一點（相對視圖）。
    dim_pick: Option<Option<[f64; 2]>>,
}

impl Default for SheetUiState {
    fn default() -> Self {
        Self {
            open: false,
            sheet_id: None, view_id: None, seen: None,
            name: String::new(), title: String::new(), subtitle: String::new(),
            new_dir: SheetDir::Front,
            new_storey: None,
            new_section: None,
            preview: None, preview_err: None, drag: None,
            pending_new: None, dim_pick: None,
        }
    }
}

impl SheetUiState {
    /// 指令失敗後讓名稱／標題欄重讀文件值，不留打錯的字。
    pub(crate) fn force_resync(&mut self) {
        self.seen = None;
    }
}

pub(crate) struct SheetCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    pub(crate) editing: bool,
    pub(crate) doc_rev: u64,
}

pub(crate) enum SheetExit {
    SetOk(String),
    SetErr(String),
    Sheet(SheetEdit),
}

pub(crate) struct SheetCtx<'a> {
    pub(crate) state: &'a mut SheetUiState,
    pub(crate) core: SheetCore<'a>,
    pub(crate) exits: &'a mut Vec<SheetExit>,
}

/// 紙上 mm（原點左下、y 上）↔ 畫布像素的換算，預覽與點選共用。
struct PaperMap {
    rect: egui::Rect,
    paper: [f64; 2],
    scale: f32,
}

impl PaperMap {
    fn new(rect: egui::Rect, paper: [f64; 2]) -> Self {
        let scale = (rect.width() / paper[0] as f32).min(rect.height() / paper[1] as f32);
        Self { rect, paper, scale }
    }
    fn to_px(&self, p: [f64; 2]) -> egui::Pos2 {
        let w = self.paper[0] as f32 * self.scale;
        let h = self.paper[1] as f32 * self.scale;
        let origin = egui::pos2(self.rect.center().x - w / 2.0, self.rect.center().y + h / 2.0);
        egui::pos2(origin.x + p[0] as f32 * self.scale, origin.y - p[1] as f32 * self.scale)
    }
    fn to_paper(&self, px: egui::Pos2) -> [f64; 2] {
        let zero = self.to_px([0.0, 0.0]);
        [((px.x - zero.x) / self.scale) as f64, ((zero.y - px.y) / self.scale) as f64]
    }
}

fn view_label(i18n: &I18n, doc: &Doc, view: &SheetView) -> String {
    match &view.kind {
        SheetViewKind::Plan { storey_id } => {
            let name = storey_id.as_ref().and_then(|id| {
                doc.storeys().list().iter().find(|s| &s.id == id).map(|s| s.name.clone())
            });
            match name {
                Some(name) => format!("{}（{name}）", i18n.t("sheet.plan")),
                None => i18n.t("sheet.plan").to_owned(),
            }
        }
        SheetViewKind::Elevation { dir } => {
            let key = match dir {
                SheetDir::Front => "sheet.dir_front",
                SheetDir::Back => "sheet.dir_back",
                SheetDir::Left => "sheet.dir_left",
                SheetDir::Right => "sheet.dir_right",
            };
            format!("{}（{}）", i18n.t("sheet.elevation"), i18n.t(key))
        }
        SheetViewKind::Section { section_id } => doc
            .sections()
            .iter()
            .find(|s| &s.id == section_id)
            .map_or_else(|| i18n.t("sheet.section").to_owned(), |s| s.name.clone()),
    }
}

fn dim_text(sheet: &Sheet, dim: &SheetDim) -> String {
    let scale = sheet
        .views
        .iter()
        .find(|v| v.id == dim.view_id)
        .and_then(|v| v.scale_den)
        .unwrap_or(sheet.scale_den);
    let len = (dim.b[0] - dim.a[0]).hypot(dim.b[1] - dim.a[1]) * scale;
    format!("{:.1}", (len * 10.0).round() / 10.0).trim_end_matches(".0").to_owned()
}

impl<'a> SheetCtx<'a> {
    fn tr(&self, key: &'a str) -> &'a str {
        self.core.i18n.t(key)
    }
    fn edit(&mut self, edit: SheetEdit) {
        self.exits.push(SheetExit::Sheet(edit));
    }
    #[allow(clippy::too_many_arguments)]
    fn update(&mut self, id: &str, name: Option<String>, paper: Option<Paper>,
              landscape: Option<bool>, scale_den: Option<f64>,
              title: Option<String>, subtitle: Option<String>) {
        self.edit(SheetEdit::Update { id: id.to_owned(), name, paper, landscape, scale_den, title, subtitle });
    }

    pub(crate) fn sheet_window_ui(&mut self, ctx: &egui::Context) {
        if !self.state.open {
            return;
        }
        let mut open = true;
        let title = self.tr("sheet.title").to_owned();
        egui::Window::new(title)
            .open(&mut open)
            .resizable(true)
            .default_width(760.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.body(ui, ctx));
            });
        self.state.open = open;
        if !open {
            self.state.drag = None;
            self.state.dim_pick = None;
        }
    }

    fn body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let editing = self.core.editing;
        ui.label(RichText::new(self.tr("sheet.hint")).weak().size(11.5));
        if editing {
            ui.label(RichText::new(self.tr("sheet.editing")).weak().size(11.5));
        }
        // 圖紙清單：新建／選取／刪除常駐，沒圖紙時也看得到新建。
        let sheets = self.core.doc.sheets().to_vec();
        if let Some((count, wait)) = self.state.pending_new {
            if sheets.len() > count {
                self.state.sheet_id = sheets.last().map(|s| s.id.clone());
                self.state.seen = None;
                self.state.pending_new = None;
            } else if wait == 0 {
                self.state.pending_new = None;
            } else {
                self.state.pending_new = Some((count, wait - 1));
            }
        }
        if self.state.sheet_id.as_ref().is_none_or(|id| sheets.iter().all(|s| &s.id != id)) {
            self.state.sheet_id = sheets.first().map(|s| s.id.clone());
            self.state.seen = None;
        }
        ui.horizontal_wrapped(|ui| {
            for sheet in &sheets {
                let selected = self.state.sheet_id.as_deref() == Some(sheet.id.as_str());
                if ui.selectable_label(selected, &sheet.name).clicked() {
                    self.state.sheet_id = Some(sheet.id.clone());
                    self.state.seen = None;
                    self.state.view_id = None;
                    self.state.dim_pick = None;
                }
            }
            if ui.add_enabled(!editing, egui::Button::new(self.tr("sheet.new"))).clicked() {
                self.edit(SheetEdit::Add {
                    name: None,
                    paper: Paper::A3,
                    landscape: true,
                    scale_den: 50.0,
                    title: String::new(),
                    subtitle: String::new(),
                    views: Vec::new(),
                });
                self.state.pending_new = Some((sheets.len(), 2));
            }
            if let Some(id) = self.state.sheet_id.clone() {
                if ui.add_enabled(!editing, egui::Button::new(self.tr("sheet.delete"))).clicked() {
                    self.edit(SheetEdit::Delete { id });
                    self.state.sheet_id = None;
                    self.state.seen = None;
                }
            }
        });
        let Some(sheet) = sheets.iter().find(|s| Some(&s.id) == self.state.sheet_id.as_ref()).cloned() else {
            ui.label(RichText::new(self.tr("sheet.empty")).weak());
            return;
        };
        if self.state.seen.as_ref() != Some(&sheet) {
            self.state.name = sheet.name.clone();
            self.state.title = sheet.title.clone();
            self.state.subtitle = sheet.subtitle.clone();
            self.state.seen = Some(sheet.clone());
        }
        if self.state.view_id.as_ref().is_none_or(|id| sheet.views.iter().all(|v| &v.id != id)) {
            self.state.view_id = sheet.views.first().map(|v| v.id.clone());
        }
        self.settings_ui(ui, &sheet, editing);
        self.add_view_ui(ui, &sheet, editing);
        self.views_ui(ui, &sheet, editing);
        self.dims_ui(ui, &sheet, editing);
        self.export_ui(ui, ctx, &sheet);
        self.preview_ui(ui, &sheet, editing);
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui, sheet: &Sheet, editing: bool) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(self.tr("sheet.name"));
            let field = ui.add_enabled(
                !editing,
                egui::TextEdit::singleline(&mut self.state.name).desired_width(130.0),
            );
            if field.lost_focus() && self.state.name != sheet.name {
                let name = self.state.name.clone();
                self.update(&sheet.id, Some(name), None, None, None, None, None);
            }
            ui.label(self.tr("sheet.paper"));
            let mut paper = sheet.paper;
            egui::ComboBox::from_id_salt("sheet_paper")
                .selected_text(paper.label())
                .show_ui(ui, |ui| {
                    for p in [Paper::A4, Paper::A3, Paper::A2, Paper::A1] {
                        ui.selectable_value(&mut paper, p, p.label());
                    }
                });
            if paper != sheet.paper && !editing {
                self.update(&sheet.id, None, Some(paper), None, None, None, None);
            }
            let mut landscape = sheet.landscape;
            if ui
                .add_enabled(!editing, egui::Checkbox::new(&mut landscape, self.tr("sheet.landscape")))
                .changed()
            {
                self.update(&sheet.id, None, None, Some(landscape), None, None, None);
            }
            ui.label(self.tr("sheet.scale"));
            let (committed, _) = num_field_value(
                ui, ("sheet_scale", &sheet.id), sheet.scale_den, 0.1..=10_000.0, 1, "", 64.0,
            );
            if let Some(v) = committed.filter(|v| *v != sheet.scale_den && !editing) {
                self.update(&sheet.id, None, None, None, Some(v), None, None);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(self.tr("sheet.title_block"));
            let hint = self.tr("sheet.title_hint").to_owned();
            let field = ui.add_enabled(
                !editing,
                egui::TextEdit::singleline(&mut self.state.title)
                    .desired_width(180.0)
                    .hint_text(hint),
            );
            if field.lost_focus() && self.state.title != sheet.title {
                let title = self.state.title.clone();
                self.update(&sheet.id, None, None, None, None, Some(title), None);
            }
            ui.label(self.tr("sheet.subtitle"));
            let field = ui.add_enabled(
                !editing,
                egui::TextEdit::singleline(&mut self.state.subtitle).desired_width(150.0),
            );
            if field.lost_focus() && self.state.subtitle != sheet.subtitle {
                let subtitle = self.state.subtitle.clone();
                self.update(&sheet.id, None, None, None, None, None, Some(subtitle));
            }
        });
    }

    fn add_view_ui(&mut self, ui: &mut egui::Ui, sheet: &Sheet, editing: bool) {
        let i = sheet.views.len();
        let pos = [15.0 + (i % 2) as f64 * 190.0, 15.0 + (i / 2) as f64 * 130.0];
        let add = |ctx: &mut Self, kind: SheetViewKind| {
            ctx.edit(SheetEdit::AddView {
                id: sheet.id.clone(),
                view: SheetView::new(kind, pos, None),
            });
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(self.tr("sheet.add_view")).strong());
            // 平面：樓層下拉（目前樓層／各樓層），沒樓層也能加（畫全部）。
            let storeys = self.core.doc.storeys().list().to_vec();
            let current = self.tr("sheet.current_storey").to_owned();
            let shown = self.state.new_storey.as_ref()
                .and_then(|id| storeys.iter().find(|s| &s.id == id))
                .map_or(current.clone(), |s| s.name.clone());
            egui::ComboBox::from_id_salt("sheet_storey").selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.state.new_storey, None, &current);
                for s in &storeys {
                    ui.selectable_value(&mut self.state.new_storey, Some(s.id.clone()), &s.name);
                }
            });
            if ui.add_enabled(!editing, egui::Button::new(self.tr("sheet.add_plan"))).clicked() {
                let storey_id = self.state.new_storey.clone();
                add(self, SheetViewKind::Plan { storey_id });
            }
            let dir_key = match self.state.new_dir {
                SheetDir::Front => "sheet.dir_front",
                SheetDir::Back => "sheet.dir_back",
                SheetDir::Left => "sheet.dir_left",
                SheetDir::Right => "sheet.dir_right",
            };
            let dirs: Vec<(SheetDir, String)> = [
                (SheetDir::Front, "sheet.dir_front"),
                (SheetDir::Back, "sheet.dir_back"),
                (SheetDir::Left, "sheet.dir_left"),
                (SheetDir::Right, "sheet.dir_right"),
            ].into_iter().map(|(d, k)| (d, self.tr(k).to_owned())).collect();
            egui::ComboBox::from_id_salt("sheet_dir")
                .selected_text(self.tr(dir_key))
                .show_ui(ui, |ui| {
                    for (dir, label) in &dirs {
                        ui.selectable_value(&mut self.state.new_dir, *dir, label);
                    }
                });
            if ui.add_enabled(!editing, egui::Button::new(self.tr("sheet.add_elevation"))).clicked() {
                let dir = self.state.new_dir;
                add(self, SheetViewKind::Elevation { dir });
            }
            // 剖面：沒存檔剖面時灰顯＋原因，入口不消失。
            let sections = self.core.doc.sections().to_vec();
            if self.state.new_section.as_ref().is_none_or(|id| sections.iter().all(|s| &s.id != id)) {
                self.state.new_section = sections.first().map(|s| s.id.clone());
            }
            let shown = self.state.new_section.as_ref()
                .and_then(|id| sections.iter().find(|s| &s.id == id))
                .map_or_else(|| self.tr("sheet.no_section").to_owned(), |s| s.name.clone());
            egui::ComboBox::from_id_salt("sheet_section").selected_text(shown).show_ui(ui, |ui| {
                for s in &sections {
                    ui.selectable_value(&mut self.state.new_section, Some(s.id.clone()), &s.name);
                }
            });
            let can = !editing && self.state.new_section.is_some();
            let btn = ui.add_enabled(can, egui::Button::new(self.tr("sheet.add_section")));
            if sections.is_empty() {
                btn.on_hover_text(self.tr("sheet.no_section_tip"));
            } else if btn.clicked() {
                if let Some(section_id) = self.state.new_section.clone() {
                    add(self, SheetViewKind::Section { section_id });
                }
            }
        });
    }

    fn views_ui(&mut self, ui: &mut egui::Ui, sheet: &Sheet, editing: bool) {
        if sheet.views.is_empty() {
            ui.label(RichText::new(self.tr("sheet.no_views")).weak().size(11.5));
            return;
        }
        ui.label(RichText::new(self.tr("sheet.views")).strong());
        for view in &sheet.views {
            ui.horizontal_wrapped(|ui| {
                let selected = self.state.view_id.as_deref() == Some(view.id.as_str());
                if ui.selectable_label(selected, view_label(self.core.i18n, self.core.doc, view)).clicked() {
                    self.state.view_id = Some(view.id.clone());
                }
                for axis in 0..2 {
                    ui.label(if axis == 0 { "X" } else { "Y" });
                    let (committed, _) = num_field_value(
                        ui, ("sheet_view_pos", &view.id, axis), view.pos[axis],
                        -10_000.0..=10_000.0, 1, "mm", 62.0,
                    );
                    if let Some(v) = committed.filter(|v| *v != view.pos[axis] && !editing) {
                        let mut pos = view.pos;
                        pos[axis] = v;
                        self.edit(SheetEdit::MoveView {
                            id: sheet.id.clone(),
                            view_id: view.id.clone(),
                            pos,
                        });
                    }
                }
                if ui.add_enabled(!editing, egui::Button::new("✕"))
                    .on_hover_text(self.tr("sheet.remove_view"))
                    .clicked()
                {
                    self.edit(SheetEdit::RemoveView {
                        id: sheet.id.clone(),
                        view_id: view.id.clone(),
                    });
                }
            });
        }
    }

    fn dims_ui(&mut self, ui: &mut egui::Ui, sheet: &Sheet, editing: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(self.tr("sheet.dims")).strong());
            let picking = self.state.dim_pick.is_some();
            let can = !editing && self.state.view_id.is_some();
            let label = if picking { self.tr("sheet.dim_cancel") } else { self.tr("sheet.dim_add") };
            let btn = ui.add_enabled(can || picking, egui::Button::new(label));
            if sheet.views.is_empty() {
                btn.on_hover_text(self.tr("sheet.dim_need_view"));
            } else if btn.clicked() {
                self.state.dim_pick = if picking { None } else { Some(None) };
            }
            if picking {
                let key = if self.state.dim_pick == Some(None) {
                    "sheet.dim_pick_a"
                } else {
                    "sheet.dim_pick_b"
                };
                ui.label(RichText::new(self.tr(key)).weak().size(11.5));
            }
        });
        for dim in &sheet.dims {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} mm", dim_text(sheet, dim)));
                ui.label(self.tr("sheet.dim_offset"));
                let (committed, _) = num_field_value(
                    ui, ("sheet_dim_offset", &dim.id), dim.offset, -500.0..=500.0, 1, "mm", 62.0,
                );
                if let Some(v) = committed.filter(|v| *v != dim.offset && !editing) {
                    self.edit(SheetEdit::UpdateDimOffset {
                        id: sheet.id.clone(),
                        dim_id: dim.id.clone(),
                        offset: v,
                    });
                }
                if ui.add_enabled(!editing, egui::Button::new("✕"))
                    .on_hover_text(self.tr("sheet.dim_remove"))
                    .clicked()
                {
                    self.edit(SheetEdit::RemoveDim {
                        id: sheet.id.clone(),
                        dim_id: dim.id.clone(),
                    });
                }
            });
        }
    }

    fn export_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, sheet: &Sheet) {
        ui.horizontal_wrapped(|ui| {
            for (ext, key) in [
                ("svg", "sheet.export_svg"),
                ("dxf", "sheet.export_dxf"),
                ("pdf", "sheet.export_pdf"),
            ] {
                if ui.button(self.tr(key)).clicked() {
                    self.export(ctx, sheet, ext);
                }
            }
        });
    }

    fn export(&mut self, ctx: &egui::Context, sheet: &Sheet, ext: &'static str) {
        let mut api = Api::new(Paths::unrestricted());
        let result = match ext {
            "dxf" => automation::sheet::sheet_dxf(self.core.doc, &mut api.kernel, sheet)
                .map(String::into_bytes),
            "pdf" => automation::sheet::sheet_pdf(self.core.doc, &mut api.kernel, sheet),
            _ => automation::sheet::sheet_svg(self.core.doc, &mut api.kernel, sheet)
                .map(String::into_bytes),
        };
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(e) => {
                self.exits.push(SheetExit::SetErr(e));
                return;
            }
        };
        let stem: String = sheet.name.chars()
            .map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c })
            .collect();
        let name = format!("{stem}.{ext}");
        #[cfg(target_arch = "wasm32")]
        {
            let msg = self.core.i18n.t_args("sheet.exported", &[("file", &name)]);
            crate::web::save_bytes(ctx.clone(), name, bytes, false, Some(msg));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            let Some(path) = rfd::FileDialog::new()
                .add_filter(ext.to_uppercase(), &[ext])
                .set_file_name(&name)
                .save_file()
            else { return };
            match std::fs::write(&path, bytes) {
                Ok(()) => {
                    let p = path.display().to_string();
                    let msg = self.core.i18n.t_args("sheet.exported", &[("file", &p)]);
                    self.exits.push(SheetExit::SetOk(msg));
                }
                Err(e) => self.exits.push(SheetExit::SetErr(e.to_string())),
            }
        }
    }

    fn preview_ui(&mut self, ui: &mut egui::Ui, sheet: &Sheet, editing: bool) {
        let stale = self.state.preview.as_ref()
            .is_none_or(|(rev, id, _)| *rev != self.core.doc_rev || id != &sheet.id);
        if stale {
            let mut api = Api::new(Paths::unrestricted());
            match automation::sheet::sheet_content(self.core.doc, &mut api.kernel, sheet) {
                Ok(content) => {
                    self.state.preview = Some((self.core.doc_rev, sheet.id.clone(), content));
                    self.state.preview_err = None;
                }
                Err(e) => {
                    self.state.preview = None;
                    self.state.preview_err = Some(e);
                }
            }
        }
        if let Some(err) = &self.state.preview_err {
            ui.colored_label(Color32::from_rgb(200, 60, 40), err.clone());
            return;
        }
        if self.state.preview.is_none() { return; }
        let paper = sheet.paper.size_mm(sheet.landscape);
        let width = ui.available_width().max(280.0);
        let height = (width * (paper[1] / paper[0]) as f32).clamp(220.0, 560.0);
        let (rect, resp) = ui.allocate_exact_size(
            egui::vec2(width, height),
            egui::Sense::click_and_drag(),
        );
        let map = PaperMap::new(rect, paper);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2.0, Color32::from_rgb(250, 250, 248));
        if let Some((_, _, content)) = &self.state.preview {
            draw_content(&painter, &map, content);
        }
        // 視圖把手：大觸控目標，選取的橘色、其餘藍色；拖曳中畫虛線外框預覽。
        for view in &sheet.views {
            let pos = match &self.state.drag {
                Some(d) if d.view_id == view.id => d.cur,
                _ => view.pos,
            };
            let at = map.to_px(pos);
            let selected = self.state.view_id.as_deref() == Some(view.id.as_str());
            let color = if selected {
                Color32::from_rgb(230, 120, 20)
            } else {
                Color32::from_rgb(40, 110, 200)
            };
            if self.state.drag.as_ref().is_some_and(|d| d.view_id == view.id) {
                let ghost = egui::Rect::from_min_max(
                    map.to_px([pos[0], pos[1] + 60.0]),
                    map.to_px([pos[0] + 90.0, pos[1]]),
                );
                painter.rect_stroke(ghost, 0.0, egui::Stroke::new(1.5, color), egui::StrokeKind::Outside);
            }
            painter.circle_filled(at, 9.0, color);
            painter.circle_stroke(at, 9.0, egui::Stroke::new(1.5, Color32::WHITE));
            painter.text(
                at + egui::vec2(12.0, 0.0),
                egui::Align2::LEFT_CENTER,
                view_label(self.core.i18n, self.core.doc, view),
                egui::FontId::proportional(12.0),
                color,
            );
        }
        if let Some(Some(a)) = self.state.dim_pick {
            if let Some(view) = sheet.views.iter().find(|v| Some(&v.id) == self.state.view_id.as_ref()) {
                let at = map.to_px([view.pos[0] + a[0], view.pos[1] + a[1]]);
                painter.circle_filled(at, 5.0, Color32::from_rgb(200, 40, 40));
            }
        }
        if !editing {
            self.preview_pointer(&resp, &map, sheet);
        }
    }

    fn preview_pointer(&mut self, resp: &egui::Response, map: &PaperMap, sheet: &Sheet) {
        let Some(px) = resp.interact_pointer_pos() else {
            if resp.drag_stopped() {
                self.finish_drag(sheet);
            }
            return;
        };
        let paper_pt = map.to_paper(px);
        if self.state.dim_pick.is_some() {
            if resp.clicked() {
                self.dim_click(sheet, paper_pt);
            }
            return;
        }
        if resp.drag_started() {
            // 抓最近的把手（24px 內，手機手指也按得到）。
            let hit = sheet.views.iter()
                .map(|v| (v, map.to_px(v.pos).distance(px)))
                .filter(|(_, d)| *d <= 24.0)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((view, _)) = hit {
                self.state.view_id = Some(view.id.clone());
                self.state.drag = Some(Drag {
                    view_id: view.id.clone(),
                    start: view.pos,
                    cur: view.pos,
                    grab: [paper_pt[0] - view.pos[0], paper_pt[1] - view.pos[1]],
                });
            }
        }
        if resp.dragged() {
            if let Some(d) = &mut self.state.drag {
                d.cur = [paper_pt[0] - d.grab[0], paper_pt[1] - d.grab[1]];
            }
        }
        if resp.drag_stopped() {
            self.finish_drag(sheet);
        } else if resp.clicked() {
            if let Some(view) = sheet.views.iter()
                .min_by(|a, b| map.to_px(a.pos).distance(px).total_cmp(&map.to_px(b.pos).distance(px)))
                .filter(|v| map.to_px(v.pos).distance(px) <= 24.0)
            {
                self.state.view_id = Some(view.id.clone());
            }
        }
    }

    fn finish_drag(&mut self, sheet: &Sheet) {
        if let Some(d) = self.state.drag.take() {
            if d.cur != d.start {
                self.edit(SheetEdit::MoveView {
                    id: sheet.id.clone(),
                    view_id: d.view_id,
                    pos: d.cur,
                });
            }
        }
    }

    fn dim_click(&mut self, sheet: &Sheet, paper_pt: [f64; 2]) {
        let Some(view) = sheet.views.iter().find(|v| Some(&v.id) == self.state.view_id.as_ref())
        else {
            self.state.dim_pick = None;
            return;
        };
        let rel = [paper_pt[0] - view.pos[0], paper_pt[1] - view.pos[1]];
        match self.state.dim_pick {
            Some(None) => self.state.dim_pick = Some(Some(rel)),
            Some(Some(a)) => {
                self.state.dim_pick = None;
                if (rel[0] - a[0]).hypot(rel[1] - a[1]) > 1e-9 {
                    self.edit(SheetEdit::AddDim {
                        id: sheet.id.clone(),
                        dim: SheetDim::new(view.id.clone(), a, rel, 8.0),
                    });
                }
            }
            None => {}
        }
    }
}

fn draw_content(painter: &egui::Painter, map: &PaperMap, content: &SheetContent) {
    let ink = Color32::from_rgb(30, 30, 30);
    for prim in &content.prims {
        match &prim.kind {
            SheetPrimKind::Line { points, closed, hidden } => {
                let mut pts: Vec<egui::Pos2> = points.iter().map(|p| map.to_px(*p)).collect();
                if *closed && pts.len() >= 2 {
                    pts.push(pts[0]);
                }
                if *hidden {
                    draw_dashed(painter, &pts, Color32::from_rgb(120, 120, 120));
                } else if pts.len() >= 2 {
                    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.0, ink)));
                }
            }
            SheetPrimKind::Fill { loops } => {
                for lp in loops {
                    let pts: Vec<egui::Pos2> = lp.iter().map(|p| map.to_px(*p)).collect();
                    if pts.len() >= 3 {
                        painter.add(egui::Shape::convex_polygon(
                            pts,
                            Color32::from_rgba_unmultiplied(180, 180, 180, 160),
                            egui::Stroke::new(1.0, ink),
                        ));
                    }
                }
            }
            SheetPrimKind::Text { pos, height, text, align } => {
                let align = match align {
                    TextAlign::Start => egui::Align2::LEFT_BOTTOM,
                    TextAlign::Middle => egui::Align2::CENTER_BOTTOM,
                    TextAlign::End => egui::Align2::RIGHT_BOTTOM,
                };
                let size = ((*height as f32) * map.scale).clamp(8.0, 28.0);
                painter.text(map.to_px(*pos), align, text, egui::FontId::proportional(size), ink);
            }
            SheetPrimKind::Dim { a, b, offset, text } => {
                draw_dim(painter, map, *a, *b, *offset, text, ink);
            }
        }
    }
}

fn draw_dashed(painter: &egui::Painter, pts: &[egui::Pos2], color: Color32) {
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let len = a.distance(b);
        if len < 0.5 {
            continue;
        }
        let mut t = 0.0;
        while t < len {
            let end = (t + 6.0).min(len);
            painter.line_segment(
                [a.lerp(b, t / len), a.lerp(b, end / len)],
                egui::Stroke::new(0.8, color),
            );
            t += 10.0;
        }
    }
}

fn draw_dim(
    painter: &egui::Painter,
    map: &PaperMap,
    a: [f64; 2],
    b: [f64; 2],
    offset: f64,
    text: &str,
    ink: Color32,
) {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0].hypot(d[1]);
    let dir = if len > 1e-9 { [d[0] / len, d[1] / len] } else { [1.0, 0.0] };
    let n = [-dir[1], dir[0]];
    let at = |p: [f64; 2], side: f64| [p[0] + n[0] * side, p[1] + n[1] * side];
    let (a2, b2) = (at(a, offset), at(b, offset));
    let stroke = egui::Stroke::new(0.9, ink);
    for (s, e) in [(a, a2), (b, b2), (a2, b2)] {
        painter.line_segment([map.to_px(s), map.to_px(e)], stroke);
    }
    let mid = [(a2[0] + b2[0]) / 2.0, (a2[1] + b2[1]) / 2.0];
    painter.text(
        map.to_px(mid),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(12.0),
        ink,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_map_roundtrips_and_flips_y() {
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(420.0, 297.0));
        let map = PaperMap::new(rect, [420.0, 297.0]);
        assert_eq!(map.to_px([0.0, 0.0]), egui::pos2(0.0, 297.0));
        assert_eq!(map.to_px([420.0, 297.0]), egui::pos2(420.0, 0.0));
        let back = map.to_paper(map.to_px([123.0, 45.0]));
        assert!((back[0] - 123.0).abs() < 1e-4 && (back[1] - 45.0).abs() < 1e-4);
    }

    #[test]
    fn dim_text_uses_view_scale() {
        let mut sheet = Sheet {
            id: "s".into(), name: "圖".into(), paper: Paper::A3, landscape: true,
            scale_den: 50.0, title: String::new(), subtitle: String::new(),
            views: vec![SheetView { id: "v".into(), kind: SheetViewKind::Elevation { dir: SheetDir::Front }, pos: [0.0, 0.0], scale_den: Some(20.0) }],
            dims: Vec::new(),
        };
        let dim = SheetDim::new("v".into(), [0.0, 0.0], [120.0, 0.0], 8.0);
        assert_eq!(dim_text(&sheet, &dim), "2400");
        sheet.views[0].scale_den = None;
        assert_eq!(dim_text(&sheet, &dim), "6000");
    }
}
