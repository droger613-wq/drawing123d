//! `guide.json`：檢視器用的解說換成外掛讀的寫法——動畫用 id，人物的演出用在 GLB 裡的第幾段。

use super::BevyScene;
use crate::viewer_html::ViewerLang;
use serde_json::{Value, json};
use std::ops::Range;

/// 按鈕上的字；和 `tools/glb-viewer/src/labels.js` 相同。
fn words() -> Value {
    json!([
        {
            "open": "看解說", "back": "上一步", "next": "下一步", "again": "從頭看", "auto": "自動播放",
            "close": "結束解說", "mark": "點亮起來的零件", "other": "English", "sound": "聲音",
        },
        {
            "open": "Guide", "back": "Back", "next": "Next", "again": "Start over", "auto": "Auto play",
            "close": "Close guide", "mark": "Tap the glowing part", "other": "中文", "sound": "Sound",
        },
    ])
}

fn reels(scene: &BevyScene) -> usize {
    let takes = scene.acts.and_then(Value::as_array).into_iter().flatten();
    takes.filter_map(|t| t["reels"].as_array()).map(Vec::len).sum()
}

/// 每個場景的演出在 GLB 裡是哪幾段；接在全部場景的段落後面。
pub(super) fn act_files(scenes: &[BevyScene]) -> Vec<Range<usize>> {
    let mut next = scenes.iter().flat_map(|s| s.clips).filter(|a| !a.channels.is_empty()).count();
    let one = |s: &BevyScene| {
        let start = next;
        next += reels(s);
        start..next
    };
    scenes.iter().map(one).collect()
}

/// `guide` 是 `Doc::guide_viewer` 的結果。
pub(super) fn guide_json(guide: &Value, scenes: &[BevyScene], lang: ViewerLang) -> Value {
    let mut out = guide.clone();
    for step in out["steps"].as_array_mut().into_iter().flatten() {
        let scene = step["scene"].as_u64().and_then(|i| scenes.get(i as usize));
        let clip = step["clip"].as_u64().and_then(|i| scene?.clips.get(i as usize));
        // 檢視器是第幾段；沒有東西會動的段落不在 GLB 裡，外掛用 id 找
        if let (Some(clip), Some(step)) = (clip, step.as_object_mut()) {
            step.insert("clip".into(), clip.extras["d123_clip_id"].clone());
        }
    }
    out["english"] = json!(lang == ViewerLang::En);
    out["words"] = words();
    out["acts"] = scenes.iter().zip(act_files(scenes)).map(|(s, files)| acts(s, files)).collect();
    out
}

fn acts(scene: &BevyScene, mut files: Range<usize>) -> Value {
    let mut takes = scene.acts.cloned().unwrap_or_else(|| json!([]));
    let list = takes.as_array_mut().into_iter().flatten();
    for reel in list.filter_map(|t| t["reels"].as_array_mut()).flatten() {
        *reel = json!({ "file": files.next(), "again": reel["again"] });
    }
    takes
}
