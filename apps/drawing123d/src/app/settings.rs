//! 介面預設值、吸附/布林標籤與設定持久化（桌面設定檔/WASM localStorage）。

use eframe::egui;
use geom::{
    BBox, BoolOp, DisplayMesh, ExportItem, Geom, LengthUnit, MaterialSpec, SketchEntity,
    SketchRegion, Transform, WeldedMesh, encode_mesh_b64, export_pairs, geom_key, hash_bytes,
    hash_text, sketch_entities_sig,
};
use i18n::I18n;
use std::path::PathBuf;
use viewport::{Camera, DisplayMode, GRID_SIZE, RenderBackground, RenderEnvironment};
use crate::platform;
#[cfg(target_arch = "wasm32")]
use crate::web;

/// 介面語系的預設值；設定檔不存在或讀不到時使用。
pub(crate) const DEFAULT_LANG: &str = "zh-TW";

/// 布林運算的翻譯 key：與功能表的「聯集／差集／交集」共用，英文介面才會顯示英文。
/// 吸附標示的翻譯文字；viewport-egui 只負責畫，不碰 i18n。
pub(crate) fn snap_labels(i18n: &i18n::I18n) -> viewport_egui::SnapLabels<'_> {
    viewport_egui::SnapLabels {
        vertex: i18n.t("panel.snap.target_vertex"),
        midpoint: i18n.t("panel.snap.target_mid"),
        edge: i18n.t("panel.snap.target_edge"),
        sketch_end: i18n.t("panel.snap.sketch_end"),
        sketch_mid: i18n.t("panel.snap.sketch_mid"),
        sketch_center: i18n.t("panel.snap.sketch_center"),
        sketch_edge: i18n.t("panel.snap.sketch_edge"),
        sketch_grid: i18n.t("panel.snap.sketch_grid"),
    }
}

pub(crate) fn bool_op_label(op: BoolOp) -> &'static str {
    match op {
        BoolOp::Union => "tool.union.label",
        BoolOp::Cut => "tool.cut.label",
        BoolOp::Common => "tool.common.label",
    }
}

/// 偏好設定檔：`platform::config_dir` 給出的資料夾下的 `settings.ini`，
/// 多 key（`lang=`、`unit=`）讀－改－寫，互不洗掉。
/// 不放進專案檔，因為這是每台電腦的偏好，不是文件內容。
/// WASM 無設定檔，改走瀏覽器 localStorage（見 web.rs）。
pub(crate) fn settings_file() -> Option<PathBuf> {
    platform::config_dir(platform::current_os(), |k| std::env::var_os(k))
        .map(|d| d.join("settings.ini"))
}

pub(crate) fn parse_setting(text: &str, want: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        let value = value.trim();
        (key.trim() == want && !value.is_empty()).then(|| value.to_string())
    })
}

/// 在既有設定文字上更新一個 key，保留其他 key 與未知行。
pub(crate) fn upsert_setting(text: &str, key: &str, value: &str) -> String {
    let mut out = String::new();
    let mut done = false;
    for line in text.lines() {
        if !done && line.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            out.push_str(&format!("{key}={value}\n"));
            done = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !done {
        out.push_str(&format!("{key}={value}\n"));
    }
    out
}

pub(crate) fn load_setting(key: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        return web::local_storage_get(&format!("drawing123d.{key}"));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let text = std::fs::read_to_string(settings_file()?).ok()?;
        parse_setting(&text, key)
    }
}

/// 設定持久化的單一出口：桌面寫設定檔、WASM 寫 localStorage，
/// 其他模組經 crate::save_setting 呼叫，不要各自寫檔。
pub(crate) fn save_setting(key: &str, value: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        web::local_storage_set(&format!("drawing123d.{key}"), value);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(path) = settings_file() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::write(path, upsert_setting(&old, key, value));
    }
}

/// 讀取上次的語系；任何錯誤都當作沒有設定。
pub(crate) fn load_saved_lang() -> Option<String> {
    load_setting("lang")
}

pub(crate) fn save_lang(lang: &str) {
    save_setting("lang", lang);
}

/// 讀取上次的預設顯示單位。
pub(crate) fn load_saved_unit() -> Option<LengthUnit> {
    LengthUnit::from_code(&load_setting("unit")?)
}

pub(crate) fn save_unit(unit: LengthUnit) {
    save_setting("unit", unit.code());
}

/// 渲染預覽曝光：預設 1.0，範圍 0.2..=3.0（壞值當沒設定）。
pub(crate) fn parse_exposure(text: &str) -> Option<f32> {
    let v: f32 = text.trim().parse().ok()?;
    v.is_finite().then(|| v.clamp(0.2, 3.0))
}

pub(crate) fn load_saved_exposure() -> Option<f32> {
    parse_exposure(&load_setting("render_exposure")?)
}

pub(crate) fn save_exposure(v: f32) {
    save_setting("render_exposure", &format!("{:.3}", v.clamp(0.2, 3.0)));
}

pub(crate) fn load_saved_env() -> Option<RenderEnvironment> {
    RenderEnvironment::from_code(&load_setting("render_env")?)
}

pub(crate) fn save_env(env: RenderEnvironment) {
    save_setting("render_env", env.code());
}

pub(crate) fn load_saved_bg() -> Option<RenderBackground> {
    RenderBackground::from_code(&load_setting("render_bg")?)
}

pub(crate) fn save_bg(bg: RenderBackground) {
    save_setting("render_bg", bg.code());
}

pub(crate) fn parse_ssao(text: &str) -> Option<bool> {
    match text.trim() {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}

pub(crate) fn load_saved_ssao() -> Option<bool> {
    parse_ssao(&load_setting("render_ssao")?)
}

pub(crate) fn save_ssao(on: bool) {
    save_setting("render_ssao", if on { "1" } else { "0" });
}

