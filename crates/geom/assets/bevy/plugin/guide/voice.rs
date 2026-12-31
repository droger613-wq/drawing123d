//! 旁白與配樂：旁白用音效那一條，配樂用音樂那一條。

use super::Guide;
use super::script::Tune;
use crate::speaker::Speaker;
use bevy::prelude::*;

/// 現在在放什麼。
#[derive(Default)]
pub(super) struct Heard {
    on: bool,
    muted: bool,
    turns: u32,
    /// 正在說的旁白。
    said: Option<usize>,
}

pub(super) fn speak(guide: Res<Guide>, mut speaker: ResMut<Speaker>, mut now: Local<Heard>) {
    let own = |speaker: &mut Speaker, i: usize, music: bool| {
        let make = || Some(sound::unpack(&geom::b64::decode(guide.script.sounds.get(i)?).ok()?));
        speaker.start_with(&format!("#{i}"), music, make);
    };
    if now.on != guide.on {
        *now = Heard { on: guide.on, muted: !guide.muted, turns: guide.turns, said: None };
        speaker.reset();
        match guide.script.music.as_ref().filter(|_| guide.on).map(|m| &m.sound) {
            Some(Tune::Own(i)) => own(&mut *speaker, *i, true),
            Some(Tune::Named(name)) => speaker.start(name, true),
            None => {}
        }
    }
    if !guide.on {
        return;
    }
    if now.muted != guide.muted {
        now.muted = guide.muted;
        let level = |v: f32| Some(if guide.muted { 0.0 } else { v });
        speaker.volume(level(1.0), level(guide.script.music.as_ref().map_or(1.0, |m| m.volume)));
    }
    if now.turns != guide.turns {
        now.turns = guide.turns;
        now.said = None;
        speaker.stop(true, false);
    }
    // 換語言時同一段不重說
    let voice = guide.now().voice(guide.english);
    if guide.arrived() && voice != now.said {
        speaker.stop(true, false);
        now.said = voice;
        if let Some(i) = voice {
            own(&mut *speaker, i, false);
        }
    }
}
