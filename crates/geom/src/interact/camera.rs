//! 鏡頭：存下來的視角、開場用哪一個，以及玩家能不能轉動或縮放。
//!
//! 畫面比例因裝置而異，所以視角記的是畫面正中央的正方形：直式手機以寬度、
//! 橫式平板以高度為準，這個正方形裡的東西在任何螢幕都看得到。

use super::camera_path::CameraPath;
use crate::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

/// 視角的角度範圍（度）。
pub const FOV_RANGE: std::ops::RangeInclusive<f64> = 5.0..=120.0;
const MM_TO_M: f64 = 0.001;
/// 鏡頭與看著的位置至少離這麼遠（mm），再近方向就算不準。
pub(super) const NEAREST: f64 = 0.01;

/// 一個存下來的視角。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraShot {
    pub id: String,
    pub name: String,
    /// 鏡頭的位置（世界座標 mm）。
    pub pos: Vec3,
    /// 看著的位置；轉動時繞著它轉。
    pub target: Vec3,
    /// 正中央正方形的視角（度）。
    pub fov: f64,
    /// 2D：正交投影，遠近一樣大。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flat: bool,
    /// 左右傾斜（度），像歪頭；正的是往右歪。
    #[serde(default, skip_serializing_if = "level")]
    pub roll: f64,
    /// 錄下的移動；沒有時就是一個固定的視角。上面的位置是它的起點。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<CameraPath>,
}

fn level(roll: &f64) -> bool {
    *roll == 0.0
}

impl CameraShot {
    pub fn pose(&self) -> CameraPose {
        CameraPose { pos: self.pos, target: self.target, fov: self.fov, flat: self.flat, roll: self.roll }
    }

    /// 位置、視角與錄下的移動合不合理。
    pub fn check_view(&self) -> Result<(), String> {
        let apart = (0..3).map(|i| (self.pos[i] - self.target[i]).powi(2)).sum::<f64>().sqrt();
        let finite = self.pos.iter().chain(&self.target).all(|v| v.is_finite());
        if !finite || apart < NEAREST || !FOV_RANGE.contains(&self.fov) || !self.roll.is_finite() {
            return Err("鏡頭的位置或視角不正確".into());
        }
        self.path.as_ref().map_or(Ok(()), CameraPath::validate)
    }

    /// 檢視器用的位置與視角（公尺、Y 朝上）。`play` 是要不要帶上錄下的移動；
    /// 只移到這個鏡頭時不用，檔案才不會變大。
    pub fn viewer(&self, play: bool) -> Value {
        // 錄的取樣很多，捨去用不到的位數
        let round = |v: f64| (v * 1e7).round() / 1e7;
        let at = |p: Vec3| [p[0], p[2], -p[1]].map(|v| round(v * MM_TO_M));
        let mut out = json!({ "pos": at(self.pos), "target": at(self.target), "fov": self.fov });
        if self.flat {
            out["flat"] = true.into();
        }
        if self.roll != 0.0 {
            out["roll"] = self.roll.into();
        }
        let Some(path) = &self.path else { return out };
        out["secs"] = path.secs().into();
        if let Some(about) = &path.about {
            out["about"] = json!({ "object": about.object, "first": about.first, "at": at(about.at) });
            if about.carry {
                out["about"]["carry"] = true.into();
            }
        }
        if play {
            let frame = |f: &[f64; 8]| {
                let ([x, y, z], [tx, ty, tz]) = (at([f[1], f[2], f[3]]), at([f[4], f[5], f[6]]));
                [f[0], x, y, z, tx, ty, tz, f[7]]
            };
            out["frames"] = json!(path.frames.iter().map(frame).collect::<Vec<_>>());
        }
        out
    }
}

/// 整份文件的鏡頭設定。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CameraSetup {
    #[serde(default)]
    pub shots: Vec<CameraShot>,
    /// 開場鏡頭的 id；沒有時照一般方式看全部物件。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// 玩家不能轉動視角。
    #[serde(default)]
    pub lock_turn: bool,
    /// 玩家不能縮放與平移。
    #[serde(default)]
    pub lock_zoom: bool,
}

impl CameraSetup {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn shot(&self, id: &str) -> Option<&CameraShot> {
        self.shots.iter().find(|s| s.id == id)
    }

    pub fn start_shot(&self) -> Option<&CameraShot> {
        self.shot(self.start.as_deref()?)
    }

