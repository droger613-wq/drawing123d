//! 離線單檔 HTML（0.32.0，規劃 6.1）：把 GLB、檢視器與設定內嵌成一份
//! HTML，斷網直接開本機檔即可旋轉、播放、暫停、重播、拖曳時間軸與換段。
//!
//! 檢視器：three.js 0.187.0（MIT）的 WebGLRenderer、GLTFLoader、
//! OrbitControls、RoomEnvironment，加上 `tools/glb-viewer/src/viewer.js`，
//! 以 esbuild 打包成單一 IIFE（`assets/glb_viewer.js`，授權聲明保留在檔尾）。
//! 檢視器與 GLB 寫出器分開維護：重建檢視器只需在 `tools/glb-viewer` 執行
//! `npm install && npm run build`。

use crate::viewer_scenes::{ViewerScene, pack};
use serde_json::{Value, json};

/// 打包好的檢視器（three.js 0.187.0，MIT）。
pub const VIEWER_JS: &str = include_str!("../assets/glb_viewer.js");
/// 即時物理（rapier.js 0.21.0，Apache-2.0），用到時才放進檔案。
const PHYSICS_JS: &str = include_str!("../assets/glb_physics.js");
/// 物理引擎本體，gzip 壓縮。
const PHYSICS_ENGINE: &[u8] = include_bytes!("../assets/glb_physics.wasm.gz");
/// 檢視器使用的 three.js 版本。
pub const THREE_VERSION: &str = "0.187.0";

/// HTML 介面語言。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerLang {
    ZhTw,
    En,
}

/// HTML 匯出樣式（0.33.5）：一般模式（格線＋邊線、無環境反射）或
/// 渲染樣式（環境光＋PBR 質感、無格線邊線，0.32 原本的固定樣式）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewerStyle {
    Normal,
    #[default]
    Render,
}

impl ViewerStyle {
    pub fn code(self) -> &'static str {
        match self {
            ViewerStyle::Normal => "normal",
            ViewerStyle::Render => "render",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code.trim().to_ascii_lowercase().as_str() {
            "normal" | "general" => Some(ViewerStyle::Normal),
            "render" => Some(ViewerStyle::Render),
            _ => None,
        }
    }
}

impl ViewerLang {
    pub fn from_code(code: &str) -> Self {
        if code.to_ascii_lowercase().starts_with("zh") {
            ViewerLang::ZhTw
        } else {
            ViewerLang::En
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            ViewerLang::ZhTw => "zh-TW",
            ViewerLang::En => "en",
        }
    }
}

/// 在 `<script>` 內嵌文字時避免提早結束標籤。
fn script_safe(s: &str) -> String {
    s.replace("</", "<\\/")
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 模型以外的內容。
#[derive(Clone, Copy, Debug, Default)]
pub struct ViewerParts<'a> {
    /// 依 GLB `animations` 的順序列出各段的附加資料
    /// （播放模式、原段長等；GLTFLoader 不讀 animation.extras，所以另外帶）。
    pub clips: &'a [Value],
    /// [`crate::interact::viewer_setup`] 的結果，有值時可直接拖動物件。
    pub interact: Option<&'a Value>,
    /// [`crate::interact::CameraSetup::viewer`] 的結果。
    pub camera: Option<&'a Value>,
    /// 解說步驟，由 `Doc::guide_viewer` 產生；有值時打開就從解說開始。
    pub guide: Option<&'a Value>,
    /// 解說裡人物的各種演法，由 [`crate::figure::Script::bake`] 產生。
    pub acts: Option<&'a Value>,
}

/// 組成單檔 HTML。
pub fn viewer_html(glb: &[u8], title: &str, lang: ViewerLang, style: ViewerStyle, parts: ViewerParts<'_>) -> String {
    let ViewerParts { clips, interact, camera, guide, acts } = parts;
    let config = json!({ "clips": clips, "interact": interact, "camera": camera, "guide": guide, "acts": acts });
    let model = Embedded { id: "d123-glb", text: &crate::b64::encode(glb) };
    page(title, lang, style, config, model, has_physics(interact))
}

/// 同 [`viewer_html`]，放進好幾個場景，從第 `start` 個開始；`guide` 同 [`ViewerParts::guide`]。
pub fn viewer_html_scenes(
    title: &str,
    lang: ViewerLang,
    style: ViewerStyle,
    scenes: &[ViewerScene<'_>],
    start: usize,
    guide: Option<&Value>,
) -> String {
    let (list, parts) = pack(scenes);
    let physics = scenes.iter().any(|s| has_physics(s.interact));
    let config = json!({ "scenes": list, "start": start, "guide": guide });
    page(title, lang, style, config, Embedded { id: "d123-parts", text: &parts }, physics)
}

fn has_physics(interact: Option<&Value>) -> bool {
    interact.is_some_and(|i| i.get("physics").is_some())
}

/// 內嵌的模型，`id` 決定檢視器怎麼讀（`tools/glb-viewer/src/embedded.js`）。
struct Embedded<'a> {
    id: &'a str,
    text: &'a str,
}

