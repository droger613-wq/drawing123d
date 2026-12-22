//! 0.31.0 個人材質庫：管理介面、匯入（JPG／PNG／PBR 貼圖組）、本機存放。
//!
//! - 材質庫存在本機，所有檔案共用：桌面版是設定資料夾下的
//!   `material_library.json`，網頁版是瀏覽器 IndexedDB（見 `web.rs`）。
//!   資料模型與匯入邏輯在 `geom::material_lib`，這裡只有介面與存放。
//! - 套用：把材質庫項目（定義＋貼圖）以 `Command::UpsertCustomMaterial`
//!   複製進文件並套到選取物體；檔案因此自帶材質，存檔時只帶仍被物體
//!   用到的自訂材質（`Doc::used_custom_material_data`），在別台電腦打開
//!   照樣看得到，視窗的「這個檔案的材質」可一鍵加入那台的材質庫。
//! - 編輯材質庫項目時，若目前文件也有同 id 的定義，一併更新（全部
//!   套用的物體跟著變，比照零件庫「改定義全更新」）。
//! - 匯入：選檔（可多選、可 zip）→ 依檔名自動配槽 → 顯示每張圖的
//!   尺寸與解析度建議 → 確認後縮圖／打包、存進材質庫，有選取時可順便套用。
//!
//! 網頁版的材質庫要等 IndexedDB 讀回來才能改（`loaded`），避免以空庫
//! 蓋掉已存的資料。

use doc::Doc;
use i18n::I18n;
use crate::library_panel::{DefBadge, DefButton, DefEvent, DefRow, DefTexts, DefView};
use crate::mat_import_preview::{Candidate, ImportPreview, PreviewInputs, VIEW_PT};
use eframe::egui::{self, RichText};
use geom::material_lib::{
    self, ImportImage, ImportOptions, LibraryMaterial, MaterialLibrary, PbrSlot, ResolutionAdvice,
    SIZE_CHOICES,
};
use geom::material_preview::PreviewShape;
use session::Command;
use std::collections::HashMap;
use ui_kit::LIGHT_CAD;

mod window;
mod import_dialog;
pub(crate) use import_dialog::import_preview_live;

/// 材質庫檔（匯出／合併）副檔名。
pub(crate) const LIBRARY_EXT: &str = geom::material_lib::LIBRARY_EXT;

/// 解析度提醒的琥珀色（主題沒有警告色）。
const WARN: egui::Color32 = egui::Color32::from_rgb(180, 110, 20);

#[derive(Default)]
pub(crate) struct MaterialLibraryState {
    /// 材質庫視窗是否開著。
    pub(crate) open: bool,
    pub(crate) lib: MaterialLibrary,
    /// 已從本機讀回（網頁版非同步；沒讀回前不可修改）。
    pub(crate) loaded: bool,
    /// 網頁版讀取中。
    loading: bool,
    /// 桌面版讀取失敗（檔案壞掉）時不覆寫，避免毀掉原檔。
    load_failed: bool,
    search: String,
    file_search: String,
    edit: Option<EditDialog>,
    import: Option<ImportDialog>,
    confirm_delete: Option<String>,
    /// 底色貼圖縮圖快取（材質 id → 縮圖）。
    thumbs: HashMap<String, Option<egui::TextureHandle>>,
}

struct EditDialog {
    id: String,
    name: String,
    color_hex: String,
    metallic: f32,
    roughness: f32,
    clearcoat: f32,
    scale_mm: f32,
}

struct ImportFile {
    name: String,
    bytes: Vec<u8>,
    size: (u32, u32),
    slot: PbrSlot,
}

/// GLB 裡找到的材質（匯入對話框可勾選要收哪些）。
struct GlbEntry {
    file: String,
    item: LibraryMaterial,
    largest: Option<(u32, u32)>,
    keep: bool,
}

struct ImportDialog {
    files: Vec<ImportFile>,
    glb: Vec<GlbEntry>,
    name: String,
    /// 最長邊上限（0＝保留原圖）。
    max_dim: u32,
    advice: Option<ResolutionAdvice>,
    scale_mm: f32,
    apply_to_selection: bool,
    skipped: usize,
    error: Option<String>,
    /// 0.31.2 即時預覽（球／方塊，選取物體跟著變）。
    preview: ImportPreview,
}

