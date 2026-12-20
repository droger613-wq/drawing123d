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

    /// 材質庫視窗與匯入／編輯對話框（每幀呼叫）。
    pub(crate) fn material_library_ui(&mut self, ctx: &egui::Context) {
        self.material_import_dialog_ui(ctx);
        self.material_edit_dialog_ui(ctx);
        self.material_delete_confirm_ui(ctx);
        if !self.state.open {
            return;
        }
        self.ensure_material_library();
        let mut open = true;
        let has_sel = !self.selection().is_empty();
        let can_edit = self.matlib_can_edit();

        let lib_rows = self.matlib_rows(has_sel);
        let file_rows = self.matlib_file_rows();
        let (lib_texts, file_texts) = self.matlib_texts();
        // 縮圖（底色貼圖），在 closure 外先準備
        let items: Vec<LibraryMaterial> = self.state.lib.materials.clone();
        let thumbs: Vec<Option<egui::TextureHandle>> =
            items.iter().map(|it| self.thumb_for(ctx, it)).collect();

        let mut search = std::mem::take(&mut self.state.search);
        let mut file_search = std::mem::take(&mut self.state.file_search);
        let mut lib_event = None;
        let mut file_event = None;
        let mut want_import = false;
        let mut want_export = false;
        let mut want_merge = false;
        let labels = self.matlib_labels();
        self.matlib_window(ctx, can_edit, has_sel, &lib_rows, &file_rows,
            &lib_texts, &file_texts, &thumbs, &labels, &mut open,
            &mut search, &mut file_search, &mut lib_event, &mut file_event,
            &mut want_import, &mut want_export, &mut want_merge);
        self.state.search = search;
        self.state.file_search = file_search;
        self.state.open = open;

        self.matlib_handle_events(want_import, want_export, want_merge,
            lib_event, file_event, &items, has_sel, &file_rows);
    }

    fn matlib_texts(&self) -> (DefTexts, DefTexts) {
        let lib_texts = DefTexts {
            heading: None,
            empty: self.tr("panel.matlib.empty").to_owned(),
            empty_hint: self.tr("panel.matlib.empty_hint").to_owned(),
            delete_use: String::new(),
            use_prefix: None,
            uses_empty: String::new(),
        };
        let file_texts = DefTexts {
            heading: Some(self.tr("panel.matlib.file_title").to_owned()),
            empty: self.tr("panel.matlib.file_empty").to_owned(),
            empty_hint: self.tr("panel.matlib.file_hint").to_owned(),
            delete_use: String::new(),
            use_prefix: None,
            uses_empty: String::new(),
        };
        (lib_texts, file_texts)
    }

    fn matlib_labels(&self) -> MatlibLabels {
        let title = self.tr("dialog.matlib.title").to_owned();
        let loading_text = self.tr("panel.matlib.loading").to_owned();
        let load_failed_text = self.tr("panel.matlib.load_failed").to_owned();
        let need_sel = self.tr("panel.matlib.apply_need_sel").to_owned();
        let where_text = if cfg!(target_arch = "wasm32") {
            self.tr("panel.matlib.where_web").to_owned()
        } else {
            self.tr("panel.matlib.where_desktop").to_owned()
        };
        let (import_label, export_label, merge_label) = (
            self.tr("panel.matlib.import").to_owned(),
            self.tr("panel.matlib.export").to_owned(),
            self.tr("panel.matlib.merge").to_owned(),
        );
        MatlibLabels { title, loading_text, load_failed_text, need_sel,
            where_text, import_label, export_label, merge_label }
    }

    #[allow(clippy::too_many_arguments)]
    fn matlib_window(
        &mut self, ctx: &egui::Context, can_edit: bool, has_sel: bool,
        lib_rows: &[DefRow], file_rows: &[DefRow], lib_texts: &DefTexts,
        file_texts: &DefTexts, thumbs: &[Option<egui::TextureHandle>],
        labels: &MatlibLabels,
        open: &mut bool, search: &mut String, file_search: &mut String,
        lib_event: &mut Option<DefEvent>, file_event: &mut Option<DefEvent>,
        want_import: &mut bool, want_export: &mut bool, want_merge: &mut bool,
    ) {
        let i18n = self.core.i18n;
        egui::Window::new(labels.title.clone())
            .id(egui::Id::unique("material_library_window"))
            .open(open)
            .default_width(360.0)
            .default_height(460.0)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                if !can_edit {
                    ui.label(
                        RichText::new(if self.state.load_failed {
                            &labels.load_failed_text
                        } else {
                            &labels.loading_text
                        })
                        .color(LIGHT_CAD.muted),
                    );
                }
                ui.add_enabled_ui(can_edit, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(RichText::new(&labels.import_label).strong()).clicked() {
                            *want_import = true;
                        }
                        if ui.button(&labels.export_label).clicked() {
                            *want_export = true;
                        }
                        if ui.button(&labels.merge_label).clicked() {
                            *want_merge = true;
                        }
                    });
                });
                ui.label(RichText::new(&labels.where_text).size(11.0).color(LIGHT_CAD.muted));
                if !has_sel {
                    ui.label(RichText::new(&labels.need_sel).size(11.0).color(LIGHT_CAD.muted));
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("matlib_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_enabled_ui(can_edit, |ui| {
                            *lib_event = crate::library_panel::def_list_ui(
                                i18n, ui,
                                lib_texts,
                                lib_rows,
                                search,
                                DefView::Defs,
                                |ui, i| {
                                    if let Some(Some(t)) = thumbs.get(i) {
                                        ui.add(
                                            egui::Image::new(t)
                                                .fit_to_exact_size(egui::vec2(40.0, 40.0)),
                                        );
                                    }
                                },
                            );
                        });
                        *file_event = crate::library_panel::def_list_ui(
                            i18n, ui,
                            file_texts,
                            file_rows,
                            file_search,
                            DefView::Defs,
                            |_, _| {},
                        );
                    });
            });
    }

    fn matlib_handle_events(
        &mut self, want_import: bool, want_export: bool, want_merge: bool,
        lib_event: Option<DefEvent>, file_event: Option<DefEvent>,
        items: &[LibraryMaterial], has_sel: bool, file_rows: &[DefRow],
    ) {
        if want_import {
            self.pick_material_import_files();
        }
        if want_export {
            self.export_material_library();
        }
        if want_merge {
            self.pick_library_file_to_merge();
        }
        if let Some(DefEvent::Button { row, button }) = lib_event {
            let Some(item) = items.get(row) else { return };
            let id = item.material.id.clone();
            match button {
                0 => {
                    if has_sel {
                        self.apply_library_material(&id, true);
                    } else {
                        self.set_err(self.tr("panel.matlib.apply_need_sel").to_owned());
                    }
                }
                1 => {
                    let m = &item.material;
                    self.state.edit = Some(EditDialog {
                        id,
                        name: m.name.clone(),
                        color_hex: m.display_hex(),
                        metallic: m.metallic,
                        roughness: m.roughness,
                        clearcoat: m.clearcoat,
                        scale_mm: m.texture_scale_mm,
                    });
                }
                _ => self.state.confirm_delete = Some(id),
            }
        }
        if let Some(DefEvent::Button { row, .. }) = file_event {
            if let Some(id) = file_rows.get(row).map(|r| r.id.clone()) {
                self.add_doc_material_to_library(&id);
            }
        }
    }

    /// 材質庫兩組列資料（庫內項目／檔案內材質）先組裝好，
    /// Window closure 只繪製與收集事件，事件在視窗關閉後處理。
    fn matlib_rows(&self, has_sel: bool) -> Vec<DefRow> {
        // 先算好顯示資料，視窗 closure 內只收集點擊
        self
            .state
            .lib
            .materials
            .iter()
            .map(|it| {
                let m = &it.material;
                let in_doc = self.doc().custom_material(&m.id).is_some();
                let mut apply = DefButton::new(self.tr("panel.matlib.apply"));
                if !has_sel {
                    apply = apply.hover(self.tr("panel.matlib.apply_need_sel"));
                }
                let slots = [
                    (
                        m.textures.base_color.is_some(),
                        "dialog.mat_import.slot.base_color",
                    ),
                    (m.textures.normal.is_some(), "dialog.mat_import.slot.normal"),
                    (m.textures.metallic_roughness.is_some(), "panel.matlib.mr"),
                    (
                        m.textures.occlusion.is_some(),
                        "dialog.mat_import.slot.occlusion",
                    ),
                    (
                        m.textures.emissive.is_some(),
                        "dialog.mat_import.slot.emissive",
                    ),
                ];
                let maps: Vec<&str> = slots
                    .iter()
                    .filter(|(on, _)| *on)
                    .map(|(_, k)| self.tr(k))
                    .collect();
                let mut detail = if maps.is_empty() {
                    self.tr("panel.matlib.no_maps").to_owned()
                } else {
                    self.tr_args(
                        "panel.matlib.maps",
                        &[
                            ("maps", &maps.join(self.tr("panel.matlib.list_sep"))),
                            ("size", &human_bytes(it.texture_bytes())),
                        ],
                    )
                };
                if in_doc {
                    detail.push_str(" · ");
                    detail.push_str(self.tr("panel.matlib.in_file"));
                }
                DefRow {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    badge: DefBadge::None,
                    buttons: vec![
                        apply,
                        DefButton::new(self.tr("panel.matlib.edit")),
                        DefButton::new(self.tr("panel.matlib.delete")),
                    ],
                    detail,
                    uses_header: String::new(),
                    uses: Vec::new(),
                }
            })
            .collect()
    }

    fn matlib_file_rows(&self) -> Vec<DefRow> {
        self.doc()
            .custom_materials
            .iter()
            .map(|m| {
                let in_lib = self.state.lib.contains(&m.id);
                let used = self.doc().custom_material_ref_count(&m.id);
                let mut buttons = Vec::new();
                if !in_lib {
                    buttons.push(DefButton::new(self.tr("panel.matlib.add_to_lib")));
                }
                DefRow {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    badge: DefBadge::Swatch {
                        color: Some(m.display_hex()),
                        hover: m.display_hex(),
                    },
                    buttons,
                    detail: if in_lib {
                        format!(
                            "{} · {}",
                            self.tr_args("panel.matlib.used_by", &[("count", &used.to_string())]),
                            self.tr("panel.matlib.in_lib")
                        )
                    } else {
                        self.tr_args("panel.matlib.used_by", &[("count", &used.to_string())])
                    },
                    uses_header: String::new(),
                    uses: Vec::new(),
                }
            })
            .collect()
    }

    fn material_delete_confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(id) = self.state.confirm_delete.clone() else {
            return;
        };
        let Some(item) = self.state.lib.get(&id) else {
            self.state.confirm_delete = None;
            return;
        };
        let text = self.tr_args(
            "dialog.matlib.delete_text",
            &[("name", &item.material.name)],
        );
        let note = self.tr("dialog.matlib.delete_note").to_owned();
        let (ok, cancel) = (
            self.tr("panel.matlib.delete").to_owned(),
            self.tr("dialog.matlib.cancel").to_owned(),
        );
        let mut decision = None;
        egui::Window::new(self.tr("dialog.matlib.delete_title").to_owned())
            .id(egui::Id::unique("matlib_delete_confirm"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(text);
                ui.label(RichText::new(note).size(11.0).color(LIGHT_CAD.muted));
                ui.horizontal(|ui| {
                    if ui.button(ok).clicked() {
                        decision = Some(true);
                    }
                    if ui.button(cancel).clicked() {
                        decision = Some(false);
                    }
                });
            });
        match decision {
            Some(true) => {
                self.state.confirm_delete = None;
                if self.state.lib.remove(&id) {
                    self.state.thumbs.remove(&id);
                    self.save_material_library();
                    self.set_ok(self.tr("msg.matlib.deleted").to_owned());
                }
            }
            Some(false) => self.state.confirm_delete = None,
            None => {}
        }
    }

    fn material_edit_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.state.edit.take() else {
            return;
        };
        let labels = (
            self.tr("dialog.matlib.name").to_owned(),
            self.tr("dialog.matlib.base_color").to_owned(),
            self.tr("panel.material.metallic").to_owned(),
            self.tr("panel.material.roughness").to_owned(),
            self.tr("panel.material.clearcoat").to_owned(),
            self.tr("panel.material.texture_scale").to_owned(),
            self.tr("dialog.matlib.save").to_owned(),
            self.tr("dialog.matlib.cancel").to_owned(),
            self.tr("dialog.matlib.color_hint").to_owned(),
        );
        let mut save = false;
        let mut cancel = false;
        egui::Window::new(self.tr("dialog.matlib.edit_title").to_owned())
            .id(egui::Id::unique("matlib_edit"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Grid::new("matlib_edit_grid")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(&labels.0);
                        ui.text_edit_singleline(&mut d.name);
                        ui.end_row();
                        ui.label(&labels.1);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut d.color_hex).desired_width(80.0),
                            );
                            if let Some(hex) = geom::material::normalize_hex(&d.color_hex) {
                                crate::library_panel::color_swatch(ui, Some(&hex), &hex);
                            }
                        });
                        ui.end_row();
                        ui.label("");
                        ui.label(RichText::new(&labels.8).size(11.0).color(LIGHT_CAD.muted));
                        ui.end_row();
                        ui.label(&labels.2);
                        ui.add(egui::Slider::new(&mut d.metallic, 0.0..=1.0));
                        ui.end_row();
                        ui.label(&labels.3);
                        ui.add(egui::Slider::new(&mut d.roughness, 0.03..=1.0));
                        ui.end_row();
                        ui.label(&labels.4);
                        ui.add(egui::Slider::new(&mut d.clearcoat, 0.0..=1.0));
                        ui.end_row();
                        ui.label(&labels.5);
                        ui.add(egui::Slider::new(&mut d.scale_mm, 5.0..=1000.0).logarithmic(true));
                        ui.end_row();
                    });
                ui.horizontal(|ui| {
                    if ui.button(RichText::new(&labels.6).strong()).clicked() {
                        save = true;
                    }
                    if ui.button(&labels.7).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            return;
        }
        self.state.edit = Some(d);
        if save {
            self.save_edit_dialog();
        }
    }

    pub(crate) fn material_import_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.state.import.take() else {
            return;
        };
        let has_sel = !self.selection().is_empty();
        let labels = self.mat_import_labels(&d);
        let mut ok = false;
        let mut cancel = false;
        let mut slot_changed = false;
        egui::Window::new(labels.title.clone())
            .id(egui::Id::unique("mat_import_dialog"))
            .collapsible(false)
            .resizable(false)
            .default_width(660.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    mat_import_form(ui, &mut d, &labels, has_sel, &mut ok, &mut cancel, &mut slot_changed);
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(VIEW_PT + 8.0);
                        if slot_changed {
                            d.preview.mark_dirty();
                        }
                        let files: Vec<(String, PbrSlot)> =
                            d.files.iter().map(|f| (f.name.clone(), f.slot)).collect();
                        let keep: Vec<bool> = d.glb.iter().map(|g| g.keep).collect();
                        let inputs = PreviewInputs {
                            files: &files,
                            glb_keep: &keep,
                            name: &d.name,
                            scale_mm: d.scale_mm,
                        };
                        preview_column(ui, &mut d.preview, &inputs, &d.glb, &labels.pv);
                    });
                });
            });
        if slot_changed {
            // 用到的圖變了：重算解析度建議（使用者已選的尺寸不動）
            d.refresh_advice();
        }
        if cancel {
            return;
        }
        self.state.import = Some(d);
        if ok {
            self.finish_material_import();
        }
    }

    /// 匯入對話框標籤預取（含解析度建議文字）；表單與預覽欄
    /// 共用同一份，避免兩處取字不一致。
    fn mat_import_labels(&self, d: &ImportDialog) -> ImportLabels {
        let slot_names: Vec<(PbrSlot, String)> = PbrSlot::ALL
            .iter()
            .map(|s| {
                (
                    *s,
                    self.tr(&format!("dialog.mat_import.slot.{}", s.key()))
                        .to_owned(),
                )
            })
            .collect();
        let advice_lines = self.mat_import_advice(d);
        let size_label = |n: u32| -> String {
            let base = if n == 0 {
                self.tr("dialog.mat_import.size_keep").to_owned()
            } else {
                format!("{n} px")
            };
            if d.advice.is_some_and(|a| a.suggested == n) {
                self.tr_args("dialog.mat_import.size_suggested", &[("size", &base)])
            } else {
                base
            }
        };
        let size_labels: Vec<(u32, String)> =
            SIZE_CHOICES.iter().map(|n| (*n, size_label(*n))).collect();
        let t = |k: &str| self.tr(k).to_owned();
        let (title, name_l, files_l, res_l, scale_l, apply_l, ok_l, cancel_l, skipped) = (
            t("dialog.mat_import.title"),
            t("dialog.matlib.name"),
            t("dialog.mat_import.files"),
            t("dialog.mat_import.resolution"),
            t("panel.material.texture_scale"),
            t("dialog.mat_import.apply_selection"),
            t("dialog.mat_import.ok"),
            t("dialog.matlib.cancel"),
            (d.skipped > 0).then(|| {
                self.tr_args(
                    "dialog.mat_import.skipped",
                    &[("count", &d.skipped.to_string())],
                )
            }),
        );
        let glb_l = t("dialog.mat_import.glb_materials");
        let glb_detail: Vec<String> = d
            .glb
            .iter()
            .map(|g| {
                let size = g
                    .largest
                    .map(|(w, h)| format!("{w}×{h}"))
                    .unwrap_or_else(|| t("panel.matlib.no_maps"));
                format!("{} · {}", g.file, size)
            })
            .collect();
        let pv = PreviewLabels {
            title: t("dialog.mat_import.preview"),
            sphere: t("dialog.mat_import.preview_sphere"),
            cube: t("dialog.mat_import.preview_cube"),
            preparing: t("dialog.mat_import.preview_preparing"),
            none: t("dialog.mat_import.preview_none"),
            hint: t("dialog.mat_import.preview_hint"),
            images: t("dialog.mat_import.preview_images"),
        };
        ImportLabels { slot_names, advice_lines, size_labels, title, name_l,
            files_l, res_l, scale_l, apply_l, ok_l, cancel_l, skipped, glb_l,
            glb_detail, pv }
    }

    fn mat_import_advice(&self, d: &ImportDialog) -> Vec<(String, bool)> {
        let max = geom::texture::MAX_TEXTURE_DIM.to_string();
        match d.advice {
            Some(a) => {
                let mut v = vec![(
                    self.tr_args(
                        "dialog.mat_import.largest",
                        &[("w", &a.width.to_string()), ("h", &a.height.to_string())],
                    ),
                    false,
                )];
                if a.over_limit {
                    v.push((
                        self.tr_args("dialog.mat_import.advice_over", &[("max", &max)]),
                        true,
                    ));
                } else {
                    v.push((
                        self.tr_args("dialog.mat_import.advice_ok", &[("max", &max)]),
                        false,
                    ));
                }
                if a.low {
                    v.push((self.tr("dialog.mat_import.advice_low").to_owned(), true));
                }
                if a.non_square {
                    v.push((
                        self.tr("dialog.mat_import.advice_non_square").to_owned(),
                        true,
                    ));
                }
                v
            }
            None => Vec::new(),
        }
    }
}

