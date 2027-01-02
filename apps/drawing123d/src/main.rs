#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Drawing123D V17 純 Rust 桌面主程式（egui + wgpu + 直連 OCCT 8.0.1 / manifold-rust）。

mod ai_panel;
mod app;
mod anim;
mod anim_ctrl;
mod anim_export_ui;
mod build_msg;
mod scenes_export_ui;
mod anim_frames;
mod arrange_ctrl;
mod assembly_ctrl;
mod blocks;
mod chrome;
mod core_msg;
#[cfg(not(target_arch = "wasm32"))]
mod crash_log;
mod dock;
mod face_snap;
mod feature_ctrl;
mod gizmo_ctrl;
mod hole_pick;
mod holes;
mod import2d_ctrl;
mod input;
mod inspector;
mod interact;
mod library_panel;
mod mat_import_preview;
mod material_library;
mod measure_ctrl;
mod analysis_ui;
mod detail_msg;
mod deviation_ui;
mod modeling_ui;
mod mesh_ctrl;
mod mesh_msg;
mod nurbs_ctrl;
mod nurbs_msg;
mod panels;
mod overlay;
mod parts_library;
mod pattern_ctrl;
mod platform;
mod project_files;
mod props_ui;
mod recorder;
mod resize_ctrl;
mod scene_msg;
mod section_sketch_ctrl;
mod sheet_ui;
mod shared_holes;
mod side_panels;
mod sketch_ctrl;
mod sketch_dim;
mod speaker;
mod update;
mod update_safety;
#[cfg(target_arch = "wasm32")]
mod web;

// root 重新匯出清單只留真的有人以 crate:: 取用的名稱：沒人用的重新匯出
// 會跳 unused import warning，也會誤導接手者以為那是對外邊界。
pub(crate) use app::{
    bool_op_label, load_saved_bg, load_saved_env, load_saved_exposure, load_saved_lang,
    load_saved_ssao, load_setting, save_bg, save_env, save_exposure,
    save_setting, save_ssao, App, ExportKind, HoverSub, PickFilter,
    SubSelection, TraySection, UiProfile,
};
// modeling_ui 以 crate::SceneNode 取用（原靠 main.rs 的 doc import 在 root 可見），
// 拆檔後以重新匯出保持舊路徑，不改呼叫端。
pub(crate) use doc::SceneNode;

// flow_tests/select_tests 以 use super::*、app/tests 以 use crate::* 取用這些名稱，
// 原本靠 main.rs 的 root import；拆檔後以 cfg(test) import 還原，不進正式建置。
#[cfg(test)]
use crate::feature_ctrl::FeatureKind;
#[cfg(test)]
use doc::Doc;
#[cfg(test)]
use geom::geom_key;
#[cfg(test)]
use glam::{DVec3, Vec3};
#[cfg(test)]
use session::Command;
#[cfg(test)]
use viewport::{RenderBackground, RenderEnvironment};

use eframe::egui;
use ui_kit::configure_style_and_fonts;
use viewport_egui::init_gpu_viewport;

#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod select_tests;
#[cfg(test)]
mod shift_drag_tests;