impl ImportDialog {
    fn used_sizes(&self) -> Vec<(u32, u32)> {
        self.files
            .iter()
            .filter(|f| f.slot.is_used())
            .map(|f| f.size)
            .chain(self.glb.iter().filter(|g| g.keep).filter_map(|g| g.largest))
            .collect()
    }

    fn refresh_advice(&mut self) {
        self.advice = material_lib::set_advice(&self.used_sizes());
    }
}

fn human_bytes(n: usize) -> String {
    if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

// ───── 本機存放（桌面）─────

#[cfg(not(target_arch = "wasm32"))]
fn library_file() -> Option<std::path::PathBuf> {
    geom::app_dirs::material_library_file(crate::platform::current_os(), |k| std::env::var_os(k))
}

#[cfg(not(target_arch = "wasm32"))]
fn read_library_file(path: &std::path::Path) -> Result<MaterialLibrary, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => MaterialLibrary::from_json(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(MaterialLibrary::default()),
        Err(e) => Err(e.to_string()),
    }
}

/// 先寫暫存檔再改名，寫到一半當掉也不會留下半個檔。
#[cfg(not(target_arch = "wasm32"))]
fn write_library_file(path: &std::path::Path, json: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// 材質庫唯讀 core：文件、選取、語系（網頁版另加 egui context，
/// IndexedDB 與選檔回呼要用）。領域不碰 App 其他欄位。
pub(crate) struct MatlibCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) selection: &'a [String],
    pub(crate) i18n: &'a I18n,
    #[cfg(target_arch = "wasm32")]
    pub(crate) last_ctx: Option<egui::Context>,
}

/// 材質庫出口：狀態列與文件指令由 adapter 依佇列順序執行，
/// 套用/編輯同步文件的單筆 Undo 不變。
pub(crate) enum MatlibExit {
    SetOk(String),
    SetErr(String),
    Exec(Command),
}

pub(crate) struct MatlibCtx<'a> {
    pub(crate) state: &'a mut MaterialLibraryState,
    pub(crate) core: MatlibCore<'a>,
    pub(crate) exits: &'a mut Vec<MatlibExit>,
}

impl<'a> MatlibCtx<'a> {
    fn doc(&self) -> &'a Doc {
        self.core.doc
    }
    fn selection(&self) -> &'a [String] {
        self.core.selection
    }
    fn tr(&self, key: &'a str) -> &'a str {
        self.core.i18n.t(key)
    }
    fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }
    fn set_ok(&mut self, msg: impl Into<String>) {
        self.exits.push(MatlibExit::SetOk(msg.into()));
    }
    fn set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(MatlibExit::SetErr(msg.into()));
    }
    fn exec(&mut self, cmd: Command) {
        self.exits.push(MatlibExit::Exec(cmd));
    }
}

