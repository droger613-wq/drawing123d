//! 錄下的鏡頭移動：一連串取樣，播放時在取樣之間直線內插。
//!
//! 取樣的位置都是世界座標；以物件為主錄的另外記下當時物件在哪裡，
//! 播放時物件換了位置，整段就跟著平移；推著物件走的，物件也一起走。

use super::camera::NEAREST;
use crate::Vec3;
use serde::{Deserialize, Serialize};

/// 內插出來和實際最多差多少：位置占視距的比例（約半個像素）、傾斜（度）。
const LOOSE: f64 = 3e-4;
const LOOSE_ROLL: f64 = 0.02;
/// 最多省掉連續幾個取樣。
const RUN: usize = 120;

/// 某個瞬間的鏡頭。長度 mm、角度為度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraAt {
    pub pos: Vec3,
    pub target: Vec3,
    /// 左右傾斜，正的是往右歪。
    pub roll: f64,
}

/// 錄的時候以哪個物件為主。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraAbout {
    /// 寫法同積木（[`object_id`](super::object_id)）。
    pub object: String,
    /// 第一人稱：從它的眼睛看出去；否則是第三人稱，一直看著它。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first: bool,
    /// 物件（第一人稱時是眼睛）在模型裡的位置。
    pub at: Vec3,
    /// 錄的時候推著物件走：看著的位置（第一人稱時是鏡頭位置）就是物件的位置，播放時物件跟著走。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carry: bool,
}

/// 秒數、鏡頭位置 xyz、看著的位置 xyz、傾斜。
type Frame = [f64; 8];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CameraPath {
    /// 沒有時就是全域，不跟任何物件。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<CameraAbout>,
    /// 從 0 秒開始，照時間先後。
    pub frames: Vec<Frame>,
}