    /// 有錄下的移動或傾斜；舊版讀到會忽略、存回就遺失。
    pub fn has_motion(&self) -> bool {
        self.shots.iter().any(|s| s.path.is_some() || s.roll != 0.0)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        for s in &self.shots {
            s.check_view()?;
            if s.name.trim().is_empty() {
                return Err("鏡頭名稱不可空白".into());
            }
            if !ids.insert(&s.id) {
                return Err("鏡頭的編號重複".into());
            }
        }
        if self.start.is_some() && self.start_shot().is_none() {
            return Err("找不到開場鏡頭".into());
        }
        Ok(())
    }

    /// 給離線 HTML 檢視器的資料（公尺、Y 朝上，同 GLB）；沒有設定時是 `None`。
    pub fn viewer(&self) -> Option<Value> {
        if self.is_empty() {
            return None;
        }
        let start = self.start_shot().map(|s| s.viewer(true));
        Some(json!({ "start": start, "lockTurn": self.lock_turn, "lockZoom": self.lock_zoom }))
    }
}

/// 移動中的一個瞬間。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPose {
    pub pos: Vec3,
    pub target: Vec3,
    /// 正中央正方形的視角（度）。
    pub fov: f64,
    pub flat: bool,
    /// 左右傾斜（度），正的是往右歪。
    pub roll: f64,
}

/// 一段鏡頭移動；頭尾放慢。和 `tools/glb-viewer/src/camera.js` 算法相同。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraMove {
    pub from: CameraPose,
    pub to: CameraPose,
    /// 繞著看的位置轉過去，換到背面時才不會穿過模型。
    pub orbit: bool,
    pub secs: f64,
    pub elapsed: f64,
}

impl CameraMove {
    pub fn done(&self) -> bool {
        self.elapsed >= self.secs - 1e-6
    }

    pub fn now(&self) -> CameraPose {
        if self.done() {
            return self.to;
        }
        let k = (self.elapsed / self.secs).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        let mix = |a: f64, b: f64| a + (b - a) * k;
        let target: Vec3 = std::array::from_fn(|i| mix(self.from.target[i], self.to.target[i]));
        let pos = match self.orbit {
            true => {
                let ((r0, az0, el0), (r1, az1, el1)) = (around(&self.from), around(&self.to));
                // 正上方沒有方位角，用另一頭的
                let (az0, az1) = (az0.or(az1).unwrap_or(0.0), az1.or(az0).unwrap_or(0.0));
                let turn = std::f64::consts::TAU;
                let az = az0 + (az1 - az0 - turn * ((az1 - az0) / turn).round()) * k;
                let (r, el) = (mix(r0, r1), mix(el0, el1));
                [target[0] + r * el.cos() * az.cos(), target[1] + r * el.cos() * az.sin(), target[2] + r * el.sin()]
            }
            false => std::array::from_fn(|i| mix(self.from.pos[i], self.to.pos[i])),
        };
        // 兩種投影在看著的位置一樣大，途中用立體，到了才換成 2D
        CameraPose {
            pos,
            target,
            fov: mix(self.from.fov, self.to.fov),
            flat: self.from.flat && self.to.flat,
            roll: mix(self.from.roll, self.to.roll),
        }
    }
}

/// 鏡頭相對看著位置的（距離, 方位角, 仰角）；Z 朝上。
pub(super) fn around(p: &CameraPose) -> (f64, Option<f64>, f64) {
    let d: Vec3 = std::array::from_fn(|i| p.pos[i] - p.target[i]);
    let flat = d[0].hypot(d[1]);
    let r = flat.hypot(d[2]);
    let az = (flat > r * 1e-6).then(|| d[1].atan2(d[0]));
    (r, az, d[2].atan2(flat))
}

/// 正方形視角 `fov` 在寬高比 `aspect` 的畫面上，上下的視角（度）。
pub fn shown_fov(fov: f64, aspect: f64) -> f64 {
    scale_fov(fov, 1.0 / aspect.clamp(0.01, 1.0))
}

/// [`shown_fov`] 的反算：畫面上下的視角 → 正方形視角。
pub fn square_fov(shown: f64, aspect: f64) -> f64 {
    scale_fov(shown, aspect.clamp(0.01, 1.0))
}

