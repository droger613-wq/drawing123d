//! 解說的旁白與配樂。聲音本體和步驟放在一起，跟著檔案走；壓縮的格式見 `crates/voice`。

use crate::guide::{Guide, GuideStep};
use crate::viewer_html::ViewerLang;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

/// 沒調過的配樂音量（百分比）：旁白蓋得過去。
pub const MUSIC_VOLUME: f64 = 30.0;

/// 一段旁白或自選的配樂。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundClip {
    pub id: String,
    /// 原來的檔名；錄音是空的。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub secs: f64,
    /// base64。改別的步驟時整份解說會複製，這裡共用同一份。
    #[serde(with = "shared")]
    pub data: Arc<str>,
}

impl SoundClip {
    pub fn new(id: String, name: String, secs: f64, packed: &[u8]) -> Self {
        Self { id, name, secs, data: crate::b64::encode(packed).into() }
    }

    pub fn packed(&self) -> Result<Vec<u8>, String> {
        crate::b64::decode(&self.data)
    }
}

pub(crate) mod shared {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::sync::Arc;

    pub fn serialize<S: Serializer>(v: &Arc<str>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(v)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<str>, D::Error> {
        String::deserialize(d).map(Into::into)
    }
}

/// 從頭到尾一直重複的配樂。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GuideMusic {
    /// 內建音樂的名稱，或 [`SoundClip`] 的 id。
    pub sound: String,
    /// 0 到 100。
    pub volume: f64,
}

impl GuideStep {
    /// 照語言挑旁白；那一種沒有就用另一種。
    pub fn voice(&self, lang: ViewerLang) -> Option<&str> {
        let other = if lang == ViewerLang::En { &self.voice } else { &self.voice_en };
        self.own_voice(lang).as_deref().or(other.as_deref())
    }

    /// 只看這一種語言的旁白。
    pub fn own_voice(&self, lang: ViewerLang) -> &Option<String> {
        if lang == ViewerLang::En { &self.voice_en } else { &self.voice }
    }

    pub fn set_voice(&mut self, lang: ViewerLang, id: Option<String>) {
        *(if lang == ViewerLang::En { &mut self.voice_en } else { &mut self.voice }) = id;
    }
}

impl Guide {
    pub fn sound(&self, id: &str) -> Option<&SoundClip> {
        self.sounds.iter().find(|s| s.id == id)
    }

    /// 有旁白或配樂。
    pub fn audible(&self) -> bool {
        self.music.is_some() || self.steps.iter().any(|s| s.voice(ViewerLang::ZhTw).is_some())
    }

    /// 這一步的旁白幾秒；兩種語言取較長的。
    pub fn voice_secs(&self, step: &GuideStep) -> Option<f64> {
        let ids = [&step.voice, &step.voice_en].into_iter().flatten();
        ids.filter_map(|id| self.sound(id)).map(|s| s.secs).reduce(f64::max)
    }

    /// 丟掉沒有用到的聲音；一步都沒有時配樂也不留。
    pub fn drop_unused_sounds(&mut self) {
        if self.steps.is_empty() {
            self.music = None;
        }
        let steps = self.steps.iter().flat_map(|s| [&s.voice, &s.voice_en]).flatten();
        let used: HashSet<&String> = steps.chain(self.music.as_ref().map(|m| &m.sound)).collect();
        self.sounds.retain(|s| used.contains(&s.id));
    }

    pub(crate) fn check_sounds(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        let good = |s: &SoundClip| s.secs.is_finite() && s.secs > 0.0;
        if !self.sounds.iter().all(|s| good(s) && !s.id.is_empty() && ids.insert(&s.id)) {
            return Err("解說的聲音資料不正確".into());
        }
        let mut voices = self.steps.iter().flat_map(|s| [&s.voice, &s.voice_en]).flatten();
        if !voices.all(|id| ids.contains(id)) {
            return Err("找不到解說步驟的旁白".into());
        }
        if self.music.as_ref().is_some_and(|m| !(0.0..=100.0).contains(&m.volume)) {
            return Err("配樂的音量要在 0～100".into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "guide_sound_tests.rs"]
mod tests;