fn round(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

fn frame(secs: f64, c: &CameraAt) -> Frame {
    let ([x, y, z], [tx, ty, tz]) = (c.pos, c.target);
    [secs, x, y, z, tx, ty, tz, c.roll].map(round)
}

fn mix(a: &Frame, b: &Frame, secs: f64) -> Frame {
    let k = if b[0] > a[0] { ((secs - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0) } else { 1.0 };
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

fn apart(f: &Frame, a: usize, b: &Frame, c: usize) -> f64 {
    (0..3).map(|i| (f[a + i] - b[c + i]).powi(2)).sum::<f64>().sqrt()
}

/// 兩個鏡頭看起來一樣。
fn alike(a: &Frame, b: &Frame) -> bool {
    let loose = apart(b, 1, b, 4) * LOOSE;
    apart(a, 1, b, 1) <= loose && apart(a, 4, b, 4) <= loose && (a[7] - b[7]).abs() <= LOOSE_ROLL
}

impl CameraPath {
    /// 由錄下的取樣建立，直線內插就夠準的中間取樣不留。時間不到兩個取樣時是 `None`。
    pub fn record(samples: &[(f64, CameraAt)], about: Option<CameraAbout>) -> Option<Self> {
        let about = about.map(|a| CameraAbout { at: a.at.map(round), ..a });
        let start = samples.first()?.0;
        let mut all: Vec<Frame> = Vec::with_capacity(samples.len());
        for (secs, at) in samples {
            let f = frame(secs - start, at);
            if all.last().is_none_or(|last| f[0] > last[0]) {
                all.push(f);
            }
        }
        if all.len() < 2 {
            return None;
        }
        let mut frames = vec![all[0]];
        let mut from = 0;
        while from + 1 < all.len() {
            let mut to = from + 1;
            while to + 1 < all.len() && to + 1 - from <= RUN {
                let next = to + 1;
                let fits = |f: &Frame| alike(&mix(&all[from], &all[next], f[0]), f);
                if !all[from + 1..next].iter().all(fits) {
                    break;
                }
                to = next;
            }
            frames.push(all[to]);
            from = to;
        }
        Some(Self { about, frames })
    }

    /// 總長（秒）。
    pub fn secs(&self) -> f64 {
        self.frames.last().map_or(0.0, |f| f[0])
    }

    /// 第 `secs` 秒的鏡頭；超出頭尾就停在頭尾。`now` 是為主的物件現在的位置。
    pub fn at(&self, secs: f64, now: Option<Vec3>) -> Option<CameraAt> {
        let next = self.frames.partition_point(|f| f[0] <= secs).min(self.frames.len().checked_sub(1)?);
        let f = mix(&self.frames[next.saturating_sub(1)], &self.frames[next], secs);
        let shift = self.about.as_ref().zip(now).map_or([0.0; 3], |(a, now)| std::array::from_fn(|i| now[i] - a.at[i]));
        let point = |k: usize| std::array::from_fn(|i| f[k + i] + shift[i]);
        Some(CameraAt { pos: point(1), target: point(4), roll: f[7] })
    }

    /// 第 `secs` 秒時物件離開模型裡的位置多遠；不推著物件走的是 `None`。
    pub fn moved(&self, secs: f64) -> Option<Vec3> {
        let about = self.about.as_ref().filter(|a| a.carry)?;
        let at = self.at(secs, None)?;
        let main = if about.first { at.pos } else { at.target };
        Some(std::array::from_fn(|i| main[i] - about.at[i]))
    }

    pub fn validate(&self) -> Result<(), String> {
        let frames = &self.frames;
        let finite = frames.iter().flatten().all(|v| v.is_finite());
        let ordered = frames.len() > 1 && frames[0][0] == 0.0 && frames.windows(2).all(|w| w[0][0] < w[1][0]);
        let near = |f: &Frame| apart(f, 1, f, 4) < NEAREST;
        let about = self.about.as_ref().is_none_or(|a| !a.object.is_empty() && a.at.iter().all(|v| v.is_finite()));
        if !finite || !ordered || !about || frames.iter().any(near) {
            return Err("錄下的鏡頭移動不正確".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 繞著原點轉，同時慢慢傾斜。
    fn orbit(secs: f64) -> CameraAt {
        let (sin, cos) = (secs * 0.9).sin_cos();
        CameraAt { pos: [300.0 * cos, 300.0 * sin, 80.0], target: [0.0; 3], roll: secs * 10.0 }
    }

    #[test]
    fn a_recording_plays_back_as_it_was_moved_with_fewer_samples() {
        let samples: Vec<_> = (0..=300).map(|i| (5.0 + f64::from(i) / 60.0, orbit(f64::from(i) / 60.0))).collect();
        let path = CameraPath::record(&samples, None).unwrap();
        path.validate().unwrap();
        assert!(path.frames.len() < 150, "{}", path.frames.len());
        assert!((path.secs() - 5.0).abs() < 1e-9);
        for i in 0..=500 {
            let t = f64::from(i) * 0.01;
            let (a, b) = (path.at(t, None).unwrap(), orbit(t));
            let off = (0..3).map(|k| (a.pos[k] - b.pos[k]).powi(2)).sum::<f64>().sqrt();
            assert!(off < 0.25 && (a.roll - b.roll).abs() < 0.05, "{t} 秒差 {off}");
        }
        assert_eq!(path.at(-1.0, None), path.at(0.0, None));
        assert_eq!(path.at(99.0, None), path.at(5.0, None));
    }

    #[test]
    fn stops_and_sudden_changes_are_kept() {
        let at = |x| CameraAt { pos: [x, -300.0, 0.0], target: [x, 0.0, 0.0], roll: 0.0 };
        // 停兩秒，再用一秒往右
        let samples: Vec<_> = (0..=180).map(|i| (f64::from(i) / 60.0, at((f64::from(i) - 120.0).max(0.0)))).collect();
        let path = CameraPath::record(&samples, None).unwrap();
        assert!(path.frames.len() <= 5, "{:?}", path.frames);
        assert!(path.at(1.9, None).unwrap().pos[0].abs() < 0.1);
        assert!((path.at(2.5, None).unwrap().pos[0] - 30.0).abs() < 0.1);
    }

    #[test]
    fn a_recording_about_an_object_moves_with_it() {
        let about = CameraAbout { object: "s_1".into(), first: false, at: [10.0, 0.0, 0.0], carry: false };
        let path = CameraPath::record(&[(0.0, orbit(0.0)), (1.0, orbit(1.0))], Some(about)).unwrap();
        let moved = path.at(0.0, Some([15.0, 0.0, 2.0])).unwrap();
        assert_eq!((moved.pos, moved.target), ([305.0, 0.0, 82.0], [5.0, 0.0, 2.0]));
        assert_eq!(path.at(0.0, None).unwrap().pos, [300.0, 0.0, 80.0], "物件不在時照錄的位置");
        assert_eq!(path.moved(1.0), None);
    }

    #[test]
    fn a_pushed_object_is_where_the_camera_looks_or_sits() {
        let at = |x| CameraAt { pos: [x, -300.0, 0.0], target: [x, 0.0, 0.0], roll: 0.0 };
        let record = |first, start| {
            let about = CameraAbout { object: "s_1".into(), first, at: start, carry: true };
            CameraPath::record(&[(0.0, at(10.0)), (2.0, at(50.0))], Some(about)).unwrap()
        };
        let third = record(false, [10.0, 0.0, 0.0]);
        assert_eq!((third.moved(0.0), third.moved(1.0)), (Some([0.0; 3]), Some([20.0, 0.0, 0.0])));
        assert_eq!(third.moved(9.0), Some([40.0, 0.0, 0.0]), "播完停在最後的位置");
        assert_eq!(record(true, [0.0, -300.0, 0.0]).moved(2.0), Some([50.0, 0.0, 0.0]));
        let json = serde_json::to_string(&third).unwrap();
        assert_eq!(serde_json::from_str::<CameraPath>(&json).unwrap(), third);
        let old: CameraAbout = serde_json::from_str(r#"{"object":"s_1","at":[0,0,0]}"#).unwrap();
        assert!(!old.carry, "舊的錄製不推物件");
    }

    #[test]
    fn broken_recordings_are_refused() {
        let ok = CameraPath::record(&[(0.0, orbit(0.0)), (1.0, orbit(1.0))], None).unwrap();
        let change = |f: &dyn Fn(&mut CameraPath)| {
            let mut p = ok.clone();
            f(&mut p);
            p.validate()
        };
        assert!(change(&|_| {}).is_ok());
        assert!(change(&|p| p.frames.truncate(1)).is_err());
        assert!(change(&|p| p.frames[0][0] = 1.0).is_err());
        assert!(change(&|p| p.frames[1][3] = f64::NAN).is_err());
        assert!(change(&|p| p.frames[1] = [1.0, 5.0, 5.0, 5.0, 5.0, 5.0, 5.0, 0.0]).is_err());
        assert!(CameraPath::record(&[(0.0, orbit(0.0))], None).is_none());
        assert!(CameraPath::default().at(0.0, None).is_none());
    }
}
