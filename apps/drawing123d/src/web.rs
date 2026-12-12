#![cfg(target_arch = "wasm32")]

use std::sync::{Mutex, OnceLock};
use wasm_bindgen::JsCast;

pub enum WebAction {
    OpenD123 { name: String, bytes: Vec<u8> },
    Import2d { name: String, bytes: Vec<u8> },
    ImportStl { name: String, bytes: Vec<u8> },
    ImportStep { name: String, bytes: Vec<u8> },
    /// 組裝匯入；target 為 None 是新匯入，Some(id) 是重新匯入該組裝節點
    ImportStepAssembly { name: String, bytes: Vec<u8>, target: Option<String> },
    Import123dx { name: String, bytes: Vec<u8> },
    /// 使用者上傳的字型檔（.ttf／.otf／.ttc），只存記憶體
    LoadFont { name: String, bytes: Vec<u8> },
}

fn action_queue() -> &'static Mutex<Vec<WebAction>> {
    static QUEUE: OnceLock<Mutex<Vec<WebAction>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn push_action(action: WebAction) {
    if let Ok(mut q) = action_queue().lock() {
        q.push(action);
    }
}

pub fn drain_actions() -> Vec<WebAction> {
    if let Ok(mut q) = action_queue().lock() {
        std::mem::take(&mut *q)
    } else {
        Vec::new()
    }
}

pub fn pick_file(
    ctx: egui::Context,
    filter_name: String,
    extensions: Vec<&'static str>,
    make_action: impl FnOnce(String, Vec<u8>) -> WebAction + 'static,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let dialog = rfd::AsyncFileDialog::new().add_filter(filter_name, &extensions);
        let Some(file) = dialog.pick_file().await else {
            return;
        };
        let name = file.file_name();
        let bytes = file.read().await;
        push_action(make_action(name, bytes));
        ctx.request_repaint();
    });
}

pub fn download_bytes(filename: &str, bytes: &[u8]) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let array = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::new();
    parts.push(&array.buffer());
    let props = web_sys::BlobPropertyBag::new();
    props.set_type("application/octet-stream");
    let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &props) else {
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return;
    };
    if let Ok(el) = document.create_element("a")
        && let Ok(a) = el.dyn_into::<web_sys::HtmlAnchorElement>()
    {
        a.set_href(&url);
        a.set_download(filename);
        if let Some(body) = document.body() {
            let _ = body.append_child(&a);
            a.click();
            let _ = body.remove_child(&a);
        }
    }
    let _ = web_sys::Url::revoke_object_url(&url);
}

/// 偵測瀏覽器是否具備可用的 WebGPU API；舊設備或不支援時自動降級為 WebGL2。
pub async fn detect_supported_backends() -> wgpu::Backends {
    let Some(window) = web_sys::window() else {
        return wgpu::Backends::GL;
    };
    let nav = window.navigator();
    let gpu = js_sys::Reflect::get(&nav, &wasm_bindgen::JsValue::from_str("gpu")).ok();
    let has_gpu = gpu.as_ref().is_some_and(|v| !v.is_undefined() && !v.is_null());
    if !has_gpu {
        return wgpu::Backends::GL;
    }
    // 進一步確認 requestAdapter() 真的能取得 adapter（部分舊 GPU 雖有 navigator.gpu 但 adapter 為 null）
    let req_fn = gpu
        .as_ref()
        .and_then(|g| js_sys::Reflect::get(g, &wasm_bindgen::JsValue::from_str("requestAdapter")).ok())
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    if let (Some(g), Some(f)) = (gpu.as_ref(), req_fn)
        && let Ok(promise_val) = f.call0(g)
        && let Ok(promise) = promise_val.dyn_into::<js_sys::Promise>()
        && let Ok(adapter) = wasm_bindgen_futures::JsFuture::from(promise).await
        && !adapter.is_undefined()
        && !adapter.is_null()
    {
        return wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL;
    }
    wgpu::Backends::GL
}

pub fn build_web_options(backends: wgpu::Backends) -> eframe::WebOptions {
    let mut opts = eframe::WebOptions::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(mut setup) = opts.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = backends;
        setup.device_descriptor = std::sync::Arc::new(|adapter| {
            let base_limits = if adapter.get_info().backend == wgpu::Backend::Gl {
                wgpu::Limits::downlevel_webgl2_defaults()
            } else {
                wgpu::Limits::downlevel_defaults()
            };
            wgpu::DeviceDescriptor {
                label: Some("drawing123d_web_device"),
                required_features: wgpu::Features::empty(),
                required_limits: base_limits.using_resolution(adapter.limits()),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
            }
        });
        opts.wgpu_options.wgpu_setup = eframe::egui_wgpu::WgpuSetup::CreateNew(setup);
    }
    opts
}

pub fn init_cadrum_wasm() {
    drawing123d_engine::init_wasm();
}