fn page(title: &str, lang: ViewerLang, style: ViewerStyle, mut config: Value, model: Embedded<'_>, physics: bool) -> String {
    const GENERATOR: &str = concat!("Drawing123D ", env!("CARGO_PKG_VERSION"));
    config["lang"] = lang.tag().into();
    config["style"] = style.code().into();
    config["title"] = title.into();
    config["three"] = THREE_VERSION.into();
    config["generator"] = GENERATOR.into();
    let title = html_escape(title);
    let mut out = String::with_capacity(VIEWER_JS.len() + model.text.len() + 4096);
    out.push_str("<!DOCTYPE html>\n<html lang=\"");
    out.push_str(lang.tag());
    out.push_str("\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"generator\" content=\"");
    out.push_str(GENERATOR);
    out.push_str("\">\n<title>");
    out.push_str(&title);
    out.push_str("</title>\n<style>\n");
    // 一般模式背景較白（近似程式內一般模式），渲染樣式維持原淺灰
    let style_css = if style == ViewerStyle::Normal {
        STYLE.replace("background:#eef1f5", "background:#f4f7fa")
    } else {
        STYLE.to_owned()
    };
    out.push_str(&style_css);
    out.push_str("</style>\n</head>\n<body>\n<div id=\"d123-view\"></div>\n<div id=\"d123-bar\">\n<span class=\"d123-title\">");
    out.push_str(&title);
    out.push_str("</span>\n");
    out.push_str(BAR);
    out.push_str("</div>\n<div id=\"d123-help\"></div>\n<div id=\"d123-msg\"></div>\n<div id=\"d123-text\" hidden></div>\n<script id=\"d123-config\" type=\"application/json\">");
    out.push_str(&script_safe(&config.to_string()));
    out.push_str("</script>\n<script id=\"");
    out.push_str(model.id);
    out.push_str("\" type=\"application/octet-stream\">");
    out.push_str(model.text);
    out.push_str("</script>\n");
    if physics {
        out.push_str("<script id=\"d123-physics\" type=\"application/octet-stream\">");
        out.push_str(&crate::b64::encode(PHYSICS_ENGINE));
        out.push_str("</script>\n<script>\n");
        out.push_str(PHYSICS_JS);
        out.push_str("\n</script>\n");
    }
    out.push_str("<script>\n");
    // 打包檔不含 `</`（測試確認），原樣內嵌
    out.push_str(VIEWER_JS);
    out.push_str("\n</script>\n</body>\n</html>\n");
    out
}

