//! 桌面：聲音裝置每次給一小段。

use super::{MicError, Tape};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use std::sync::{Arc, Mutex, PoisonError};

pub(super) struct Mic {
    tape: Arc<Mutex<Tape>>,
    /// 丟掉就停止錄音。
    _stream: Stream,
}

impl Mic {
    pub(super) fn start() -> Result<Self, MicError> {
        if !declared() {
            return Err(MicError::NotDeclared);
        }
        let said = |e: cpal::Error| MicError::Other(e.to_string());
        let device = cpal::default_host().default_input_device();
        let device = device.ok_or_else(|| MicError::Other("no microphone".into()))?;
        let supported = device.default_input_config().map_err(said)?;
        let (format, config) = (supported.sample_format(), supported.config());
        let tape = Arc::new(Mutex::new(Tape::new(config.sample_rate)));
        let shared = tape.clone();
        let stream = match format {
            SampleFormat::F32 => open::<f32>(&device, config, shared),
            SampleFormat::I32 => open::<i32>(&device, config, shared),
            SampleFormat::I24 => open::<cpal::I24>(&device, config, shared),
            SampleFormat::I16 => open::<i16>(&device, config, shared),
            SampleFormat::U16 => open::<u16>(&device, config, shared),
            SampleFormat::U8 => open::<u8>(&device, config, shared),
            other => return Err(MicError::Other(format!("unsupported sample format {other}"))),
        };
        let stream = stream.map_err(said)?;
        stream.play().map_err(said)?;
        Ok(Self { tape, _stream: stream })
    }

    pub(super) fn failed(&self) -> Option<String> {
        None
    }

    pub(super) fn with<R>(&self, f: impl FnOnce(&mut Tape) -> R) -> Option<R> {
        Some(f(&mut self.tape.lock().unwrap_or_else(PoisonError::into_inner)))
    }
}

fn open<T: SizedSample>(device: &Device, config: StreamConfig, tape: Arc<Mutex<Tape>>) -> Result<Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let take = move |data: &[T], _: &cpal::InputCallbackInfo| {
        let mut tape = tape.lock().unwrap_or_else(PoisonError::into_inner);
        tape.add(data.iter().map(|v| cpal::Sample::from_sample(*v)), channels);
    };
    // 途中拔掉麥克風：留下已經錄到的
    device.build_input_stream(config, take, |_| {}, None)
}

/// macOS 的 .app 要在 Info.plist 寫明用途才能用麥克風；沒有包成 .app 時由終端機的權限決定。
#[cfg(target_os = "macos")]
fn declared() -> bool {
    let plist = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.join("Info.plist")));
    let text = plist.and_then(|path| std::fs::read(path).ok());
    text.is_none_or(|bytes| String::from_utf8_lossy(&bytes).contains("NSMicrophoneUsageDescription"))
}

#[cfg(not(target_os = "macos"))]
fn declared() -> bool {
    true
}
