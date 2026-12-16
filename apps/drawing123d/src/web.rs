#![cfg(target_arch = "wasm32")]

use std::sync::{Mutex, OnceLock};
use wasm_bindgen::JsCast;

pub enum WebAction {
    OpenD123 {
        name: String,
        bytes: Vec<u8>,
    },
    /// 統一「匯入…」（0.30.6）：依副檔名在畫面端分流既有流程
    ImportAny {
        name: String,
        bytes: Vec<u8>,
    },
    /// 組裝匯入；target 為 None 是新匯入，Some(id) 是重新匯入該組裝節點
    ImportStepAssembly {
        name: String,
        bytes: Vec<u8>,
        target: Option<String>,
    },
    /// 自訂貼圖上傳（0.3 階段 C，png/jpeg）
    UploadTexture {
        name: String,
        bytes: Vec<u8>,
    },
    /// 使用者上傳的字型檔（.ttf／.otf／.ttc），只存記憶體
    LoadFont {
        name: String,
        bytes: Vec<u8>,
    },
    /// showSaveFilePicker 寫檔完成；project=true 是存 .d123，
    /// message 是匯出完成訊息（存檔訊息由畫面端依 name 組）
    SaveFinished {
        name: String,
        project: bool,
        message: Option<String>,
    },
    /// 瀏覽器不支援 showSaveFilePicker（Firefox／Safari）或 picker
    /// 呼叫失敗（例如匯出完成時已無使用者手勢）：bytes 交回畫面端
    /// 先跳命名對話框，確認後再以該檔名下載
    SaveNeedsName {
        name: String,
        bytes: Vec<u8>,
        project: bool,
        message: Option<String>,
    },
    /// 使用者在儲存視窗按取消
    SaveCancelled {
        project: bool,
    },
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
    pick_file_multi(ctx, vec![(filter_name, extensions)], make_action);
}

