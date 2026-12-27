//! 鏡頭：存下來的視角、開場用哪一個，以及玩家能不能轉動或縮放。
//!
//! 畫面比例因裝置而異，所以視角記的是畫面正中央的正方形：直式手機以寬度、
//! 橫式平板以高度為準，這個正方形裡的東西在任何螢幕都看得到。

use crate::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

/// 視角的角度範圍（度）。
pub const FOV_RANGE: std::ops::RangeInclusive<f64> = 5.0..=120.0;
const MM_TO_M: f64 = 0.001;
/// 鏡頭與看著的位置至少離這麼遠（mm），再近方向就算不準。
const NEAREST: f64 = 0.01;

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

    pub fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        for s in &self.shots {
            let apart = (0..3).map(|i| (s.pos[i] - s.target[i]).powi(2)).sum::<f64>().sqrt();
            let finite = s.pos.iter().chain(&s.target).all(|v| v.is_finite());
            if !finite || apart < NEAREST || !FOV_RANGE.contains(&s.fov) {
                return Err("鏡頭的位置或視角不正確".into());
            }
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
        let at = |p: Vec3| [p[0], p[2], -p[1]].map(|v| v * MM_TO_M);
        let start = self.start_shot().map(|s| json!({ "pos": at(s.pos), "target": at(s.target), "fov": s.fov }));
        Some(json!({ "start": start, "lockTurn": self.lock_turn, "lockZoom": self.lock_zoom }))
    }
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
        CameraShot { id: id.into(), name: "門口".into(), pos: [100.0, -200.0, 50.0], target: [0.0; 3], fov: 35.0 }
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
}