// 為什麼出口佇列：匯入/匯出/合併會開系統選檔對話框，狀態列與
// 文件指令排進佇列依原順序在 adapter 執行，先後關係不因分段改變。
impl<'a> MatlibCtx<'a> {
    /// 第一次需要材質庫時讀進來（桌面同步、網頁非同步）。
    pub(crate) fn ensure_material_library(&mut self) {
        if self.state.loaded || self.state.loading || self.state.load_failed {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = library_file() else {
                // 找不到設定資料夾：只能用記憶體裡的空庫
                self.state.loaded = true;
                return;
            };
            match read_library_file(&path) {
                Ok(lib) => {
                    self.state.lib = lib;
                    self.state.loaded = true;
                }
                Err(e) => {
                    self.state.load_failed = true;
                    self.set_err(self.tr_args("err.matlib.load", &[("error", &e)]));
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.core.last_ctx.clone() {
            self.state.loading = true;
            crate::web::load_material_library(ctx);
        }
    }

    /// 網頁版 IndexedDB 讀回。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn material_library_loaded(&mut self, result: Result<Option<String>, String>) {
        self.state.loading = false;
        match result {
            Ok(None) => {
                self.state.loaded = true;
                if !self.state.lib.materials.is_empty() {
                    self.save_material_library();
                }
            }
            Ok(Some(text)) => match MaterialLibrary::from_json(&text) {
                Ok(lib) => {
                    // 讀回前就匯入的材質（匯入不等讀取）合併進來再存
                    let pending = std::mem::replace(&mut self.state.lib, lib);
                    let had_pending = !pending.materials.is_empty();
                    self.state.lib.merge(pending);
                    self.state.loaded = true;
                    if had_pending {
                        self.save_material_library();
                    }
                }
                Err(e) => {
                    self.state.load_failed = true;
                    self.set_err(self.tr_args("err.matlib.load", &[("error", &e)]));
                }
            },
            Err(e) => {
                self.state.load_failed = true;
                self.set_err(self.tr_args("err.matlib.load", &[("error", &e)]));
            }
        }
    }

    /// 把目前材質庫寫回本機。
    fn save_material_library(&mut self) {
        if !self.state.loaded {
            return;
        }
        let json = match self.state.lib.to_json() {
            Ok(j) => j,
            Err(e) => {
                self.set_err(self.tr_args("err.matlib.save", &[("error", &e)]));
                return;
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = library_file() {
            if let Err(e) = write_library_file(&path, &json) {
                self.set_err(self.tr_args("err.matlib.save", &[("error", &e)]));
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.core.last_ctx.clone() {
            crate::web::save_material_library(ctx, json);
        }
    }

    fn matlib_can_edit(&self) -> bool {
        self.state.loaded
    }

    /// 把材質庫項目複製進文件並套用到選取（選取空時只複製定義）。
    pub(crate) fn apply_library_material(&mut self, id: &str, to_selection: bool) {
        let Some(item) = self.state.lib.get(id).cloned() else {
            return;
        };
        let apply_ids = if to_selection {
            self.selection().to_vec()
        } else {
            Vec::new()
        };
        self.exec(Command::UpsertCustomMaterial {
            material: item.material,
            textures: item.textures,
            apply_ids,
        });
    }

    /// 文件裡的自訂材質加入材質庫。
    fn add_doc_material_to_library(&mut self, id: &str) {
        if !self.matlib_can_edit() {
            return;
        }
        let Some(m) = self.doc().custom_material(id) else {
            return;
        };
        let item = material_lib::library_item_from(m, &self.doc().textures);
        let name = item.material.name.clone();
        self.state.lib.upsert(item);
        self.state.thumbs.remove(id);
        self.save_material_library();
        self.set_ok(self.tr_args("msg.matlib.added", &[("name", &name)]));
    }

    /// 「匯入材質…」：桌面 rfd 多選、網頁 pick_files。
    pub(crate) fn pick_material_import_files(&mut self) {
        self.ensure_material_library();
        let filter = self.tr("dialog.mat_import.filter").to_owned();
        let exts = vec!["png", "jpg", "jpeg", "glb", "zip"];
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(paths) = rfd::FileDialog::new()
                .add_filter(filter, &exts)
                .pick_files()
            else {
                return;
            };
            let mut files = Vec::new();
            for p in paths {
                match std::fs::read(&p) {
                    Ok(bytes) => {
                        let name = p
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("texture")
                            .to_owned();
                        files.push((name, bytes));
                    }
                    Err(e) => {
                        self.set_err(e.to_string());
                        return;
                    }
                }
            }
            self.start_material_import(files);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.core.last_ctx.clone() {
            crate::web::pick_files(ctx, filter, exts, |files| {
                crate::web::WebAction::ImportMaterialFiles { files }
            });
        }
    }

    /// 選好檔案：展開 zip、讀尺寸、自動配槽、取出 GLB 內的材質，
    /// 開匯入對話框（解析度建議）。
    pub(crate) fn start_material_import(&mut self, files: Vec<(String, Vec<u8>)>) {
        let expanded = match material_lib::expand_import_files(files) {
            Ok(v) => v,
            Err(e) => {
                self.set_err(e);
                return;
            }
        };
        let mut glb = Vec::new();
        let mut glb_errors = Vec::new();
        for (file, bytes) in &expanded.glbs {
            match material_lib::materials_from_glb(bytes, file) {
                Ok(found) => glb.extend(found.into_iter().map(|g| GlbEntry {
                    file: file.clone(),
                    item: g.item,
                    largest: g.largest,
                    keep: true,
                })),
                Err(e) => glb_errors
                    .push(self.tr_args("err.matlib.glb", &[("name", file), ("error", &e)])),
            }
        }
        let images = expanded.images;
        if images.is_empty() && glb.is_empty() {
            match glb_errors.into_iter().next() {
                Some(e) => self.set_err(e),
                None => self.set_err(self.tr("err.matlib.nothing").to_owned()),
            }
            return;
        }
        let names: Vec<&str> = images.iter().map(|(n, _)| n.as_str()).collect();
        let slots = material_lib::auto_assign(&names);
        let name = material_lib::suggest_material_name(&names);
        let mut list = Vec::new();
        for ((n, bytes), slot) in images.into_iter().zip(slots) {
            match material_lib::image_size(&bytes) {
                Ok(size) => list.push(ImportFile {
                    name: n,
                    bytes,
                    size,
                    slot,
                }),
                Err(_) => {
                    self.set_err(self.tr_args("err.matlib.bad_image", &[("name", &n)]));
                    return;
                }
            }
        }
        let preview = ImportPreview::new(
            list.iter().map(|f| f.bytes.clone()).collect(),
            glb.iter().map(|g| g.item.clone()).collect(),
        );
        let mut dlg = ImportDialog {
            preview,
            files: list,
            glb,
            name,
            max_dim: 0,
            advice: None,
            scale_mm: 100.0,
            apply_to_selection: !self.selection().is_empty(),
            skipped: expanded.skipped,
            error: (!glb_errors.is_empty()).then(|| glb_errors.join("\n")),
        };
        dlg.refresh_advice();
        dlg.max_dim = dlg.advice.map_or(0, |a| a.suggested);
        self.state.import = Some(dlg);
    }

    /// 匯入對話框按「匯入」：貼圖組成一個材質、GLB 勾選的材質各一個，
    /// 都依選的解析度縮圖後存進材質庫。
    fn finish_material_import(&mut self) {
        let Some(dlg) = self.state.import.as_ref() else {
            return;
        };
        let mut items: Vec<LibraryMaterial> = Vec::new();
        let mut failure = None;
        if !dlg.files.is_empty() {
            let images: Vec<ImportImage> = dlg
                .files
                .iter()
                .map(|f| ImportImage {
                    name: f.name.clone(),
                    bytes: f.bytes.clone(),
                    slot: f.slot,
                })
                .collect();
            let opts = ImportOptions {
                name: dlg.name.clone(),
                max_dim: dlg.max_dim,
                texture_scale_mm: dlg.scale_mm,
            };
            match material_lib::build_material(&images, &opts) {
                Ok(item) => items.push(item),
                Err(e) => failure = Some(e),
            }
        }
        if failure.is_none() {
            for g in dlg.glb.iter().filter(|g| g.keep) {
                let mut item = g.item.clone();
                match material_lib::fit_library_material(&mut item, dlg.max_dim) {
                    Ok(()) => items.push(item),
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
            }
        }
        if failure.is_none() && items.is_empty() {
            failure = Some(self.tr("err.matlib.nothing_selected").to_owned());
        }
        if let Some(e) = failure {
            let msg = self.tr_args("err.matlib.import", &[("error", &e)]);
            if let Some(dlg) = self.state.import.as_mut() {
                dlg.error = Some(msg);
            }
            return;
        }
        let apply = dlg.apply_to_selection && !self.selection().is_empty();
        self.state.import = None;
        let first = items[0].material.id.clone();
        let count = items.len();
        let first_name = items[0].material.name.clone();
        let size = human_bytes(items.iter().map(|i| i.texture_bytes()).sum());
        for item in items {
            self.state.thumbs.remove(&item.material.id);
            self.state.lib.upsert(item);
        }
        self.save_material_library();
        if apply {
            self.apply_library_material(&first, true);
        } else if count == 1 {
            self.set_ok(self.tr_args(
                "msg.matlib.imported",
                &[("name", &first_name), ("size", &size)],
            ));
        } else {
            self.set_ok(self.tr_args(
                "msg.matlib.imported_many",
                &[("count", &count.to_string()), ("size", &size)],
            ));
        }
        self.state.open = true;
    }

    /// 匯出整個材質庫成檔案（備份或帶到別台電腦）。
    fn export_material_library(&mut self) {
        let json = match self.state.lib.to_json() {
            Ok(j) => j,
            Err(e) => {
                self.set_err(e);
                return;
            }
        };
        let filename = format!("materials.{LIBRARY_EXT}");
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .set_file_name(&filename)
                .add_filter(
                    self.tr("dialog.matlib.file_filter").to_owned(),
                    &[LIBRARY_EXT],
                )
                .save_file()
            else {
                return;
            };
            match std::fs::write(&path, json) {
                Ok(()) => self.set_ok(self.tr("msg.matlib.exported").to_owned()),
                Err(e) => self.set_err(e.to_string()),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::download_bytes(&filename, json.as_bytes());
            self.set_ok(self.tr("msg.matlib.exported").to_owned());
        }
    }

    fn pick_library_file_to_merge(&mut self) {
        let filter = self.tr("dialog.matlib.file_filter").to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(filter, &[LIBRARY_EXT, "json"])
                .pick_file()
            else {
                return;
            };
            match std::fs::read(&path) {
                Ok(bytes) => self.merge_material_library_bytes(&bytes),
                Err(e) => self.set_err(e.to_string()),
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.core.last_ctx.clone() {
            crate::web::pick_file(ctx, filter, vec![LIBRARY_EXT, "json"], |name, bytes| {
                crate::web::WebAction::MergeMaterialLibrary { name, bytes }
            });
        }
    }

    pub(crate) fn merge_material_library_bytes(&mut self, bytes: &[u8]) {
        if !self.matlib_can_edit() {
            return;
        }
        let text = String::from_utf8_lossy(bytes);
        match MaterialLibrary::from_json(&text) {
            Ok(other) => {
                let total = other.materials.len();
                let added = self.state.lib.merge(other);
                self.state.thumbs.clear();
                self.save_material_library();
                self.set_ok(self.tr_args(
                    "msg.matlib.merged",
                    &[
                        ("added", &added.to_string()),
                        ("updated", &(total - added).to_string()),
                    ],
                ));
            }
            Err(e) => self.set_err(self.tr_args("err.matlib.load", &[("error", &e)])),
        }
    }

    fn save_edit_dialog(&mut self) {
        let Some(d) = self.state.edit.take() else {
            return;
        };
        if d.name.trim().is_empty() {
            self.set_err(self.tr("err.matlib.empty_name").to_owned());
            self.state.edit = Some(d);
            return;
        }
        let Some(mut item) = self.state.lib.get(&d.id).cloned() else {
            return;
        };
        let m = &mut item.material;
        m.name = d.name.trim().to_owned();
        if let Some(hex) = geom::material::normalize_hex(&d.color_hex) {
            let srgb = geom::material::parse_hex_color(&hex);
            let lin = |c: f32| {
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            m.base_color = [lin(srgb[0]), lin(srgb[1]), lin(srgb[2]), m.base_color[3]];
        }
        m.metallic = d.metallic.clamp(0.0, 1.0);
        m.roughness = d.roughness.clamp(0.03, 1.0);
        m.clearcoat = d.clearcoat.clamp(0.0, 1.0);
        m.texture_scale_mm = d.scale_mm.clamp(1.0, 100_000.0);
        let material = m.clone();
        self.state.lib.upsert(item);
        self.save_material_library();
        // 目前文件也有這個定義：一併更新（已套用的物體跟著變）
        if self.doc().custom_material(&material.id).is_some() {
            self.exec(Command::UpsertCustomMaterial {
                material,
                textures: Vec::new(),
                apply_ids: Vec::new(),
            });
        } else {
            self.set_ok(self.tr_args("msg.matlib.saved", &[("name", &material.name)]));
        }
    }

    /// 材質視窗「我的材質」分類用的清單（名稱、色、縮圖）。
    /// 縮圖第一次才解碼，之後用快取，不複製整個材質庫。
    pub(crate) fn material_library_items(
        &mut self,
        ctx: &egui::Context,
    ) -> Vec<ui_kit::material_ui::LibraryMaterialItem> {
        let n = self.state.lib.materials.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let (id, name, hex) = {
                let m = &self.state.lib.materials[i].material;
                (m.id.clone(), m.name.clone(), m.display_hex())
            };
            let thumb = match self.state.thumbs.get(&id) {
                Some(t) => t.clone(),
                None => {
                    let item = self.state.lib.materials[i].clone();
                    self.thumb_for(ctx, &item)
                }
            };
            out.push(ui_kit::material_ui::LibraryMaterialItem {
                id,
                name,
                hex,
                thumb,
            });
        }
        out
    }

    fn thumb_for(
        &mut self,
        ctx: &egui::Context,
        item: &LibraryMaterial,
    ) -> Option<egui::TextureHandle> {
        let id = item.material.id.clone();
        if let Some(t) = self.state.thumbs.get(&id) {
            return t.clone();
        }
        let tex = item
            .material
            .textures
            .base_color
            .as_ref()
            .and_then(|r| item.textures.iter().find(|t| t.id == r.texture))
            .and_then(|t| geom::b64::decode(&t.data).ok())
            .and_then(|b| material_lib::thumbnail_rgba(&b, 40))
            .map(|(w, h, rgba)| {
                let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                ctx.load_texture(
                    format!("matlib_thumb_{id}"),
                    ci,
                    egui::TextureOptions::LINEAR,
                )
            });
        self.state.thumbs.insert(id, tex.clone());
        tex
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

    /// 4×4 的紅色 PNG。
    const TINY_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4, 0, 0, 0, 4, 8, 2,
        0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 56, 97, 100, 4, 71, 12,
        196, 113, 0, 241, 35, 18, 193, 155, 181, 36, 192, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
        130,
    ];

    /// 選取的物體畫的時候用的貼圖 key。
    fn preview_key_of(app: &App) -> Option<String> {
        let inst = app.build_render_instances();
        assert_eq!(inst.iter().filter(|i| i.selected).count(), 1);
        inst.into_iter()
            .find(|i| i.selected)
            .and_then(|i| i.texture_set.map(|t| t.0.clone()))
    }

    #[test]
    fn 匯入預覽_選取物體即時換材質_取消就恢復() {
        let mut app = App::new();
        app.exec(Command::AddPrim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
            t: geom::Transform::default(),
        });
        assert_eq!(preview_key_of(&app), None);
        app.start_material_import(vec![("brick_color.png".into(), TINY_PNG.to_vec())]);
        assert!(app.matlib_for_tests().import.as_ref().unwrap().apply_to_selection);
        let ctx = egui::Context::default();
        for _ in 0..400 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                app.material_import_dialog_ui(ui.ctx())
            });
            out.textures_delta.clear();
            if app.import_preview_live().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (m, _) = app.import_preview_live().expect("預覽材質應該組好");
        assert!(m.textures.base_color.is_some());
        let key = preview_key_of(&app).expect("選取的物體應換成預覽材質");
        assert!(key.starts_with("mat-import-preview|"), "{key}");
        // 文件本身沒有被改
        assert!(app.doc().custom_materials.is_empty());

        // 取消勾選套用：物體恢復
        app.matlib_for_tests().import.as_mut().unwrap().apply_to_selection = false;
        assert_eq!(preview_key_of(&app), None);
        app.matlib_for_tests().import.as_mut().unwrap().apply_to_selection = true;
        assert!(preview_key_of(&app).is_some());

        // 關掉對話框：物體恢復
        app.matlib_for_tests().import = None;
        assert_eq!(preview_key_of(&app), None);
    }

    #[test]
    fn human_bytes_formats() {
        assert_eq!(human_bytes(10), "1 KB");
        assert_eq!(human_bytes(2048), "2 KB");
        assert_eq!(human_bytes(3 << 20), "3.0 MB");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn library_file_roundtrip_atomic() {
        let dir = std::env::temp_dir().join(format!("d123_matlib_{}", std::process::id()));
        let path = dir.join("material_library.json");
        assert_eq!(
            read_library_file(&path).unwrap(),
            MaterialLibrary::default()
        );
        let mut lib = MaterialLibrary::default();
        lib.upsert(LibraryMaterial {
            material: geom::CustomMaterial {
                id: "cm_lib_x".into(),
                name: "X".into(),
                ..Default::default()
            },
            textures: Vec::new(),
        });
        write_library_file(&path, &lib.to_json().unwrap()).unwrap();
        assert_eq!(read_library_file(&path).unwrap(), lib);
        assert!(!path.with_extension("json.tmp").exists());
        std::fs::write(&path, "broken").unwrap();
        assert!(read_library_file(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