/// 0.31.2：匯入對話框開著、勾選套用到選取的物體時，選取的物體
/// 畫的時候換成預覽材質（文件不變，關掉對話框就恢復）。
pub(crate) fn import_preview_live<'a>(
    state: &'a MaterialLibraryState,
    selection: &[String],
) -> Option<(
    &'a geom::CustomMaterial,
    Option<std::sync::Arc<(String, geom::texture::TextureSlots)>>,
)> {
    let d = state.import.as_ref()?;
    if !d.apply_to_selection || selection.is_empty() {
        return None;
    }
    d.preview.live()
}

struct PreviewLabels {
    title: String,
    sphere: String,
    cube: String,
    preparing: String,
    none: String,
    hint: String,
    images: String,
}

/// 匯入對話框右側的預覽欄：形狀切換、預覽對象、預覽圖（可拖曳轉動）。
fn preview_column(
    ui: &mut egui::Ui,
    p: &mut ImportPreview,
    inputs: &PreviewInputs,
    glb: &[GlbEntry],
    l: &PreviewLabels,
) {
    ui.label(RichText::new(&l.title).strong());
    ui.horizontal(|ui| {
        let mut shape = p.shape;
        ui.selectable_value(&mut shape, PreviewShape::Sphere, &l.sphere);
        ui.selectable_value(&mut shape, PreviewShape::Cube, &l.cube);
        p.set_shape(shape);
    });
    let cands = inputs.candidates();
    if cands.len() > 1 {
        let label = |c: Candidate| match c {
            Candidate::Images => {
                if inputs.name.trim().is_empty() {
                    l.images.clone()
                } else {
                    inputs.name.trim().to_owned()
                }
            }
            Candidate::Glb(i) => glb
                .get(i)
                .map(|g| g.item.material.name.clone())
                .unwrap_or_default(),
        };
        let cur = p.current(inputs);
        egui::ComboBox::from_id_salt("mat_import_preview_pick")
            .selected_text(cur.map(label).unwrap_or_default())
            .width(VIEW_PT)
            .show_ui(ui, |ui| {
                for c in &cands {
                    if ui.selectable_label(cur == Some(*c), label(*c)).clicked() {
                        p.pick = Some(*c);
                    }
                }
            });
    }
    p.update(ui.ctx(), inputs);
    let size = egui::vec2(VIEW_PT, VIEW_PT);
    if p.preparing() {
        ui.allocate_ui(size, |ui| {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(&l.preparing).color(LIGHT_CAD.muted));
                });
            });
        });
    } else if let Some(tex) = p.image() {
        let resp = ui
            .add(
                egui::Image::new(tex)
                    .fit_to_exact_size(size)
                    .sense(egui::Sense::drag()),
            )
            .on_hover_cursor(egui::CursorIcon::Grab);
        if resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            p.rotate(resp.drag_delta());
            ui.ctx().request_repaint();
        }
    } else {
        ui.allocate_ui(size, |ui| {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(&l.none).color(LIGHT_CAD.muted));
            });
        });
    }
    ui.label(RichText::new(&l.hint).size(11.0).color(LIGHT_CAD.muted));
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