fn scale_fov(fov: f64, by: f64) -> f64 {
    ((fov.to_radians() * 0.5).tan() * by).atan().to_degrees() * 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(id: &str) -> CameraShot {
        CameraShot { id: id.into(), name: "門口".into(), pos: [100.0, -200.0, 50.0], target: [0.0; 3], fov: 35.0, flat: false, roll: 0.0, path: None }
    }

    #[test]
    fn the_middle_square_stays_in_view_on_any_screen() {
        assert_eq!(shown_fov(35.0, 1.8), shown_fov(35.0, 1.0));
        for aspect in [0.46, 0.75, 1.0, 1.6] {
            let shown = shown_fov(35.0, aspect);
            // 較窄的那一邊看到的範圍不變
            let narrow = (shown.to_radians() * 0.5).tan() * aspect.min(1.0);
            assert!((narrow - (17.5_f64).to_radians().tan()).abs() < 1e-12, "{aspect}");
            assert!((square_fov(shown, aspect) - 35.0).abs() < 1e-9);
        }
        // 和 tools/glb-viewer/test/camera.mjs 相同的數字
        assert!((shown_fov(35.0, 0.5) - 64.470863).abs() < 1e-5, "{}", shown_fov(35.0, 0.5));
    }

    #[test]
    fn bad_setups_are_refused() {
        let ok = CameraSetup { shots: vec![shot("a"), shot("b")], start: Some("b".into()), ..Default::default() };
        assert!(ok.validate().is_ok());
        let change = |f: &dyn Fn(&mut CameraSetup)| {
            let mut c = ok.clone();
            f(&mut c);
            c.validate()
        };
        assert!(change(&|c| c.shots[1].id = "a".into()).is_err());
        assert!(change(&|c| c.start = Some("x".into())).is_err());
        assert!(change(&|c| c.shots[0].name = " ".into()).is_err());
        assert!(change(&|c| c.shots[0].target = c.shots[0].pos).is_err());
        assert!(change(&|c| c.shots[0].pos[0] = f64::NAN).is_err());
        assert!(change(&|c| c.shots[0].fov = 0.0).is_err());
        assert!(change(&|c| c.shots[0].roll = f64::INFINITY).is_err());
        assert!(change(&|c| c.shots[0].path = Some(CameraPath::default())).is_err());
    }

    #[test]
    fn a_move_swings_around_what_it_looks_at() {
        let pose = |pos, fov| CameraPose { pos, target: [0.0; 3], fov, flat: false, roll: fov - 30.0 };
        let mut m = CameraMove {
            from: pose([10.0, 0.0, 0.0], 30.0),
            to: pose([0.0, 20.0, 0.0], 40.0),
            orbit: true,
            secs: 2.0,
            elapsed: 1.0,
        };
        // 和 tools/glb-viewer/test/camera.mjs 相同的數字
        let half = m.now();
        assert!(half.pos.iter().zip([10.606602, 10.606602, 0.0]).all(|(a, b)| (a - b).abs() < 1e-5), "{half:?}");
        assert_eq!((half.fov, half.roll), (35.0, 5.0));
        m.orbit = false;
        assert_eq!(m.now().pos, [5.0, 10.0, 0.0]);
        m.elapsed = 2.0;
        assert!(m.done() && m.now() == m.to);
    }

    #[test]
    fn viewer_data_is_in_meters_with_y_up() {
        assert_eq!(CameraSetup::default().viewer(), None);
        let locked = CameraSetup { lock_turn: true, ..Default::default() };
        assert_eq!(locked.viewer().unwrap(), json!({ "start": null, "lockTurn": true, "lockZoom": false }));
        let setup = CameraSetup { shots: vec![shot("a")], start: Some("a".into()), ..Default::default() };
        let pos: Vec<f64> = serde_json::from_value(setup.viewer().unwrap()["start"]["pos"].clone()).unwrap();
        assert!(pos.iter().zip([0.1, 0.05, 0.2]).all(|(a, b)| (a - b).abs() < 1e-12), "{pos:?}");
    }

    #[test]
    fn a_recording_is_written_for_the_viewer_only_when_it_plays() {
        let mut s = shot("a");
        s.roll = 5.0;
        let about = Some(super::super::CameraAbout { object: "s_1".into(), first: true, at: [1000.0, 2000.0, 3000.0], carry: false });
        let frame = |secs: f64, x: f64| [secs, x, -200.0, 50.0, 0.0, 0.0, 0.0, 5.0];
        s.path = Some(CameraPath { about, frames: vec![frame(0.0, 100.0), frame(2.0, 300.0)] });
        let out = s.viewer(true);
        assert_eq!(out["about"], json!({ "object": "s_1", "first": true, "at": [1.0, 3.0, -2.0] }));
        assert_eq!(out["frames"][1], json!([2.0, 0.3, 0.05, 0.2, 0.0, 0.0, -0.0, 5.0]));
        assert_eq!((&out["roll"], &out["secs"]), (&json!(5.0), &json!(2.0)));
        assert!(s.viewer(false).get("frames").is_none());
        s.path.as_mut().unwrap().about.as_mut().unwrap().carry = true;
        assert_eq!(s.viewer(true)["about"]["carry"], json!(true));
    }
}
