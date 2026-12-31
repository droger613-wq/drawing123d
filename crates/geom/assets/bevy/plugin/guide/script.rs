//! `guide.json`：解說的步驟、人物的演法、按鈕上的字，以及旁白與配樂。

use crate::setup::Shot;
use geom::interact::CameraPath;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Script {
    /// 同一個場景裡鏡頭移過去要幾秒。
    pub(super) lead: f32,
    pub(super) steps: Vec<Step>,
    /// 旁白與自選的配樂：每秒 22050 點的 ADPCM，寫成 base64。
    #[serde(default)]
    pub(super) sounds: Vec<String>,
    pub(super) music: Option<Music>,
    /// 一開始用英文。
    pub(super) english: bool,
    /// 按鈕上的字：中文與英文。
    pub(super) words: [Words; 2],
    /// 每個場景裡人物的演法。
    pub(super) acts: Vec<Vec<Take>>,
}

#[derive(Deserialize)]
pub(super) struct Step {
    pub(super) scene: usize,
    pub(super) text: String,
    #[serde(default)]
    pub(super) text_en: String,
    /// 停留幾秒。
    pub(super) secs: f32,
    #[serde(default)]
    pub(super) leave: Leave,
    #[serde(default)]
    pub(super) choices: Vec<Choice>,
    pub(super) view: Option<View>,
    /// 動畫段落的 id。
    pub(super) clip: Option<String>,
    pub(super) mark: Option<Marked>,
    voice: Option<usize>,
    voice_en: Option<usize>,
}

/// 怎麼到下一步。
#[derive(Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Leave {
    /// 按「下一步」。
    #[default]
    Button,
    Auto,
    /// 點標示的零件。
    Mark,
    Choice,
    /// 最後一步。
    End,
}

#[derive(Deserialize)]
pub(super) struct Choice {
    text: String,
    #[serde(default)]
    text_en: String,
    /// 去第幾步；沒有就是看完了。
    pub(super) to: Option<usize>,
}

/// 公尺、Y 朝上。
#[derive(Deserialize)]
pub(super) struct View {
    #[serde(flatten)]
    pub(super) shot: Shot,
    /// 錄下的移動。
    #[serde(flatten)]
    pub(super) path: Option<CameraPath>,
}

/// 亮起來的零件與寫在上面的名稱。
#[derive(Deserialize)]
pub(super) struct Marked {
    pub(super) object: String,
    pub(super) name: String,
}

#[derive(Deserialize)]
pub(super) struct Music {
    pub(super) sound: Tune,
    pub(super) volume: f32,
}

/// 自選的是第幾個聲音，內建的寫名稱。
#[derive(Clone, Deserialize)]
#[serde(untagged)]
pub(super) enum Tune {
    Own(usize),
    Named(String),
}

#[derive(Deserialize)]
pub(super) struct Words {
    pub(super) open: String,
    pub(super) back: String,
    pub(super) next: String,
    pub(super) again: String,
    pub(super) auto: String,
    pub(super) close: String,
    pub(super) mark: String,
    pub(super) other: String,
    pub(super) sound: String,
}

/// 一步的一種演法。
#[derive(Deserialize)]
pub(super) struct Take {
    pub(super) step: usize,
    /// 在這個場景的前一種演法，以及中間有沒有去過別的場景；從這些走來才演這一種。
    pub(super) from: Vec<(Option<usize>, bool)>,
    /// 這一步的動畫從第幾秒開始。
    pub(super) cue: f32,
    pub(super) reels: Vec<Reel>,
}

#[derive(Clone, Deserialize)]
pub(super) struct Reel {
    /// 在 `scene.glb` 裡的第幾段。
    pub(super) file: usize,
    /// 播到後一個時間就回到前一個。
    pub(super) again: (f32, f32),
}

/// 兩種語言都有寫時用選的那一種，不然用有寫的。
fn pick<'a>(zh: &'a str, en: &'a str, english: bool) -> &'a str {
    let (first, other) = if english { (en, zh) } else { (zh, en) };
    if first.is_empty() { other } else { first }
}

impl Step {
    pub(super) fn say(&self, english: bool) -> &str {
        pick(&self.text, &self.text_en, english)
    }

    /// 第幾個聲音是旁白。
    pub(super) fn voice(&self, english: bool) -> Option<usize> {
        let (first, other) = if english { (self.voice_en, self.voice) } else { (self.voice, self.voice_en) };
        first.or(other)
    }
}

impl Choice {
    pub(super) fn say(&self, english: bool) -> &str {
        pick(&self.text, &self.text_en, english)
    }
}

impl Script {
    /// 中英文都有寫，可以切換。
    pub(super) fn bilingual(&self) -> bool {
        let lines = || {
            let step = |s: &Step| (!s.text.is_empty(), !s.text_en.is_empty());
            let choice = |c: &Choice| (!c.text.is_empty(), !c.text_en.is_empty());
            self.steps.iter().map(step).chain(self.steps.iter().flat_map(|s| &s.choices).map(choice))
        };
        lines().any(|l| l.0) && lines().any(|l| l.1)
    }

    pub(super) fn audible(&self) -> bool {
        self.music.is_some() || self.steps.iter().any(|s| s.voice(false).is_some())
    }
}