/// 材質庫視窗的預取標籤（Window closure 內不借 self 取字）。
struct MatlibLabels {
    title: String,
    loading_text: String,
    load_failed_text: String,
    need_sel: String,
    where_text: String,
    import_label: String,
    export_label: String,
    merge_label: String,
}

/// 匯入對話框的預取標籤（Window closure 內不借 self）。
struct ImportLabels {
    slot_names: Vec<(PbrSlot, String)>,
    advice_lines: Vec<(String, bool)>,
    size_labels: Vec<(u32, String)>,
    title: String,
    name_l: String,
    files_l: String,
    res_l: String,
    scale_l: String,
    apply_l: String,
    ok_l: String,
    cancel_l: String,
    skipped: Option<String>,
    glb_l: String,
    glb_detail: Vec<String>,
    pv: PreviewLabels,
}

#[allow(clippy::too_many_arguments)]
fn mat_import_form(
    ui: &mut egui::Ui, d: &mut ImportDialog, labels: &ImportLabels,
    has_sel: bool, ok: &mut bool, cancel: &mut bool, slot_changed: &mut bool,
) {
    ui.vertical(|ui| {
        ui.set_max_width(430.0);
        mat_import_files(ui, d, labels, slot_changed);
        ui.add_space(6.0);
        ui.label(RichText::new(&labels.res_l).strong());
        for (line, warn) in &labels.advice_lines {
            ui.label(RichText::new(line).size(11.5).color(if *warn {
                WARN
            } else {
                LIGHT_CAD.muted
            }));
        }
        ui.horizontal_wrapped(|ui| {
            for (n, label) in &labels.size_labels {
                ui.radio_value(&mut d.max_dim, *n, label);
            }
        });
        ui.add_space(4.0);
        if !d.files.is_empty() {
            ui.horizontal(|ui| {
                ui.label(&labels.scale_l);
                ui.add(
                    egui::Slider::new(&mut d.scale_mm, 5.0..=1000.0)
                        .logarithmic(true),
                );
            });
        }
        ui.add_enabled(
            has_sel,
            egui::Checkbox::new(&mut d.apply_to_selection, &labels.apply_l),
        );
        if let Some(e) = &d.error {
            ui.colored_label(LIGHT_CAD.err_red, e);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button(RichText::new(&labels.ok_l).strong()).clicked() {
                *ok = true;
            }
            if ui.button(&labels.cancel_l).clicked() {
                *cancel = true;
            }
        });
    });
}

