//! 網頁版：交給瀏覽器播，畫面忙的時候也不會斷斷續續。和匯出檔的 `sound.js` 同樣的做法。

use wasm_bindgen::prelude::*;
use web_sys::{AudioBuffer, AudioBufferSourceNode, AudioContext, AudioContextState, EventTarget, GainNode};

pub(super) type Wave = AudioBuffer;

/// 瀏覽器要使用者碰一下畫面才肯出聲；各家認可的事件不同，都聽。
const TOUCHES: [&str; 5] = ["pointerdown", "pointerup", "touchend", "click", "keydown"];
const MAX_VOICES: usize = 24;

/// 音效或音樂各走一條，音量分開。
struct Bus {
    gain: GainNode,
    voices: Vec<AudioBufferSourceNode>,
}

pub(super) struct Out {
    context: AudioContext,
    sound: Bus,
    music: Bus,
    wake: Closure<dyn FnMut()>,
}

fn said(e: JsValue) -> String {
    format!("{e:?}")
}

/// 要聽的事件：碰畫面，還有分頁切走或切回。
fn listened() -> Vec<(EventTarget, &'static str)> {
    let Some(window) = web_sys::window() else { return Vec::new() };
    let page = window.document().map(|d| (d.into(), "visibilitychange"));
    TOUCHES.iter().map(|kind| (window.clone().into(), *kind)).chain(page).collect()
}

impl Out {
    pub(super) fn new() -> Result<Self, String> {
        let context = AudioContext::new().map_err(said)?;
        let (sound, music) = (Bus::new(&context)?, Bus::new(&context)?);
        let again = context.clone();
        let wake = Closure::<dyn FnMut()>::new(move || {
            // 切到別的分頁或鎖螢幕時安靜
            if web_sys::window().and_then(|w| w.document()).is_some_and(|d| d.hidden()) {
                let _ = again.suspend();
            } else if again.state() != AudioContextState::Running {
                let _ = again.resume();
            }
        });
        for (target, kind) in listened() {
            let _ = target.add_event_listener_with_callback_and_bool(kind, wake.as_ref().unchecked_ref(), true);
        }
        // 剛按了「試玩」，多數瀏覽器這時就肯出聲
        let _ = context.resume();
        Ok(Self { context, sound, music, wake })
    }

    pub(super) fn wave(&self, samples: Vec<f32>) -> Option<Wave> {
        let buffer = self.context.create_buffer(1, samples.len() as u32, sound::RATE as f32).ok()?;
        buffer.copy_to_channel(&samples, 0).ok()?;
        Some(buffer)
    }

    pub(super) fn start(&mut self, wave: &Wave, music: bool) {
        if music {
            self.stop(false, true);
        }
        let bus = if music { &mut self.music } else { &mut self.sound };
        let _ = bus.start(&self.context, wave, music);
    }

    pub(super) fn stop(&mut self, sound: bool, music: bool) {
        for bus in [sound.then_some(&mut self.sound), music.then_some(&mut self.music)].into_iter().flatten() {
            bus.silence();
        }
    }

    pub(super) fn volume(&mut self, sound: Option<f32>, music: Option<f32>) {
        for (bus, volume) in [(&mut self.sound, sound), (&mut self.music, music)] {
            if let Some(v) = volume {
                bus.gain.gain().set_value(v);
            }
        }
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        for (target, kind) in listened() {
            let listener = self.wake.as_ref().unchecked_ref();
            let _ = target.remove_event_listener_with_callback_and_bool(kind, listener, true);
        }
        let _ = self.context.close();
    }
}

impl Bus {
    fn new(context: &AudioContext) -> Result<Self, String> {
        let gain = context.create_gain().map_err(said)?;
        gain.connect_with_audio_node(&context.destination()).map_err(said)?;
        Ok(Self { gain, voices: Vec::new() })
    }

    fn start(&mut self, context: &AudioContext, wave: &Wave, repeat: bool) -> Result<(), JsValue> {
        let node = context.create_buffer_source()?;
        node.set_buffer(Some(wave));
        node.set_loop(repeat);
        node.connect_with_audio_node(&self.gain)?;
        node.start()?;
        self.voices.push(node);
        if self.voices.len() > MAX_VOICES {
            // 已經播完的再停一次也沒關係
            let _ = self.voices.remove(0).stop();
        }
        Ok(())
    }

    fn silence(&mut self) {
        for node in self.voices.drain(..) {
            let _ = node.stop();
        }
    }
}
