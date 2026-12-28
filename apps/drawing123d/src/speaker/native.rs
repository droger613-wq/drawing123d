//! 桌面：聲音裝置每次來要一小段，由 `sound::Mixer` 混好。

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use sound::Mixer;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub(super) type Wave = Arc<[f32]>;

pub(super) struct Out {
    mixer: Arc<Mutex<Mixer>>,
    /// 丟掉就停止播放。
    _stream: Stream,
}

impl Out {
    pub(super) fn new() -> Result<Self, String> {
        let device = cpal::default_host().default_output_device().ok_or("no audio device")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let (format, config) = (supported.sample_format(), supported.config());
        let mixer = Arc::new(Mutex::new(Mixer::new(config.sample_rate)));
        let shared = mixer.clone();
        let stream = match format {
            SampleFormat::F32 => open::<f32>(&device, config, shared),
            SampleFormat::I32 => open::<i32>(&device, config, shared),
            SampleFormat::I24 => open::<cpal::I24>(&device, config, shared),
            SampleFormat::I16 => open::<i16>(&device, config, shared),
            SampleFormat::U16 => open::<u16>(&device, config, shared),
            SampleFormat::U8 => open::<u8>(&device, config, shared),
            other => return Err(format!("unsupported sample format {other}")),
        };
        let stream = stream.map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { mixer, _stream: stream })
    }

    pub(super) fn wave(&self, samples: Vec<f32>) -> Option<Wave> {
        Some(samples.into())
    }

    pub(super) fn start(&mut self, wave: &Wave, music: bool) {
        let mut mixer = lock(&self.mixer);
        if music { mixer.play_music(wave.clone()) } else { mixer.play(wave.clone()) }
    }

    pub(super) fn stop(&mut self, sound: bool, music: bool) {
        lock(&self.mixer).stop(sound, music);
    }

    pub(super) fn volume(&mut self, sound: Option<f32>, music: Option<f32>) {
        lock(&self.mixer).volume(sound, music);
    }
}

fn lock(mixer: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
    mixer.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 每個聲道播一樣的。
fn open<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    mixer: Arc<Mutex<Mixer>>,
) -> Result<Stream, cpal::Error> {
    let channels = usize::from(config.channels).max(1);
    let fill = move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
        let mut mixer = lock(&mixer);
        for frame in data.chunks_mut(channels) {
            frame.fill(T::from_sample(mixer.next_frame()));
        }
    };
    // 途中拔掉耳機之類的：安靜下來，其他照常；下次試玩重新開啟
    device.build_output_stream(config, fill, |_| {}, None)
}
