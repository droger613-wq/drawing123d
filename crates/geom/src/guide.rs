//! 解說：一步一步介紹模型。每一步選場景、鏡頭、動畫、要標示的零件，再寫說明。
//!
//! 步驟跨場景，所以屬於整份文件，不在任何一個場景裡。

use crate::anim::AnimTarget;
use crate::figure::{FigureAct, check_acts};
use crate::guide_sound::{GuideMusic, SoundClip};
use crate::interact::CameraShot;
use crate::viewer_html::ViewerLang;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// 說明最多幾個字，手機一眼看得完。
pub const TEXT_MAX: usize = 160;
/// 一步最多幾個選項、每個最多幾個字：手機上一列一個還放得下。
pub const CHOICE_MAX: usize = 6;
pub const LABEL_MAX: usize = 40;
/// 自己填的停留秒數範圍。
pub const STEP_SECS: std::ops::RangeInclusive<f64> = 0.5..=600.0;
/// 從上一步的鏡頭移到這一步要幾秒；移到了才開始播動畫與計時。桌面、HTML 都一樣。
pub const LEAD: f64 = 1.0;
/// 自動算的最少停這麼久。
const SHORTEST: f64 = 2.5;
/// 看完說明後多留的時間，以及動畫播完後多留的時間。
const READ_REST: f64 = 1.5;
const CLIP_REST: f64 = 0.8;
/// 旁白說完後多留的時間。
const VOICE_REST: f64 = 0.6;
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
    /// 人物要做的事。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acts: Vec<FigureAct>,
    /// 說明。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// 英文說明；其中一種沒寫時用另一種。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text_en: String,
    /// 旁白：[`Guide::sounds`] 裡的 id，中英文各一段。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_en: Option<String>,
    /// 停留幾秒；沒有時照說明、旁白、動畫與鏡頭移動自動算。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Next::is_button")]
    pub next: Next,
}

/// 看的人怎麼到下一步；下一步是清單的下一個。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Next {
    /// 按「下一步」。
    #[default]
    Button,
    /// 停夠了就換。
    Auto,
    /// 點標示的零件。
    Mark,
    /// 從幾個選項挑一個，各去不同的步驟。
    Choice(Vec<Choice>),
    /// 解說到這裡結束。
    End,
}

impl Next {
    fn is_button(&self) -> bool {
        *self == Self::Button
    }

    pub fn choices(&self) -> &[Choice] {
        match self {
            Self::Choice(list) => list,
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text_en: String,
    /// 去哪一步的 id；沒有就是結束解說。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// 照語言挑一種；那一種沒寫就用另一種。
fn say<'a>(zh: &'a str, en: &'a str, lang: ViewerLang) -> &'a str {
    let (first, other) = if lang == ViewerLang::En { (en, zh) } else { (zh, en) };
    if first.trim().is_empty() { other } else { first }
}

impl GuideStep {
    pub fn say(&self, lang: ViewerLang) -> &str {
        say(&self.text, &self.text_en, lang)
    }
}

impl Choice {
    pub fn say(&self, lang: ViewerLang) -> &str {
        say(&self.text, &self.text_en, lang)
    }
}

/// 觀看時這一步實際怎麼往下走。
#[derive(Clone, Debug, PartialEq)]
pub enum Leave<'a> {
    Button,
    Auto,
    Mark,
    Choices(Vec<&'a Choice>),
    End,
}

impl Leave<'_> {
    /// 只留是哪一種，不帶選項。
    pub fn kind(&self) -> Leave<'static> {
        match self {
            Self::Button => Leave::Button,
            Self::Auto => Leave::Auto,
            Self::Mark => Leave::Mark,
            Self::Choices(_) => Leave::Choices(Vec::new()),
            Self::End => Leave::End,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    #[serde(default)]
    pub steps: Vec<GuideStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<GuideMusic>,
    /// 旁白與自選配樂的聲音。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<SoundClip>,
}

impl Guide {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn step(&self, id: &str) -> Option<&GuideStep> {
        self.steps.iter().find(|s| s.id == id)
    }

    /// 第 `index` 步怎麼往下走。`marked` 是標示的零件看得到、點得到。
    /// 去的步驟已經刪掉或沒寫字的選項不算；一個都不剩時，和點不到零件一樣改成按「下一步」。
    pub fn leave(&self, index: usize, marked: bool) -> Leave<'_> {
        let next = &self.steps[index].next;
        let usable = |c: &&Choice| !self.choice_lost(c) && !c.say(ViewerLang::ZhTw).trim().is_empty();
        let choices: Vec<_> = next.choices().iter().filter(usable).collect();
        match next {
            _ if !choices.is_empty() => Leave::Choices(choices),
            Next::End => Leave::End,
            _ if index + 1 == self.steps.len() => Leave::End,
            Next::Auto => Leave::Auto,
            Next::Mark if marked => Leave::Mark,
            _ => Leave::Button,
        }
    }

    /// 選項要去的步驟已經不在。
    pub fn choice_lost(&self, choice: &Choice) -> bool {
        choice.to.as_ref().is_some_and(|to| self.step(to).is_none())
    }

    /// 說明與選項兩種語言都有寫。
    pub fn bilingual(&self) -> bool {
        let texts = |s: &GuideStep| {
            let choices = s.next.choices();
            let zh = !s.text.is_empty() || choices.iter().any(|c| !c.text.is_empty());
            (zh, !s.text_en.is_empty() || choices.iter().any(|c| !c.text_en.is_empty()))
        };
        self.steps.iter().any(|s| texts(s).0) && self.steps.iter().any(|s| texts(s).1)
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
            let longest = |a: &str, b: &str| a.chars().count().max(b.chars().count());
            if longest(&s.text, &s.text_en) > TEXT_MAX {
                return Err("解說步驟的說明最多 160 字".into());
            }
            if s.next.choices().len() > CHOICE_MAX {
                return Err("一個解說步驟最多 6 個選項".into());
            }
            if s.next.choices().iter().any(|c| longest(&c.text, &c.text_en) > LABEL_MAX) {
                return Err("解說選項的文字最多 40 字".into());
            }
            check_acts(&s.acts)?;
            if let Some(view) = &s.view {
                view.check_view()?;
            }
        }
        self.check_sounds()
    }
}

/// 讀完一段文字大約要幾秒：中文照字數、英文照單字數。
fn read_secs(text: &str) -> f64 {
    let wide = |c: char| c as u32 >= 0x2E80;
    let glyphs = text.chars().filter(|c| wide(*c) && c.is_alphanumeric()).count();
    let words = text.split(|c: char| wide(c) || c.is_whitespace()).filter(|w| w.chars().any(char::is_alphanumeric)).count();
    glyphs as f64 / GLYPHS + words as f64 / WORDS
}

/// 自動算的停留秒數：兩種語言的說明都讀得完、旁白說得完、動畫播得完、鏡頭也走得完，取到半秒。
pub fn auto_secs(texts: [&str; 2], voice: Option<f64>, clip: Option<f64>, path: Option<f64>) -> f64 {
    let voice = voice.map_or(0.0, |v| v + VOICE_REST);
    let clip = clip.map_or(0.0, |v| v + CLIP_REST);
    let longest = (texts.into_iter().map(read_secs).fold(0.0, f64::max) + READ_REST).max(voice).max(clip).max(path.unwrap_or(0.0)).max(SHORTEST);
    ((longest * 2.0).ceil() / 2.0).min(*STEP_SECS.end())
}

#[cfg(test)]
#[path = "guide_tests.rs"]
mod tests;