/// wgpu 預設把單一緩衝區限制在 256 MB，百萬面的掃描檔會超過；
/// 桌面版改用顯示卡實際支援的上限，其餘限制維持 egui 預設。
#[cfg(not(target_arch = "wasm32"))]
fn native_wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
        let base = std::sync::Arc::clone(&setup.device_descriptor);
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut desc = base(adapter);
            let supported = adapter.limits().max_buffer_size;
            desc.required_limits.max_buffer_size = desc.required_limits.max_buffer_size.max(supported);
            desc
        });
    }
    options
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    crash_log::install();
    // 擬真算繪（截圖單張、MP4）有 GPU 用 GPU，沒有或失敗退回 CPU
    pathtrace_gpu::install();
    // 視窗抬頭只留產品名：版本與引擎名稱對使用者是雜訊
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Drawing123D")
        .with_inner_size([1360.0, 840.0]);

    // 圖示解析失敗時退回 eframe 預設圖示，不 panic：缺少或損毀的資產不該讓程式開不了。
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/design123.png")) {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: native_wgpu_options(),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Drawing123D V17",
        options,
        Box::new(|cc| {
            configure_style_and_fonts(&cc.egui_ctx);
            if let Some(rs) = cc.wgpu_render_state.as_ref() {
                let gpu = rs.adapter.get_info();
                crash_log::write(&format!(
                    "顯示卡 {}（{:?}，{:?}）驅動 {} {}",
                    gpu.name, gpu.device_type, gpu.backend, gpu.driver, gpu.driver_info
                ));
                rs.device.set_device_lost_callback(|reason, message| {
                    crash_log::write(&format!("顯示卡裝置遺失：{reason:?} {message}"));
                });
                init_gpu_viewport(rs);
            }
            let mut app = App::new();
            if let Some(lang) = load_saved_lang() {
                app.apply_saved_language(&lang);
            }
            app.load_profile();
            if let Some(exposure) = load_saved_exposure() {
                app.view.render_exposure = exposure;
            }
            if let Some(env) = load_saved_env() {
                app.view.render_env = env;
            }
            if let Some(bg) = load_saved_bg() {
                app.view.render_bg = bg;
            }
            if let Some(ssao) = load_saved_ssao() {
                app.view.render_ssao = ssao;
            }
            Ok(Box::new(app))
        }),
    );
    match &result {
        Ok(()) => crash_log::write("正常結束"),
        Err(e) => crash_log::write(&format!("啟動失敗：{e}")),
    }
    result
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;

    console_error_panic_hook::set_once();
    // 啟動期 panic（例如 GPU validation 失敗）要顯示在 #loading 上，
    // 不要靜默卡在載入畫面（0.3.0/0.3.1 WASM 載入故障的教訓）。
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        prev_hook(info);
        if let Some(loading) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("loading"))
        {
            let msg = format!("{info}")
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            loading.set_class_name("error");
            loading.set_inner_html(&format!(
                "<div class=\"box\"><div class=\"title\">Drawing123D 啟動失敗</div>\
                 <div>請重新整理頁面再試一次；如果一直失敗，請把下面的訊息回報給開發者。</div>\
                 <div class=\"detail\">{msg}</div></div>"
            ));
        }
    }));
    web::init_cadrum_wasm();

    wasm_bindgen_futures::spawn_local(async {
        let backends = web::detect_supported_backends().await;
        let web_options = web::build_web_options(backends);

        let document = web_sys::window()
            .and_then(|w| w.document())
            .expect("找不到 browser document");
        let canvas = document
            .get_element_by_id("drawing123d_canvas")
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .expect("找不到 #drawing123d_canvas");

        let result = eframe::WebRunner::new()
            .start(
                canvas,
                web_options,
                Box::new(|cc| {
                    configure_style_and_fonts(&cc.egui_ctx);
                    if let Some(rs) = cc.wgpu_render_state.as_ref() {
                        init_gpu_viewport(rs);
                    }
                    let mut app = App::new();
                    if let Some(lang) = load_saved_lang() {
                        app.apply_saved_language(&lang);
                    }
                    app.load_profile();
                    if let Some(exposure) = load_saved_exposure() {
                        app.view.render_exposure = exposure;
                    }
                    if let Some(env) = load_saved_env() {
                        app.view.render_env = env;
                    }
                    if let Some(bg) = load_saved_bg() {
                        app.view.render_bg = bg;
                    }
                    if let Some(ssao) = load_saved_ssao() {
                        app.view.render_ssao = ssao;
                    }
                    Ok(Box::new(app))
                }),
            )
            .await;

        // #loading 的去留由這裡決定：真的啟動成功才移除；失敗（例如圖形
        // 後端起不來）把錯誤顯示出來，不要靜默白頁。index.html 只處理
        // JS/WASM 載入本身的失敗與舊裝置能力偵測。
        if let Some(loading) = document.get_element_by_id("loading") {
            match result {
                Ok(()) => {
                    // web-sys 0.3.104 沒有 ChildNode feature（Element::remove
                    // 用不了），改用 Node 的 parent_node + remove_child。
                    if let Some(parent) = loading.parent_node() {
                        let _ = parent.remove_child(&loading);
                    }
                }
                Err(err) => {
                    loading.set_class_name("error");
                    loading.set_inner_html(
                        "<div class=\"box\">\
                         <div class=\"title\">Drawing123D 啟動失敗</div>\
                         <div>圖形後端無法啟動。請更新瀏覽器到最新版後重新整理；\
                         iPad / iPhone 需要 iPadOS / iOS 15 以上，\
                         如果裝置無法更新，請改用電腦版 Drawing123D。</div>\
                         <div class=\"detail\"></div></div>",
                    );
                    if let Ok(Some(detail)) = loading.query_selector(".detail") {
                        detail.set_text_content(Some(&format!("{err:?}")));
                    }
                }
            }
        }
    });
}

