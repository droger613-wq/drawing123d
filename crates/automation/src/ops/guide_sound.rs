//! `guide_set` 的旁白與配樂：讀聲音檔，沒改的沿用原來的。

use crate::{ApiError, Code, Paths};
use geom::guide::Guide;
use geom::guide_sound::{GuideMusic, MUSIC_VOLUME, SoundClip};
use serde::Deserialize;
use voice::ReadError;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MusicSpec {
    /// 內建音樂的名稱、檔案，或原來的 id；空字串＝不要配樂。
    pub sound: String,
    pub volume: Option<f64>,
}

/// 讀一個聲音檔放進解說，回傳 id；已經在裡面的直接用。
fn sound_of(guide: &mut Guide, paths: &Paths, key: &str, max: f64, field: &str) -> Result<String, ApiError> {
    if guide.sound(key).is_some() {
        return Ok(key.to_owned());
    }
    let full = paths.input(key, &voice::EXTENSIONS)?;
    let bytes = std::fs::read(&full).map_err(|e| ApiError::new(Code::Io, format!("讀取檔案失敗：{e}")))?;
    let ext = full.extension().and_then(|s| s.to_str()).unwrap_or_default();
    let samples = voice::read(bytes, ext, max).map_err(|e| {
        let why = match e {
            ReadError::Unknown => "不是可以用的聲音檔".to_owned(),
            ReadError::TooLong => format!("聲音太長，最多 {max} 秒"),
            ReadError::Empty => "檔案裡沒有聲音".to_owned(),
        };
        ApiError::new(Code::Usage, why).with_field(field)
    })?;
    let id = doc::new_id("sound");
    let name = full.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
    guide.sounds.push(SoundClip::new(id.clone(), name, voice::secs(&samples), &voice::pack(&samples)));
    Ok(id)
}

/// 一步的旁白：省略＝沿用原來的 `was`，空字串＝不要。
pub fn voice_of(guide: &mut Guide, paths: &Paths, key: Option<&str>, was: Option<String>) -> Result<Option<String>, ApiError> {
    match key {
        None => Ok(was),
        Some("") => Ok(None),
        Some(key) => sound_of(guide, paths, key, voice::VOICE_MAX, "voice").map(Some),
    }
}

/// 配樂；省略＝沿用原來的。
pub fn set_music(guide: &mut Guide, paths: &Paths, spec: Option<&MusicSpec>) -> Result<(), ApiError> {
    let Some(spec) = spec else { return Ok(()) };
    if spec.sound.is_empty() {
        guide.music = None;
        return Ok(());
    }
    let built_in = sound::music_names().any(|name| name == spec.sound);
    let sound = if built_in { spec.sound.clone() } else { sound_of(guide, paths, &spec.sound, voice::MUSIC_MAX, "music")? };
    let was = guide.music.as_ref().map_or(MUSIC_VOLUME, |m| m.volume);
    guide.music = Some(GuideMusic { sound, volume: spec.volume.unwrap_or(was) });
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::info::info_json;
    use crate::{Api, BatchOptions, Paths};
    use serde_json::{Value, json};
    use session::Session;

    #[test]
    fn 旁白與配樂從檔案讀進來() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../voice/tests");
        let file = |name: &str| format!("{folder}/{name}");
        let mut api = Api::new(Paths::unrestricted());
        let mut s = Session::default();
        let mut run = |s: &mut Session, op: Value| api.run_batch(s, &[op], &BatchOptions::default());
        let step = json!({ "id": "a", "text": "開頭", "voice": file("tone.mp3"), "voice_en": file("tone.ogg") });
        run(&mut s, json!({ "op": "guide_set", "steps": [step], "music": { "sound": "calm" } })).unwrap();
        let info = info_json(&s.doc, "in-memory")["guide"].clone();
        assert_eq!((&info["sounds"][0]["name"], &info["sounds"][0]["data"]), (&json!("tone.mp3"), &Value::Null), "不列出聲音本體");
        assert_eq!(info["music"], json!({ "sound": "calm", "volume": 30.0 }));
        let first = info["steps"][0]["voice"].clone();
        assert_eq!(first, info["sounds"][0]["id"]);
        // 沒提到的沿用，空字串拿掉
        run(&mut s, json!({ "op": "guide_set", "steps": [{ "id": "a", "voice_en": "" }], "music": { "sound": "calm", "volume": 80 } })).unwrap();
        let step = &s.doc.guide.steps[0];
        assert_eq!((json!(step.voice), &step.voice_en, s.doc.guide.sounds.len()), (first, &None, 1));
        run(&mut s, json!({ "op": "guide_set", "steps": [{ "id": "a" }], "music": { "sound": file("tone.m4a") } })).unwrap();
        assert_eq!((s.doc.guide.sounds.len(), s.doc.guide.music.as_ref().unwrap().volume), (2, 80.0));
        for bad in [file("same_as_browser.rs"), file("沒有.mp3")] {
            assert!(run(&mut s, json!({ "op": "guide_set", "steps": [{ "voice": bad }] })).is_err());
        }
        assert_eq!(s.doc.guide.sounds.len(), 2, "失敗時文件不變");
    }
}
