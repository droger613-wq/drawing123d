//! 把旁白放在該說的時間，配樂從頭重複到尾。

/// 結束前配樂慢慢變小聲的秒數。
const FADE: f64 = 1.5;

/// 一段聲音從哪裡放到哪裡（秒）；還沒放完就到 `until` 會切掉。
pub struct Part {
    pub at: f64,
    pub until: f64,
    pub samples: Vec<f32>,
}

/// 混成一軌 `secs` 秒；`music` 是波形與音量（0 到 1）。
pub fn mix(secs: f64, rate: u32, parts: &[Part], music: Option<(&[f32], f32)>) -> Vec<f32> {
    let index = |secs: f64| (secs.max(0.0) * f64::from(rate)).round() as usize;
    let mut out = vec![0.0; index(secs)];
    if let Some((wave, volume)) = music {
        let (total, fade) = (out.len(), index(FADE).max(1) as f32);
        for (i, (v, w)) in out.iter_mut().zip(wave.iter().cycle()).enumerate() {
            *v = w * volume * ((total - i) as f32 / fade).min(1.0);
        }
    }
    for part in parts {
        let room = index(part.until).saturating_sub(index(part.at));
        for (v, s) in out.iter_mut().skip(index(part.at)).zip(&part.samples).take(room) {
            *v += s;
        }
    }
    out.iter_mut().for_each(|v| *v = v.clamp(-1.0, 1.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_start_on_time_and_music_repeats_then_fades() {
        let part = |at, until| Part { at, until, samples: vec![0.5; 20] };
        let out = mix(6.0, 10, &[part(1.0, 9.0), part(5.0, 5.2)], None);
        assert_eq!(out.len(), 60);
        assert_eq!((out[9], out[10], out[29], out[30]), (0.0, 0.5, 0.5, 0.0));
        assert_eq!((out[50], out[51], out[52]), (0.5, 0.5, 0.0), "換步驟就切掉");
        let out = mix(6.0, 10, &[part(0.0, 9.0)], Some((&[1.0, -1.0, 0.0], 0.8)));
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(out[0] == 1.0 && near(out[1], -0.3) && near(out[31], -0.8), "太大聲的壓平");
        assert!(out[57].abs() < out[54].abs() && out[54].abs() < 0.8);
    }
}
