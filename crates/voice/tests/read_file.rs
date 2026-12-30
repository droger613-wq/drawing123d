//! 各種聲音檔讀起來都是同一個音。

use voice::{RATE, ReadError, read, secs};

/// 440 Hz 的方波，16 位元單聲道 WAV。
fn wav(rate: u32, secs: u32) -> Vec<u8> {
    let count = rate * secs;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + count * 2).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([rate, rate * 2].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(b"data");
    out.extend((count * 2).to_le_bytes());
    let high = |i: u32| (u64::from(i) * 880 / u64::from(rate)).is_multiple_of(2);
    out.extend((0..count).flat_map(|i| if high(i) { 16000i16 } else { -16000 }.to_le_bytes()));
    out
}

fn pitch(wave: &[f32]) -> f64 {
    let ups = wave.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f64 / secs(wave)
}

#[test]
fn common_files_keep_their_pitch_and_length() {
    let files: [(&str, &[u8]); 3] =
        [("mp3", include_bytes!("tone.mp3")), ("m4a", include_bytes!("tone.m4a")), ("ogg", include_bytes!("tone.ogg"))];
    for (kind, bytes) in files {
        let wave = read(bytes.to_vec(), kind, 5.0).unwrap();
        assert!((0.55..0.75).contains(&secs(&wave)), "{kind}：{} 秒", secs(&wave));
        assert!((pitch(&wave[RATE as usize / 5..RATE as usize / 2]) - 440.0).abs() < 8.0, "{kind}");
    }
    for rate in [8000, 48000] {
        let wave = read(wav(rate, 1), "wav", 5.0).unwrap();
        assert!((secs(&wave) - 1.0).abs() < 0.01 && (pitch(&wave) - 440.0).abs() < 2.0, "{rate}");
    }
    assert!(read(wav(8000, 1), "mp3", 5.0).is_ok(), "副檔名寫錯也行");
}

#[test]
fn files_that_cannot_be_used_say_why() {
    assert_eq!(read(b"not a sound".to_vec(), "mp3", 5.0), Err(ReadError::Unknown));
    assert_eq!(read(wav(8000, 3), "wav", 2.0), Err(ReadError::TooLong));
    assert_eq!(read(wav(8000, 0), "wav", 2.0), Err(ReadError::Empty));
}