/// 多格式選檔（0.30.6 統一匯入）：每個 filter 是檔案對話框下拉的一個
/// 選項；rfd 不回傳所選 filter，格式由畫面端依副檔名判斷。
pub fn pick_file_multi(
    ctx: egui::Context,
    filters: Vec<(String, Vec<&'static str>)>,
    make_action: impl FnOnce(String, Vec<u8>) -> WebAction + 'static,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let mut dialog = rfd::AsyncFileDialog::new();
        for (name, extensions) in &filters {
            dialog = dialog.add_filter(name.clone(), extensions);
        }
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

fn js_get(obj: &wasm_bindgen::JsValue, key: &str) -> Option<wasm_bindgen::JsValue> {
    js_sys::Reflect::get(obj, &wasm_bindgen::JsValue::from_str(key)).ok()
}

fn js_call(
    obj: &wasm_bindgen::JsValue,
    method: &str,
    arg: Option<&wasm_bindgen::JsValue>,
) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue> {
    let f = js_get(obj, method)
        .and_then(|v| v.dyn_into::<js_sys::Function>().ok())
        .ok_or_else(|| wasm_bindgen::JsValue::from_str(method))?;
    match arg {
        Some(a) => f.call1(obj, a),
        None => f.call0(obj),
    }
}

async fn js_await(
    v: wasm_bindgen::JsValue,
) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue> {
    let promise = v.dyn_into::<js_sys::Promise>()?;
    wasm_bindgen_futures::JsFuture::from(promise).await
}

enum PickerError {
    Cancelled,
    Failed,
}

/// File System Access API 儲存視窗（Chromium 系）：帶建議檔名與
/// 副檔名類型讓使用者選位置命名，寫入後回傳實際檔名。
async fn picker_save(filename: &str, bytes: &[u8]) -> Result<String, PickerError> {
    let window = web_sys::window().ok_or(PickerError::Failed)?;
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        _ => "application/octet-stream",
    };
    let accept = js_sys::Object::new();
    let exts = js_sys::Array::new();
    exts.push(&wasm_bindgen::JsValue::from_str(&format!(".{ext}")));
    let _ = js_sys::Reflect::set(&accept, &wasm_bindgen::JsValue::from_str(mime), &exts);
    let ty = js_sys::Object::new();
    let _ = js_sys::Reflect::set(
        &ty,
        &wasm_bindgen::JsValue::from_str("description"),
        &wasm_bindgen::JsValue::from_str(&format!(".{ext}")),
    );
    let _ = js_sys::Reflect::set(&ty, &wasm_bindgen::JsValue::from_str("accept"), &accept);
    let types = js_sys::Array::new();
    types.push(&ty);
    let options = js_sys::Object::new();
    let _ = js_sys::Reflect::set(
        &options,
        &wasm_bindgen::JsValue::from_str("suggestedName"),
        &wasm_bindgen::JsValue::from_str(filename),
    );
    let _ = js_sys::Reflect::set(&options, &wasm_bindgen::JsValue::from_str("types"), &types);

    let handle = js_await(
        js_call(&window, "showSaveFilePicker", Some(&options)).map_err(|_| PickerError::Failed)?,
    )
    .await
    .map_err(|e| {
        let name = js_get(&e, "name")
            .and_then(|v| v.as_string())
            .unwrap_or_default();
        if name == "AbortError" {
            PickerError::Cancelled
        } else {
            PickerError::Failed
        }
    })?;
    let name = js_get(&handle, "name")
        .and_then(|v| v.as_string())
        .unwrap_or_else(|| filename.to_owned());
    let writable =
        js_await(js_call(&handle, "createWritable", None).map_err(|_| PickerError::Failed)?)
            .await
            .map_err(|_| PickerError::Failed)?;
    let data = js_sys::Uint8Array::from(bytes);
    js_await(js_call(&writable, "write", Some(&data)).map_err(|_| PickerError::Failed)?)
        .await
        .map_err(|_| PickerError::Failed)?;
    js_await(js_call(&writable, "close", None).map_err(|_| PickerError::Failed)?)
        .await
        .map_err(|_| PickerError::Failed)?;
    Ok(name)
}

fn has_save_picker() -> bool {
    web_sys::window()
        .and_then(|w| js_get(&w, "showSaveFilePicker"))
        .is_some_and(|v| v.is_function())
}

/// WASM 存檔／匯出：優先開瀏覽器儲存視窗命名（showSaveFilePicker），
/// 不支援或呼叫失敗時把 bytes 交回畫面端跳命名對話框再下載，
/// 不再直接以 untitled／固定檔名下載。結果經 WebAction 回報。
pub fn save_bytes(
    ctx: egui::Context,
    filename: String,
    bytes: Vec<u8>,
    project: bool,
    message: Option<String>,
) {
    if !has_save_picker() {
        push_action(WebAction::SaveNeedsName {
            name: filename,
            bytes,
            project,
            message,
        });
        ctx.request_repaint();
        return;
    }
    wasm_bindgen_futures::spawn_local(async move {
        let action = match picker_save(&filename, &bytes).await {
            Ok(name) => WebAction::SaveFinished {
                name,
                project,
                message,
            },
            Err(PickerError::Cancelled) => WebAction::SaveCancelled { project },
            Err(PickerError::Failed) => WebAction::SaveNeedsName {
                name: filename,
                bytes,
                project,
                message,
            },
        };
        push_action(action);
        ctx.request_repaint();
    });
}

/// 偵測瀏覽器是否具備可用的 WebGPU API；舊設備或不支援時自動降級為 WebGL2。
pub async fn detect_supported_backends() -> wgpu::Backends {
    let Some(window) = web_sys::window() else {
        return wgpu::Backends::GL;
    };
    let nav = window.navigator();
    let gpu = js_sys::Reflect::get(&nav, &wasm_bindgen::JsValue::from_str("gpu")).ok();
    let has_gpu = gpu
        .as_ref()
        .is_some_and(|v| !v.is_undefined() && !v.is_null());
    if !has_gpu {
        return wgpu::Backends::GL;
    }
    // 進一步確認 requestAdapter() 真的能取得 adapter（部分舊 GPU 雖有 navigator.gpu 但 adapter 為 null）
    let req_fn = gpu
        .as_ref()
        .and_then(|g| {
            js_sys::Reflect::get(g, &wasm_bindgen::JsValue::from_str("requestAdapter")).ok()
        })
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

/// 瀏覽器 localStorage 讀取（偏好持久化：語系、預設單位）。
/// 任何失敗（隱私模式、被封鎖）都靜默回 None，不影響啟動。
pub fn local_storage_get(key: &str) -> Option<String> {
    web_sys::window()?
        .local_storage()
        .ok()??
        .get_item(key)
        .ok()?
}

pub fn local_storage_set(key: &str, value: &str) {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item(key, value);
    }
}
