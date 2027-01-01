//! 檔案開啟/存檔、匯入分流、匯出與單位對話框。

use doc::Doc;
use drawing123d_engine::direct::WorkerTask;
use eframe::egui;
use geom::sketch::sample_entity;
use geom::stl::{parse_stl_any, weld_mesh};
use geom::{ExportItem, LengthUnit, encode_mesh_b64, export_pairs, hash_bytes, hash_text};
use glam::Vec3;
use session::Command;
use std::path::PathBuf;
#[cfg(target_arch = "wasm32")]
use crate::web;
use crate::anim_export_ui::ExportFocus;
use super::state::{App, UnitDialogKind, UnitDialog, ImportKind, ExportKind, StepImportDialog, import_kind_of, export_kind_of};

impl App {
    pub(crate) fn open_d123(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    self.tr("dialog.filter.project").to_owned(),
                    &["d123", "json"],
                )
                .pick_file()
            else {
                return;
            };
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string());
            let shown = path.display().to_string();
            self.apply_open_d123_text(text, Some(path), &shown);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.last_ctx.clone() {
            let filter = self.tr("dialog.filter.project").to_owned();
            web::pick_file(ctx, filter, vec!["d123", "json"], |name, bytes| {
                web::WebAction::OpenD123 { name, bytes }
            });
        }
    }

    pub(crate) fn apply_open_d123_text(
        &mut self,
        text: Result<String, String>,
        path: Option<PathBuf>,
        shown: &str,
    ) {
        // 零件編輯中原文件收起來了，開檔會把新文件載進編輯場景，先擋下
        // （選檔是非同步的，可能在進入編輯後才回來）
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            self.set_err(self.tr("err.shared.edit_busy").to_owned());
            return;
        }
        match text.and_then(|s| Doc::parse_project_json(&s)) {
            Ok(data) => {
                let fixed = self.load_doc_data(data);
                self.session.history.clear();
                self.session.selection.clear();
                // 有換號就視為未存檔，讓使用者能把修正寫回去
                self.session.dirty = fixed > 0;
                self.file.current_file = path;
                self.pending_fit = true;
                self.scenes_reset();
                self.home_if_empty();
                self.doc_rev = self.doc_rev.wrapping_add(1);
                // 開檔以檔案內的 display_unit 為準；遞增 unit_rev 讓各面板
                // buffer 以該單位重填，不被 App 預設覆蓋。
                self.unit_rev = self.unit_rev.wrapping_add(1);
                self.snap.grid_buf = self.unit().format_mm(self.snap.cfg.grid_step_mm);
                self.gizmo.cancel();
                let note = if fixed > 0 {
                    self.tr_args("msg.file.fixed_ids", &[("count", &fixed.to_string())])
                } else {
                    String::new()
                };
                self.set_ok(self.tr_args("msg.file.opened", &[("path", shown), ("note", &note)]));
            }
            Err(e) => self.set_err(self.tr_args("err.file.open_failed", &[("e", &e.to_string())])),
        }
    }

    pub(crate) fn save_d123(&mut self, save_as: bool) -> Result<bool, String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = save_as;
            let file_name = self
                .file.current_file
                .as_deref()
                .and_then(|p| p.file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("untitled.d123")
                .to_owned();
            let json = self
                .session
                .home()
                .to_project_json()
                .map_err(|e| self.tr_args("err.file.save_failed", &[("e", &e.to_string())]))?;
            // 先開儲存視窗命名再寫入（不支援的瀏覽器跳命名對話框
            // 後下載）；非同步完成經 WebAction 回報，Ok(false) 表示
            // 已啟動存檔、尚未完成（未存提示靠 pending_after_save 接續）
            match self.last_ctx.clone() {
                Some(ctx) => {
                    web::save_bytes(ctx, file_name, json.into_bytes(), true, None);
                    return Ok(false);
                }
                None => {
                    web::download_bytes(&file_name, json.as_bytes());
                    self.session.dirty = false;
                    self.set_ok(self.tr_args("msg.file.saved", &[("path", &file_name)]));
                    return Ok(true);
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = if let Some(path) = self.file.current_file.as_ref().filter(|_| !save_as) {
                path.clone()
            } else {
                let file_name = self
                    .file.current_file
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .and_then(|name| name.to_str())
                    .unwrap_or("untitled.d123");
                let Some(p) = rfd::FileDialog::new()
                    .add_filter(self.tr("dialog.filter.project").to_owned(), &["d123"])
                    .set_file_name(file_name)
                    .save_file()
                else {
                    return Ok(false);
                };
                p
            };
            self.session
                .home()
                .to_project_json()
                .and_then(|json| std::fs::write(&path, json).map_err(|e| e.to_string()))
                .map_err(|e| self.tr_args("err.file.save_failed", &[("e", &e.to_string())]))?;
            self.session.dirty = false;
            self.set_ok(self.tr_args("msg.file.saved", &[("path", &path.display().to_string())]));
            self.file.current_file = Some(path);
            Ok(true)
        }
    }

    /// 統一「匯入…」（0.30.6）：一個選檔對話框，格式下拉選或直接選檔，
    /// 依副檔名自動走既有流程（STL 問單位、STEP 分流一般／組裝、
    /// .123dx、2D SVG／DXF、GLB、SketchUp SKP）。rfd 不回傳所選 filter，故一律以
    /// 副檔名判斷；STEP 兩種模式同副檔名，選檔後開分流對話框。
    /// 統一匯入入口：依副檔名分流（STEP 再分一般/組裝），
    /// 舊的個別入口保留，姊妹流程不要只改一邊。
    pub(crate) fn import_any(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    self.tr("dialog.filter.all_import").to_owned(),
                    &["stl", "step", "stp", "123dx", "svg", "dxf", "glb", "skp"],
                )
                .add_filter(self.tr("dialog.filter.stl").to_owned(), &["stl"])
                .add_filter(self.tr("dialog.filter.step").to_owned(), &["step", "stp"])
                .add_filter(self.tr("dialog.filter.dx123").to_owned(), &["123dx"])
                .add_filter(
                    self.tr("dialog.import2d.filter").to_owned(),
                    &["svg", "dxf"],
                )
                .add_filter(self.tr("dialog.filter.glb").to_owned(), &["glb"])
                .add_filter(self.tr("dialog.filter.skp").to_owned(), &["skp"])
                .pick_file()
            else {
                return;
            };
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    self.set_err(self.tr_args("err.import.read_failed", &[("e", &e.to_string())]));
                    return;
                }
            };
            let file = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("import")
                .to_owned();
            let shown = path.display().to_string();
            self.apply_import_any_bytes(&file, &bytes, Some(shown));
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.last_ctx.clone() {
            let filters = vec![
                (
                    self.tr("dialog.filter.all_import").to_owned(),
                    vec!["stl", "step", "stp", "123dx", "svg", "dxf", "glb", "skp"],
                ),
                (self.tr("dialog.filter.stl").to_owned(), vec!["stl"]),
                (
                    self.tr("dialog.filter.step").to_owned(),
                    vec!["step", "stp"],
                ),
                (self.tr("dialog.filter.dx123").to_owned(), vec!["123dx"]),
                (
                    self.tr("dialog.import2d.filter").to_owned(),
                    vec!["svg", "dxf"],
                ),
                (self.tr("dialog.filter.glb").to_owned(), vec!["glb"]),
                (self.tr("dialog.filter.skp").to_owned(), vec!["skp"]),
            ];
            web::pick_file_multi(ctx, filters, |name, bytes| web::WebAction::ImportAny {
                name,
                bytes,
            });
        }
    }

    /// 統一匯入選到的檔案進來：依副檔名分流到既有流程。
    /// `path` 桌面版為完整路徑（STEP 組裝 source_path 用），WASM 為 None。
    pub(crate) fn apply_import_any_bytes(
        &mut self,
        file: &str,
        bytes: &[u8],
        path: Option<String>,
    ) {
        let stem = std::path::Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file)
            .to_owned();
        match import_kind_of(file) {
            Some(ImportKind::Stl) => {
                // STL 不宣告單位：選檔後先選假設單位（預設上次選擇）
                self.io.unit_dialog = Some(UnitDialog {
                    kind: UnitDialogKind::ImportStl,
                    unit: self.io.stl_import_unit,
                    path: None,
                    pending_stl: Some((stem, bytes.to_vec())),
                });
            }
            Some(ImportKind::Step) => {
                self.io.step_import_dialog = Some(StepImportDialog {
                    file: file.to_owned(),
                    bytes: bytes.to_vec(),
                    path,
                    assembly: false,
                });
            }
            Some(ImportKind::Dx123) => {
                self.worker.submit(WorkerTask::Import123dx {
                    file: file.to_owned(),
                    base: stem,
                    bytes: bytes.to_vec(),
                });
                self.set_ok(self.tr("msg.import.dx123_running").to_owned());
            }
            Some(ImportKind::Vector2d) => self.apply_import_2d_bytes(file, bytes),
            Some(ImportKind::Glb) => self.apply_import_glb_bytes(&stem, bytes),
            Some(ImportKind::Skp) => self.apply_import_skp_bytes(&stem, bytes),
            None => {
                self.set_err(self.tr_args("err.import.unsupported", &[("file", file)]));
            }
        }
    }

    /// STEP 一般／組裝分流對話框（Enter 確定、Esc 取消）。
    pub(crate) fn step_import_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.io.step_import_dialog else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = &self.i18n;
        egui::Modal::new(egui::Id::unique("step_import_dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.step_import.title"))
                    .strong()
                    .size(15.0),
            );
            ui.label(
                egui::RichText::new(i18n.t_args("dialog.step_import.prompt", &[("file", &d.file)]))
                    .size(12.0),
            );
            ui.add_space(4.0);
            ui.radio_value(&mut d.assembly, false, i18n.t("dialog.step_import.general"));
            ui.indent("step_general", |ui| {
                ui.label(
                    egui::RichText::new(i18n.t("dialog.step_import.general_sub"))
                        .size(11.0)
                        .color(ui_kit::LIGHT_CAD.muted),
                );
            });
            ui.radio_value(&mut d.assembly, true, i18n.t("dialog.step_import.assembly"));
            ui.indent("step_assembly", |ui| {
                ui.label(
                    egui::RichText::new(i18n.t("dialog.step_import.assembly_sub"))
                        .size(11.0)
                        .color(ui_kit::LIGHT_CAD.muted),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.button(i18n.t("dialog.confirm.ok")).clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if cancel {
            self.io.step_import_dialog = None;
        } else if confirm && let Some(d) = self.io.step_import_dialog.take() {
            if d.assembly {
                self.apply_assembly_step_bytes(&d.file, &d.bytes, d.path, None);
            } else {
                let stem = std::path::Path::new(&d.file)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&d.file)
                    .to_owned();
                self.apply_import_step_bytes(&stem, &d.bytes);
            }
        }
    }

    pub(crate) fn apply_import_stl_bytes(&mut self, name: &str, bytes: &[u8]) {
        let mut tris = match parse_stl_any(bytes) {
            Ok(t) => t,
            Err(e) => {
                self.set_err(e);
                return;
            }
        };
        // 假設單位換算成 mm 後再焊接
        geom::stl::scale_tris_to_mm(&mut tris, self.io.stl_import_unit);
        let welded = weld_mesh(&tris, 1e-4);
        let data = encode_mesh_b64(&welded);
        let hash = hash_bytes(bytes);
        self.exec(Command::AddMesh {
            data,
            hash,
            name: name.to_owned(),
        });
        self.pending_fit = true;
    }

    pub(crate) fn apply_import_step_bytes(&mut self, name: &str, bytes: &[u8]) {
        if self.assembly.pending.is_some() || self.io.step_parsing {
            self.set_ok(self.tr("msg.import.step_parsing").to_owned());
            return;
        }
        self.io.step_parsing = true;
        let text = String::from_utf8_lossy(bytes).into_owned();
        let hash = hash_text(&text);
        self.worker.submit(WorkerTask::ImportStep {
            name: name.to_owned(),
            text,
            hash,
        });
        self.set_ok(self.tr("msg.import.step_parsing").to_owned());
    }

    pub(crate) fn apply_import_glb_bytes(&mut self, name: &str, bytes: &[u8]) {
        match geom::glb::parse_glb(bytes, name) {
            Ok(import) => {
                self.exec(Command::ImportGlb { import });
                self.pending_fit = true;
            }
            Err(e) => self.set_err(self.tr_args("err.import.glb_failed", &[("e", &e)])),
        }
    }

    /// 匯出物件清單（0.29.0）：帶名稱／顏色／材質，供 3MF/GLB；
    /// 選取非空時只匯出選取，隱藏物件由 flatten(false) 排除。
    pub(crate) fn export_items(&self) -> Vec<ExportItem> {
        let sel = &self.session.selection;
        self.session
            .doc
            .flatten(false)
            .into_iter()
            .filter(|s| sel.is_empty() || sel.iter().any(|id| id == s.top_id || id == s.id))
            .map(|s| {
                let custom = self.session.doc.resolve_custom(s.mat).cloned();
                let textures =
                    geom::referenced_textures(&self.session.doc.textures, custom.as_ref());
                ExportItem {
                    name: s.name.clone().into_owned(),
                    world: s.world.to_cols_array(),
                    geom: s.geom.clone().into_owned(),
                    color: s.color.clone().into_owned(),
                    mat: s.mat.cloned(),
                    custom,
                    textures,
                    paints: self.session.doc.export_paints(s.paints),
                }
            })
            .collect()
    }

    pub(crate) fn export_2d_view_with_unit(&mut self, dxf: bool, unit: LengthUnit, path: Option<PathBuf>) {
        let kind = if dxf { "DXF" } else { "SVG" };
        let sel = &self.session.selection;
        let picked =
            |top: &str, id: &str| sel.is_empty() || sel.iter().any(|s| s == top || s == id);
        let solids = export_pairs(&self.export_items());
        let sketches: Vec<geom::view2d::ViewSketch> = self
            .session
            .doc
            .sketches(false)
            .into_iter()
            .filter(|s| picked(s.top_id, &s.node.id))
            .filter_map(|s| {
                let polylines: Vec<Vec<geom::Vec2>> = match &s.node.face_contours {
                    Some(cs) => cs
                        .iter()
                        .filter(|c| c.len() >= 2)
                        .map(|c| c.iter().copied().chain(std::iter::once(c[0])).collect())
                        .collect(),
                    None => s
                        .node
                        .entities
                        .iter()
                        .map(|e| sample_entity(e, 64))
                        .filter(|p| p.len() >= 2)
                        .collect(),
                };
                (!polylines.is_empty()).then(|| geom::view2d::ViewSketch {
                    polylines,
                    world: s.world.to_cols_array(),
                })
            })
            .collect();
        if solids.is_empty() && sketches.is_empty() {
            self.set_err(self.tr("err.export.no_2d").to_owned());
            return;
        }
        let Some(path) = self.export_path(
            path,
            if dxf {
                ExportKind::Dxf
            } else {
                ExportKind::Svg
            },
        ) else {
            return;
        };
        // 與 view_matrix 相同的相機座標
        let (pos, target) = (self.camera.pos, self.camera.target);
        let (_, u, _) = self.camera.axes();
        let v = |p: Vec3| [f64::from(p.x), f64::from(p.y), f64::from(p.z)];
        let cam = (v(pos), v(target), v(u));
        self.worker.submit(WorkerTask::Export2dView {
            path,
            dxf,
            unit,
            solids,
            sketches,
            cam,
        });
        self.set_ok(self.tr_args("msg.export.view_2d_running", &[("kind", &kind.to_string())]));
    }

    /// 統一「匯出…」（0.30.6）：桌面版在存檔對話框下拉選格式，依所選
    /// 副檔名走既有流程（STL／STEP／2D SVG／DXF／3MF／GLB，選取物件
    /// 語意與單位對話框不變）；WASM 沒有先行存檔對話框，先開格式
    /// 選擇對話框，產生後再走既有儲存視窗命名。
    pub(crate) fn export_any(&mut self) {
        if self.export_items().is_empty() && self.session.doc.sketches(false).is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(self.tr("dialog.filter.stl").to_owned(), &["stl"])
                .add_filter(self.tr("dialog.filter.step").to_owned(), &["step", "stp"])
                .add_filter(self.tr("dialog.filter.3mf").to_owned(), &["3mf"])
                .add_filter(self.tr("dialog.filter.glb").to_owned(), &["glb"])
                .add_filter(self.tr("dialog.filter.html").to_owned(), &["html", "htm"])
                .add_filter(self.tr("dialog.filter.bevy").to_owned(), &["zip"])
                .add_filter(
                    self.tr_args("dialog.filter.vector_2d", &[("kind", "SVG")]),
                    &["svg"],
                )
                .add_filter(
                    self.tr_args("dialog.filter.vector_2d", &[("kind", "DXF")]),
                    &["dxf"],
                )
                .set_file_name("model.stl")
                .save_file()
            else {
                return;
            };
            let file = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_owned();
            match export_kind_of(&file) {
                Some(kind) => self.export_as(kind, Some(path)),
                None => {
                    self.set_err(self.tr_args("err.export.bad_ext", &[("file", &file)]));
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.io.export_format_dialog = Some(self.io.last_export_kind);
        }
    }

    /// 依格式走既有匯出流程。`path` 為統一匯出已選好的路徑；
    /// `None` 是快捷鍵／情境列舊入口，之後再開單格式存檔對話框
    /// （WASM 用預設檔名，儲存視窗再命名）。
    pub(crate) fn export_as(&mut self, kind: ExportKind, path: Option<PathBuf>) {
        self.io.last_export_kind = kind;
        match kind {
            ExportKind::Stl => {
                // STL 不宣告單位：匯出前選單位（預設 mm 給切片軟體）
                self.io.unit_dialog = Some(UnitDialog {
                    kind: UnitDialogKind::ExportStl,
                    unit: self.io.stl_export_unit,
                    path,
                    pending_stl: None,
                });
            }
            ExportKind::Svg | ExportKind::Dxf => {
                let dxf = kind == ExportKind::Dxf;
                // 預設跟隨文件顯示單位；SVG 只支援 mm/cm/in，不支援時預選 mm
                let display = self.unit();
                let unit = if !dxf && !display.svg_supported() {
                    LengthUnit::Mm
                } else {
                    display
                };
                self.io.unit_dialog = Some(UnitDialog {
                    kind: if dxf {
                        UnitDialogKind::ExportDxf
                    } else {
                        UnitDialogKind::ExportSvg
                    },
                    unit,
                    path,
                    pending_stl: None,
                });
            }
            ExportKind::Step => self.export_step_to(path),
            ExportKind::ThreeMf => self.export_3mf_to(path),
            ExportKind::Glb => self.export_glb_to(path),
            ExportKind::Html => self.open_anim_export(true, path),
            ExportKind::Bevy => self.open_anim_export_for(true, path, ExportFocus::Bevy),
        }
    }

    /// WASM 統一匯出的格式選擇對話框（Enter 確定、Esc 取消）。
    pub(crate) fn export_format_dialog_ui(&mut self, ctx: &egui::Context) {
        let scene_note = super::export_scene_note(&self.i18n, &self.session.doc);
        let Some(kind) = &mut self.io.export_format_dialog else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = &self.i18n;
        egui::Modal::new(egui::Id::unique("export_format_dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.export_format.title"))
                    .strong()
                    .size(15.0),
            );
            ui.label(
                egui::RichText::new(i18n.t("dialog.export_format.note"))
                    .size(11.5)
                    .color(ui_kit::LIGHT_CAD.muted),
            );
            if let Some(note) = scene_note {
                ui.label(note);
            }
            ui.add_space(4.0);
            for (k, label) in [
                (ExportKind::Stl, "dialog.export_format.stl"),
                (ExportKind::Step, "dialog.export_format.step"),
                (ExportKind::ThreeMf, "dialog.export_format.3mf"),
                (ExportKind::Glb, "dialog.export_format.glb"),
                (ExportKind::Html, "dialog.export_format.html"),
                (ExportKind::Bevy, "dialog.export_format.bevy"),
                (ExportKind::Svg, "dialog.export_format.svg"),
                (ExportKind::Dxf, "dialog.export_format.dxf"),
            ] {
                ui.radio_value(kind, k, i18n.t(label));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.button(i18n.t("dialog.confirm.ok")).clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if cancel {
            self.io.export_format_dialog = None;
        } else if confirm && let Some(kind) = self.io.export_format_dialog.take() {
            self.export_as(kind, None);
        }
    }

    /// 快捷鍵 Ctrl/Cmd+E：直接匯出 STL（舊入口保留）。
    pub(crate) fn export_stl(&mut self) {
        self.export_as(ExportKind::Stl, None);
    }

    pub(crate) fn export_stl_with_unit(&mut self, unit: LengthUnit, path: Option<PathBuf>) {
        self.io.stl_export_unit = unit;
        let items = self.export_items();
        if items.is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        let Some(path) = self.export_path(path, ExportKind::Stl) else {
            return;
        };
        self.worker.submit(WorkerTask::ExportStl {
            path,
            items: export_pairs(&items),
            linear: 0.1,
            unit,
        });
        self.set_ok(self.tr("msg.export.stl_running").to_owned());
    }

    pub(crate) fn export_step_to(&mut self, path: Option<PathBuf>) {
        let items = self.export_items();
        if items.is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        let Some(path) = self.export_path(path, ExportKind::Step) else {
            return;
        };
        self.worker.submit(WorkerTask::ExportStep {
            path,
            items: export_pairs(&items),
        });
        self.set_ok(self.tr("msg.export.step_running").to_owned());
    }

    /// 情境列「匯出 3MF」直接入口（舊功能保留）。
    pub(crate) fn export_3mf(&mut self) {
        self.export_as(ExportKind::ThreeMf, None);
    }

    /// 匯出 3MF（0.29.0，取代舊「3D 列印」）：多物件＋名稱＋顏色，
    /// mm 已宣告故無單位對話框；精度沿用列印的 0.05（比 STL 匯出細）。
    pub(crate) fn export_3mf_to(&mut self, path: Option<PathBuf>) {
        let items = self.export_items();
        if items.is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        let Some(path) = self.export_path(path, ExportKind::ThreeMf) else {
            return;
        };
        self.worker.submit(WorkerTask::Export3mf {
            path,
            items,
            linear: 0.05,
        });
        self.set_ok(self.tr("msg.export.3mf_running").to_owned());
    }

    /// 匯出 GLB：文件有動畫段落時先問要放哪些段落（全部取消＝靜態）。
    pub(crate) fn export_glb_to(&mut self, path: Option<PathBuf>) {
        if self.session.doc.anim_clips.is_empty() {
            self.export_glb_static(path);
        } else {
            self.open_anim_export(false, path);
        }
    }

    /// 匯出靜態 GLB（0.29.0）：多物件＋名稱＋PBR 材質，glTF 固定公尺 Y-up
    /// 故無單位對話框；精度 0.1（比照 STL 匯出）。
    pub(crate) fn export_glb_static(&mut self, path: Option<PathBuf>) {
        let items = self.export_items();
        if items.is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        let Some(path) = self.export_path(path, ExportKind::Glb) else {
            return;
        };
        self.worker.submit(WorkerTask::ExportGlb {
            path,
            items,
            linear: 0.1,
        });
        self.set_ok(self.tr("msg.export.glb_running").to_owned());
    }

    /// 決定匯出路徑：統一匯出已選好就用它；舊入口桌面版開單格式
    /// 存檔對話框，WASM 用預設檔名（完成後儲存視窗再命名）。
    pub(crate) fn export_path(&mut self, path: Option<PathBuf>, kind: ExportKind) -> Option<PathBuf> {
        if let Some(path) = path {
            return Some(path);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut dialog = rfd::FileDialog::new().set_file_name(kind.default_file_name());
            dialog = match kind {
                ExportKind::Stl => {
                    dialog.add_filter(self.tr("dialog.filter.stl").to_owned(), &["stl"])
                }
                ExportKind::Step => {
                    dialog.add_filter(self.tr("dialog.filter.step").to_owned(), &["step", "stp"])
                }
                ExportKind::ThreeMf => {
                    dialog.add_filter(self.tr("dialog.filter.3mf").to_owned(), &["3mf"])
                }
                ExportKind::Glb => {
                    dialog.add_filter(self.tr("dialog.filter.glb").to_owned(), &["glb"])
                }
                ExportKind::Html => {
                    dialog.add_filter(self.tr("dialog.filter.html").to_owned(), &["html", "htm"])
                }
                ExportKind::Bevy => dialog.add_filter(self.tr("dialog.filter.bevy").to_owned(), &["zip"]),
                ExportKind::Svg => dialog.add_filter(
                    self.tr_args("dialog.filter.vector_2d", &[("kind", "SVG")]),
                    &["svg"],
                ),
                ExportKind::Dxf => dialog.add_filter(
                    self.tr_args("dialog.filter.vector_2d", &[("kind", "DXF")]),
                    &["dxf"],
                ),
            };
            dialog.save_file()
        }
        #[cfg(target_arch = "wasm32")]
        {
            Some(PathBuf::from(kind.default_file_name()))
        }
    }

    pub(crate) fn unit_dialog_ui(&mut self, ctx: &egui::Context) {
        let display = self.unit();
        let Some(d) = &mut self.io.unit_dialog else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let (title_key, note_key) = match d.kind {
            UnitDialogKind::ImportStl => {
                ("dialog.unit.import_stl_title", "dialog.unit.import_note")
            }
            UnitDialogKind::ExportStl => {
                ("dialog.unit.export_stl_title", "dialog.unit.export_note")
            }
            UnitDialogKind::ExportSvg => ("dialog.unit.export_svg_title", "dialog.unit.svg_note"),
            UnitDialogKind::ExportDxf => {
                ("dialog.unit.export_dxf_title", "dialog.unit.export_note")
            }
        };
        // 選項：STL 匯出給 mm／顯示單位／m（Web）／in；SVG 只給 mm/cm/in；其餘全給
        let options: Vec<LengthUnit> = match d.kind {
            UnitDialogKind::ExportStl => {
                let mut v: Vec<LengthUnit> = Vec::new();
                for u in [LengthUnit::Mm, display, LengthUnit::M, LengthUnit::In] {
                    if !v.contains(&u) {
                        v.push(u);
                    }
                }
                v
            }
            UnitDialogKind::ExportSvg => vec![LengthUnit::Mm, LengthUnit::Cm, LengthUnit::In],
            _ => LengthUnit::ALL.to_vec(),
        };
        let i18n = &self.i18n;
        egui::Modal::new(egui::Id::unique("unit_dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(egui::RichText::new(i18n.t(title_key)).strong().size(15.0));
            ui.label(
                egui::RichText::new(i18n.t(note_key))
                    .size(11.5)
                    .color(ui_kit::LIGHT_CAD.muted),
            );
            ui.add_space(4.0);
            for unit in &options {
                let mut label = unit.code().to_owned();
                if *unit == display && d.kind != UnitDialogKind::ImportStl {
                    label.push_str(i18n.t("dialog.unit.display_suffix"));
                }
                if *unit == LengthUnit::M && d.kind == UnitDialogKind::ExportStl {
                    label.push_str(i18n.t("dialog.unit.web_suffix"));
                }
                ui.radio_value(&mut d.unit, *unit, label);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.button(i18n.t("dialog.confirm.ok")).clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if cancel {
            self.io.unit_dialog = None;
        } else if confirm {
            if let Some(d) = self.io.unit_dialog.take() {
                match d.kind {
                    UnitDialogKind::ImportStl => {
                        self.io.stl_import_unit = d.unit;
                        if let Some((name, bytes)) = d.pending_stl {
                            self.apply_import_stl_bytes(&name, &bytes);
                        }
                    }
                    UnitDialogKind::ExportStl => self.export_stl_with_unit(d.unit, d.path),
                    UnitDialogKind::ExportSvg => {
                        self.export_2d_view_with_unit(false, d.unit, d.path)
                    }
                    UnitDialogKind::ExportDxf => {
                        self.export_2d_view_with_unit(true, d.unit, d.path)
                    }
                }
            }
        }
    }

}
