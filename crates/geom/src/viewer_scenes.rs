//! 多個場景放進同一份離線 HTML。每個場景各有一份 GLB，切成小段後相同的只放一次，
//! 場景之間共用的模型與貼圖才不會重複佔檔案大小。

use serde_json::{Value, json};
use std::collections::HashMap;

/// 一個場景的內容。
#[derive(Clone, Debug)]
pub struct ViewerScene<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub glb: &'a [u8],
    /// 同 [`crate::viewer_html::ViewerParts`] 的 `clips`、`interact` 與 `camera`。
    pub clips: &'a [Value],
    pub interact: Option<&'a Value>,
    pub camera: Option<&'a Value>,
    /// 入口：`{ id, at, turn, node }`，`node` 是從這裡出現的物件在 GLB 裡的節點編號。
    pub entries: &'a [Value],
    /// 同 [`crate::viewer_html::ViewerParts::acts`]。
    pub acts: Option<&'a Value>,
}

/// 小於這個大小的不另外切開，省得記一堆零碎的編號。
const MIN_PIECE: usize = 1024;

fn number(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// 大的 bufferView 各成一段的切點；看不懂的檔案整份一段。
fn cuts(glb: &[u8]) -> Option<Vec<usize>> {
    let json_len = number(glb, 12)?;
    let root: Value = serde_json::from_slice(glb.get(20..20 + json_len)?).ok()?;
    let bin = 20 + json_len + 8;
    let mut out = Vec::new();
    for view in root["bufferViews"].as_array()? {
        let from = bin + view["byteOffset"].as_u64().unwrap_or(0) as usize;
        let to = from + view["byteLength"].as_u64()? as usize;
        if to > glb.len() {
            return None;
        }
        if to - from >= MIN_PIECE {
            out.extend([from, to]);
        }
    }
    out.sort_unstable();
    Some(out)
}

/// 不重複的段落，以及每個 GLB 依序由哪幾段接起來。
pub(crate) fn share<'a>(glbs: impl Iterator<Item = &'a [u8]>) -> (Vec<&'a [u8]>, Vec<Vec<usize>>) {
    let mut pieces: Vec<&[u8]> = Vec::new();
    let mut known: HashMap<&[u8], usize> = HashMap::new();
    let lists = glbs.map(|glb| {
        let mut at = 0;
        let ends = cuts(glb).unwrap_or_default().into_iter().chain([glb.len()]);
        let mut list = Vec::new();
        for end in ends {
            if end <= at {
                continue;
            }
            let piece = &glb[at..end];
            at = end;
            list.push(*known.entry(piece).or_insert_with(|| {
                pieces.push(piece);
                pieces.len() - 1
            }));
        }
        list
    });
    let lists = lists.collect();
    (pieces, lists)
}

/// 設定裡的 `scenes` 與要內嵌的模型段落（一段一行）。
pub(crate) fn pack(scenes: &[ViewerScene<'_>]) -> (Value, String) {
    let (pieces, lists) = share(scenes.iter().map(|s| s.glb));
    let list: Vec<Value> = scenes
        .iter()
        .zip(lists)
        .map(|(s, parts)| {
            json!({
                "id": s.id,
                "name": s.name,
                "clips": s.clips,
                "interact": s.interact,
                "camera": s.camera,
                "entries": s.entries,
                "acts": s.acts,
                "parts": parts,
            })
        })
        .collect();
    let lines: Vec<String> = pieces.into_iter().map(crate::b64::encode).collect();
    (list.into(), lines.join("\n"))
}

#[cfg(test)]
#[path = "viewer_scenes_tests.rs"]
mod tests;
