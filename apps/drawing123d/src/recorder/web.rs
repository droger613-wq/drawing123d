//! 網頁版：先問使用者能不能用麥克風，允許了才開始錄。

use super::{MicError, Tape};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AudioContext, AudioProcessingEvent, MediaStream, MediaStreamConstraints, MediaStreamTrack, ScriptProcessorNode};

/// 一次給幾點；太小在手機上會漏。
const CHUNK: u32 = 4096;

#[derive(Default)]
struct Shared {
    line: RefCell<Option<Line>>,
    failed: RefCell<Option<String>>,
    /// 還沒按允許就停止了。
    gone: Cell<bool>,
}

/// 接好的麥克風；丟掉就關掉，瀏覽器的錄音標示才會消失。
struct Line {
    context: AudioContext,
    stream: MediaStream,
    node: ScriptProcessorNode,
    tape: Rc<RefCell<Tape>>,
    _hear: Closure<dyn FnMut(AudioProcessingEvent)>,
}

pub(super) struct Mic {
    shared: Rc<Shared>,
}

fn said(e: JsValue) -> String {
    let text = js_sys::Reflect::get(&e, &"message".into()).ok().and_then(|m| m.as_string());
    text.filter(|t| !t.is_empty()).unwrap_or_else(|| format!("{e:?}"))
}

impl Mic {
    pub(super) fn start() -> Result<Self, MicError> {
        let shared = Rc::new(Shared::default());
        let theirs = shared.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match Line::open().await {
                // 等到現在才允許，但已經不錄了：丟掉就關掉
                Ok(_) if theirs.gone.get() => {}
                Ok(line) => *theirs.line.borrow_mut() = Some(line),
                Err(e) => *theirs.failed.borrow_mut() = Some(said(e)),
            }
        });
        Ok(Self { shared })
    }

    pub(super) fn failed(&self) -> Option<String> {
        self.shared.failed.borrow().clone()
    }

    pub(super) fn with<R>(&self, f: impl FnOnce(&mut Tape) -> R) -> Option<R> {
        let line = self.shared.line.borrow();
        line.as_ref().map(|line| f(&mut line.tape.borrow_mut()))
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.shared.gone.set(true);
        self.shared.line.borrow_mut().take();
    }
}

impl Line {
    async fn open() -> Result<Self, JsValue> {
        let window = web_sys::window().ok_or("no window")?;
        let want = MediaStreamConstraints::new();
        want.set_audio(&JsValue::TRUE);
        let asked = window.navigator().media_devices()?.get_user_media_with_constraints(&want)?;
        let stream: MediaStream = JsFuture::from(asked).await?.unchecked_into();
        let context = AudioContext::new()?;
        let _ = context.resume();
        let tape = Rc::new(RefCell::new(Tape::new(context.sample_rate() as u32)));
        let node = context
            .create_script_processor_with_buffer_size_and_number_of_input_channels_and_number_of_output_channels(CHUNK, 1, 1)?;
        let theirs = tape.clone();
        let hear = Closure::<dyn FnMut(AudioProcessingEvent)>::new(move |e: AudioProcessingEvent| {
            if let Ok(samples) = e.input_buffer().and_then(|b| b.get_channel_data(0)) {
                theirs.borrow_mut().add(samples.into_iter(), 1);
            }
        });
        node.set_onaudioprocess(Some(hear.as_ref().unchecked_ref()));
        context.create_media_stream_source(&stream)?.connect_with_audio_node(&node)?;
        // 接到喇叭才會開始動；沒有寫輸出，所以是安靜的
        node.connect_with_audio_node(&context.destination())?;
        Ok(Self { context, stream, node, tape, _hear: hear })
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.node.set_onaudioprocess(None);
        for track in self.stream.get_tracks().iter() {
            track.unchecked_into::<MediaStreamTrack>().stop();
        }
        let _ = self.context.close();
    }
}
