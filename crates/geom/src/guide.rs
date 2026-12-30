//! 解說：一步一步介紹模型。每一步選場景、鏡頭、動畫、要標示的零件，再寫說明。
//!
//! 步驟跨場景，所以屬於整份文件，不在任何一個場景裡。

use crate::anim::AnimTarget;
use crate::interact::CameraShot;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// 說明最多幾個字，手機一眼看得完。
pub const TEXT_MAX: usize = 160;
/// 自己填的停留秒數範圍。
pub const STEP_SECS: std::ops::RangeInclusive<f64> = 0.5..=600.0;
/// 從上一步的鏡頭移到這一步要幾秒；移到了才開始播動畫與計時。桌面、HTML 都一樣。
pub const LEAD: f64 = 1.0;
/// 自動算的最少停這麼久。
const SHORTEST: f64 = 2.5;
/// 看完說明後多留的時間，以及動畫播完後多留的時間。
const READ_REST: f64 = 1.5;
const CLIP_REST: f64 = 0.8;
/// 每秒讀幾個中文字、幾個英文單字。
const GLYPHS: f64 = 5.5;
const WORDS: f64 = 2.7;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GuideStep {
    pub id: String,
    /// 場景的 id。
    pub scene: String,
    /// 從哪裡看；`path` 有值時是一段鏡頭移動。沒有時維持上一步的鏡頭。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<CameraShot>,
    /// 播放那個場景的哪一段動畫。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// 要標示的物件。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<AnimTarget>,
    /// 說明。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// 停留幾秒；沒有時照說明、動畫與鏡頭移動自動算。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secs: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    #[serde(default)]
    pub steps: Vec<GuideStep>,
}

impl Guide {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn step(&self, id: &str) -> Option<&GuideStep> {
        self.steps.iter().find(|s| s.id == id)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        for s in &self.steps {
            if s.id.is_empty() || !ids.insert(&s.id) {
                return Err("解說步驟的編號不正確".into());
            }
            if s.secs.is_some_and(|v| !STEP_SECS.contains(&v)) {
                return Err("解說步驟的停留時間要在 0.5～600 秒".into());
            }
            if s.text.chars().count() > TEXT_MAX {
                return Err("解說步驟的說明最多 160 字".into());
            }
            if let Some(view) = &s.view {
                view.check_view()?;
            }
        }
        Ok(())
    }
}

/// 讀完一段文字大約要幾秒：中文照字數、英文照單字數。
fn read_secs(text: &str) -> f64 {
    let wide = |c: char| c as u32 >= 0x2E80;
    let glyphs = text.chars().filter(|c| wide(*c) && c.is_alphanumeric()).count();
    let words = text.split(|c: char| wide(c) || c.is_whitespace()).filter(|w| w.chars().any(char::is_alphanumeric)).count();
    glyphs as f64 / GLYPHS + words as f64 / WORDS
}

/// 自動算的停留秒數：說明讀得完、動畫播得完、鏡頭也走得完，取到半秒。
pub fn auto_secs(text: &str, clip: Option<f64>, path: Option<f64>) -> f64 {
    let clip = clip.map_or(0.0, |v| v + CLIP_REST);
    let longest = (read_secs(text) + READ_REST).max(clip).max(path.unwrap_or(0.0)).max(SHORTEST);
    ((longest * 2.0).ceil() / 2.0).min(*STEP_SECS.end())
}

#[cfg(test)]
#[path = "guide_tests.rs"]
mod tests;