fn mat_import_files(
    ui: &mut egui::Ui, d: &mut ImportDialog, labels: &ImportLabels,
    slot_changed: &mut bool,
) {
    let slot_label = |s: PbrSlot| {
        labels.slot_names.iter().find(|(x, _)| *x == s)
            .map(|(_, n)| n.clone()).unwrap_or_default()
    };
        if !d.files.is_empty() {
            ui.horizontal(|ui| {
                ui.label(&labels.name_l);
                ui.text_edit_singleline(&mut d.name);
            });
            ui.add_space(4.0);
            ui.label(RichText::new(&labels.files_l).strong());
            egui::Grid::new("mat_import_files")
                .num_columns(3)
                .spacing([8.0, 4.0])
                .striped(true)
                .show(ui, |ui| {
                    for (i, f) in d.files.iter_mut().enumerate() {
                        ui.label(&f.name);
                        let advice =
                            material_lib::resolution_advice(f.size.0, f.size.1);
                        let size_text = format!("{}×{}", f.size.0, f.size.1);
                        let warn = advice.over_limit || advice.low;
                        ui.label(RichText::new(size_text).color(if warn {
                            WARN
                        } else {
                            LIGHT_CAD.text
                        }));
                        egui::ComboBox::from_id_salt(("mat_slot", i))
                            .selected_text(slot_label(f.slot))
                            .width(130.0)
                            .show_ui(ui, |ui| {
                                for (s, n) in &labels.slot_names {
                                    if ui
                                        .selectable_value(&mut f.slot, *s, n)
                                        .changed()
                                    {
                                        *slot_changed = true;
                                    }
                                }
                            });
                        ui.end_row();
                    }
                });
        }
        if !d.glb.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(&labels.glb_l).strong());
            for (g, detail) in d.glb.iter_mut().zip(&labels.glb_detail) {
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut g.keep, &g.item.material.name).changed() {
                        *slot_changed = true;
                    }
                    ui.label(
                        RichText::new(detail).size(11.0).color(LIGHT_CAD.muted),
                    );
                });
            }
        }
        if let Some(s) = &labels.skipped {
            ui.label(RichText::new(s).size(11.0).color(LIGHT_CAD.muted));
        }
}