const STYLE: &str = r#"html,body{margin:0;height:100%;overflow:hidden;font:14px system-ui,-apple-system,"Segoe UI","Noto Sans TC",sans-serif;color:#1f2933;background:#eef1f5}
#d123-view{position:absolute;inset:0 0 52px 0}
#d123-view canvas{width:100%;height:100%;display:block}
#d123-bar{position:absolute;left:0;right:0;bottom:0;height:52px;display:flex;align-items:center;gap:10px;padding:0 12px;box-sizing:border-box;background:#fff;border-top:1px solid #d5dbe3}
#d123-bar button,#d123-bar select{font:inherit;padding:5px 10px;border:1px solid #c3ccd8;border-radius:6px;background:#f7f9fb;cursor:pointer;white-space:nowrap}
#d123-bar button:disabled,#d123-bar select:disabled{opacity:.5;cursor:default}
#d123-time{flex:1;min-width:80px}
#d123-time-label{font-variant-numeric:tabular-nums;min-width:110px;text-align:right}
#d123-help[data-drag="1"]{font-size:13px;padding:5px 9px;border-radius:6px;background:#ffffffd9}
.d123-title{font-weight:600;max-width:22%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
#d123-help{position:absolute;left:12px;top:10px;font-size:12px;color:#5b6775;pointer-events:none}
#d123-text{position:absolute;left:50%;top:48px;transform:translateX(-50%);max-width:80%;padding:8px 18px;border-radius:10px;background:#ffffffe6;box-shadow:0 2px 10px #0002;font-size:22px;font-weight:600;text-align:center;overflow-wrap:anywhere;pointer-events:none}
#d123-aim{position:absolute;left:50%;top:50%;width:22px;height:22px;transform:translate(-50%,-50%);pointer-events:none;filter:drop-shadow(0 0 1px #000);background:linear-gradient(#fff,#fff) 50% 0/2px 7px,linear-gradient(#fff,#fff) 50% 100%/2px 7px,linear-gradient(#fff,#fff) 0 50%/7px 2px,linear-gradient(#fff,#fff) 100% 50%/7px 2px;background-repeat:no-repeat}
#d123-aim[hidden],#d123-text[hidden],#d123-ask[hidden],#d123-stick[hidden],#d123-buttons[hidden]{display:none}
#d123-stick,#d123-buttons{position:absolute;bottom:20px;touch-action:none;user-select:none;-webkit-user-select:none;-webkit-touch-callout:none;-webkit-tap-highlight-color:transparent}
#d123-stick{left:max(20px,env(safe-area-inset-left));width:128px;height:128px;box-sizing:border-box;border-radius:50%;background:#ffffff8c;border:2px solid #2563eb66;display:grid;place-items:center}
#d123-stick div{width:56px;height:56px;border-radius:50%;background:#2563ebd9;box-shadow:0 2px 8px #0003;pointer-events:none}
#d123-buttons{right:max(20px,env(safe-area-inset-right));max-width:calc(100% - 200px);display:flex;flex-flow:row-reverse wrap-reverse;gap:12px;pointer-events:none}
#d123-buttons button{pointer-events:auto;touch-action:none;min-width:64px;max-width:100%;height:64px;padding:0 14px;border-radius:32px;border:2px solid #2563eb66;background:#ffffffd9;color:#1e3a8a;font:inherit;font-size:17px;font-weight:600;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;cursor:pointer}
#d123-buttons button:active{background:#2563eb;color:#fff}
#d123-ask{position:absolute;left:50%;top:112px;transform:translateX(-50%);max-width:86%;box-sizing:border-box;padding:14px 18px;border-radius:10px;background:#fff;box-shadow:0 4px 18px #0003;overflow-wrap:anywhere}
#d123-ask label{display:block;margin-bottom:10px;font-size:16px;font-weight:600}
#d123-ask div{display:flex;gap:8px}
#d123-ask input{flex:1;min-width:0;font:inherit;font-size:16px;padding:6px 10px;border:1px solid #c3ccd8;border-radius:6px}
#d123-ask button{font:inherit;padding:6px 14px;border:0;border-radius:6px;background:#1a5fb4;color:#fff;cursor:pointer;white-space:nowrap}
#d123-bar [hidden],[data-guide] #d123-bar,[data-guide] #d123-help,#d123-guide[hidden],#d123-guide-top[hidden],#d123-guide [hidden],#d123-mark[hidden]{display:none}
#d123-guide{position:absolute;z-index:2;left:50%;bottom:max(16px,env(safe-area-inset-bottom));transform:translateX(-50%);width:min(720px,calc(100% - 24px));box-sizing:border-box;padding:14px 18px;border-radius:14px;background:#0f2036ee;color:#fff;font-size:17px;line-height:1.5}
#d123-guide p{margin:0 0 10px;white-space:pre-line;overflow-wrap:anywhere}
#d123-guide-choices{display:grid;gap:8px;margin-bottom:10px}
#d123-guide #d123-guide-choices button{text-align:left;padding:8px 16px;background:#ffffff1f;overflow-wrap:anywhere}
#d123-guide-hint{color:#fbbf24;font-size:16px}
#d123-mark[data-tap]{pointer-events:auto;cursor:pointer}
#d123-guide-row{display:flex;gap:8px;align-items:center}
#d123-guide-count{display:flex;gap:5px;margin-right:auto}
#d123-guide-count i{width:9px;height:9px;border-radius:50%;background:#ffffff4d}
#d123-guide-count .on{background:#fbbf24}
#d123-guide button{min-height:44px;padding:0 16px;border:1px solid #ffffff70;border-radius:9px;background:none;color:#fff;font:inherit;font-size:16px;cursor:pointer}
#d123-guide #d123-guide-next{background:#fff;color:#0f2036;border-color:#fff;font-weight:700}
#d123-guide-top{position:absolute;z-index:2;right:12px;top:12px;display:flex;gap:6px}
#d123-guide-top button{min-height:40px;padding:0 12px;border:1px solid #c9d5e2;border-radius:7px;background:#fff;color:#22313f;font:inherit;cursor:pointer}
#d123-guide-top button[aria-pressed=true]{background:#c6e0fc;border-color:#5f97d6;font-weight:700}
#d123-mark{position:absolute;transform:translate(-50%,calc(-100% - 12px));padding:4px 11px;border-radius:7px;background:#d95f02;color:#fff;font-weight:700;white-space:nowrap;pointer-events:none}
#d123-mark::after{content:"";position:absolute;left:50%;top:100%;margin-left:-6px;border:6px solid transparent;border-top-color:#d95f02}
#d123-curtain{position:absolute;inset:0;z-index:1;background:#000;opacity:0}
#d123-msg{position:absolute;left:12px;top:46px;color:#b42318}
@media (max-width:640px){.d123-title,#d123-help:not([data-drag="1"]){display:none}#d123-bar{gap:6px;padding:0 8px}#d123-time-label{min-width:0}#d123-bar[data-drag="1"] .d123-ctl{display:none}#d123-bar[data-drag="1"]>label{margin-right:auto}#d123-msg{top:66px}#d123-text{top:96px;font-size:19px}#d123-ask{top:176px}#d123-bar[data-many]:not([data-drag="1"]){height:auto;min-height:52px;flex-wrap:wrap;padding:8px}}
"#;

const BAR: &str = r#"<label hidden><span id="d123-scene-label"></span> <select id="d123-scene"></select></label>
<label class="d123-anim"><span id="d123-clip-label"></span> <select id="d123-clip"></select></label>
<button id="d123-play" class="d123-anim d123-ctl" type="button"></button>
<button id="d123-replay" class="d123-anim d123-ctl" type="button"></button>
<label class="d123-anim d123-ctl"><input id="d123-loop" type="checkbox"> <span id="d123-loop-label"></span></label>
<input id="d123-time" class="d123-anim d123-ctl" type="range" min="0" max="0" step="0.001" value="0">
<span id="d123-time-label" class="d123-anim d123-ctl"></span>
<button id="d123-home" type="button" hidden></button>
<button id="d123-fit" type="button"></button>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_內嵌模型與檢視器_不提早結束_script() {
        let glb = b"glTF\x02\x00\x00\x00 </script> test".to_vec();
        let html = viewer_html(
            &glb,
            "門 <A&B>",
            ViewerLang::ZhTw,
            ViewerStyle::Render,
            ViewerParts { clips: &[json!({"d123_loop_mode": "once"})], ..Default::default() },
        );
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<html lang=\"zh-TW\">"));
        assert!(html.contains("<title>門 &lt;A&amp;B&gt;</title>"));
        assert!(html.contains(&crate::b64::encode(&glb)));
        // 每段 script 只有自己的結束標籤
        assert_eq!(html.matches("</script>").count(), 3);
        // 不需外部資源（離線）
        assert!(!html.contains("src=\"http"));
        assert!(!html.contains("href=\"http"));
        assert!(html.contains("Three.js Authors"));
        assert!(html.contains("SPDX-License-Identifier: MIT"));
        assert!(!VIEWER_JS.contains("</"));
        assert_eq!(ViewerLang::from_code("en-US"), ViewerLang::En);
        assert_eq!(ViewerLang::from_code("zh-TW"), ViewerLang::ZhTw);
        assert!(html.contains("\"style\":\"render\""));
        let normal = viewer_html(&glb, "門", ViewerLang::ZhTw, ViewerStyle::Normal, ViewerParts { interact: Some(&json!({"version": 1})), ..Default::default() });
        assert!(normal.contains("\"interact\":{\"version\":1}"));
        assert!(normal.contains("\"style\":\"normal\""));
        assert!(normal.contains("background:#f4f7fa"));
        assert_eq!(ViewerStyle::from_code("normal"), Some(ViewerStyle::Normal));
        assert_eq!(ViewerStyle::from_code("render"), Some(ViewerStyle::Render));
        assert_eq!(ViewerStyle::from_code("x"), None);
    }

    #[test]
    fn the_physics_engine_is_included_only_when_used() {
        let make = |interact: Value| {
            let parts = ViewerParts { interact: Some(&interact), ..Default::default() };
            viewer_html(b"glTF", "t", ViewerLang::En, ViewerStyle::Render, parts)
        };
        let plain = make(json!({"version": 1}));
        assert!(!plain.contains("id=\"d123-physics\"") && !plain.contains("Dimforge"));
        let physics = make(json!({"version": 1, "physics": {}}));
        assert_eq!(physics.matches("</script>").count(), 5);
        assert!(physics.contains("Copyright Dimforge EURL, SPDX-License-Identifier: Apache-2.0"));
        assert!(!PHYSICS_JS.contains("</"));
        assert_eq!(PHYSICS_ENGINE[..2], [0x1f, 0x8b], "gzip");
    }
}
