//! 場景裡的入口與觸發區：看不見的位置與範圍，由積木決定走到時做什麼。

use crate::Vec3;
use crate::anim::AnimTarget;
use crate::anim::math::{self, M4};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

/// 換到這個場景時，物件從哪裡出現。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// 物件底面中央放在這裡（世界座標 mm）。
    pub at: Vec3,
    /// 物件從模型裡的方向再繞 Z 轉多少度；0 是維持原來的方向。
    #[serde(default)]
    pub turn: f64,
    /// 從這裡出現的物件；沒有時只換場景。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<AnimTarget>,
}

/// 物件走進或離開時會觸發積木的方塊範圍。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub id: String,
    pub name: String,
    /// 底面中央（世界座標 mm）。
    pub at: Vec3,
    /// 寬、深、高（mm）。
    pub size: Vec3,
    /// 繞 Z 轉的角度（度）。
    #[serde(default)]
    pub turn: f64,
}

/// 一個場景的入口、觸發區與換場景時的設定。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Places {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<Entry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<Zone>,
    /// 每次進場景都從頭算的變數 id；其他的換場景時帶到同名的變數。
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub own_vars: BTreeSet<String>,
}

/// 物件底面中央搬到 `at` 並轉 `turn` 度的移動；`bounds` 是它現在的外框（世界座標）。
pub fn arrive(at: Vec3, turn: f64, (lo, hi): (Vec3, Vec3)) -> M4 {
    let foot = [(lo[0] + hi[0]) * -0.5, (lo[1] + hi[1]) * -0.5, -lo[2]];
    math::mul3(&math::translation(at), &turned(turn), &math::translation(foot))
}

fn turned(deg: f64) -> M4 {
    math::quat_to_mat(math::quat_from_axis_angle([0.0, 0.0, 1.0], deg.to_radians()))
}

/// 方框的八個角。
fn corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|i| std::array::from_fn(|k| if i >> k & 1 == 0 { lo[k] } else { hi[k] }))
}

impl Zone {
    /// 世界座標的八個角；第 `i` 個的 X、Y、Z 看 `i` 的三個位元。
    pub fn corners(&self) -> [Vec3; 8] {
        let frame = math::mul(&math::translation(self.at), &turned(self.turn));
        let half = [self.size[0] * 0.5, self.size[1] * 0.5];
        let list = corners([-half[0], -half[1], 0.0], [half[0], half[1], self.size[2]]);
        list.map(|p| math::transform_point(&frame, p))
    }

    /// 物件有沒有碰到這個範圍；`world` 是它現在的位置，`bounds` 是它自己座標裡的外框。
    /// 和 `tools/glb-viewer/src/zones.js` 算法相同。
    pub fn touches(&self, world: &M4, (lo, hi): (Vec3, Vec3)) -> bool {
        let into = math::mul3(&turned(-self.turn), &math::translation(self.at.map(|v| -v)), world);
        let list = corners(lo, hi).map(|p| math::transform_point(&into, p));
        let range = |k: usize| {
            let of = |f: fn(f64, f64) -> f64, from| list.iter().map(|p| p[k]).fold(from, f);
            (of(f64::min, f64::INFINITY), of(f64::max, f64::NEG_INFINITY))
        };
        let area = [(-self.size[0] * 0.5, self.size[0] * 0.5), (-self.size[1] * 0.5, self.size[1] * 0.5), (0.0, self.size[2])];
        (0..3).all(|k| range(k).0 < area[k].1 && range(k).1 > area[k].0)
    }
}

impl Places {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.zones.is_empty() && self.own_vars.is_empty()
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn zone(&self, id: &str) -> Option<&Zone> {
        self.zones.iter().find(|z| z.id == id)
    }

    /// 編號不重複、數值合理。
    pub fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        let entries = self.entries.iter().map(|e| (&e.id, e.at, e.turn));
        for (id, at, turn) in entries.chain(self.zones.iter().map(|z| (&z.id, z.at, z.turn))) {
            // 編號會寫成「場景/入口」
            if id.is_empty() || id.contains('/') || !ids.insert(id) {
                return Err("入口或觸發區的編號不正確".into());
            }
            if !at.iter().chain([&turn]).all(|v| v.is_finite()) {
                return Err("入口或觸發區的位置必須是有限數值".into());
            }
        }
        if self.zones.iter().flat_map(|z| z.size).any(|v| !v.is_finite() || v <= 0.0) {
            return Err("觸發區的寬、深、高要大於 0".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(turn: f64) -> Zone {
        Zone { id: "z".into(), name: String::new(), at: [100.0, 0.0, 0.0], size: [40.0, 10.0, 20.0], turn }
    }

    // 同樣的數字也在 tools/glb-viewer/test/zones.mjs
    #[test]
    fn a_box_touches_the_zone_only_when_they_overlap() {
        let own = ([-5.0; 3], [5.0; 3]);
        let hit = |turn, at| zone(turn).touches(&math::translation(at), own);
        assert!(hit(0.0, [76.0, 0.0, 5.0]) && !hit(0.0, [74.0, 0.0, 5.0]));
        assert!(!hit(0.0, [100.0, 20.0, 5.0]) && hit(90.0, [100.0, 20.0, 5.0]), "轉過之後跟著轉");
        assert!(!hit(0.0, [100.0, 0.0, 26.0]) && hit(0.0, [100.0, 0.0, 24.0]));
        assert!(!hit(0.0, [100.0, 0.0, -5.0]), "只貼著不算");
    }

    #[test]
    fn arriving_puts_the_foot_on_the_entry() {
        let bounds = ([10.0, 20.0, 5.0], [30.0, 30.0, 45.0]);
        let m = arrive([200.0, 0.0, 3.0], 90.0, bounds);
        assert!(math::dist(math::transform_point(&m, [20.0, 25.0, 5.0]), [200.0, 0.0, 3.0]) < 1e-9);
        // 原本在右邊的一點，轉 90 度後到後面
        assert!(math::dist(math::transform_point(&m, [30.0, 25.0, 5.0]), [200.0, 10.0, 3.0]) < 1e-9);
    }

    #[test]
    fn bad_places_are_refused() {
        let mut places = Places { zones: vec![zone(0.0)], ..Default::default() };
        assert!(places.validate().is_ok() && !places.is_empty());
        places.zones[0].size[1] = 0.0;
        assert!(places.validate().is_err());
        places.zones[0] = zone(0.0);
        let entry = |id: &str| Entry { id: id.into(), name: String::new(), at: [0.0; 3], turn: 0.0, object: None };
        for id in ["z", "a/b", ""] {
            places.entries = vec![entry(id)];
            assert!(places.validate().is_err(), "{id}");
        }
    }
}
