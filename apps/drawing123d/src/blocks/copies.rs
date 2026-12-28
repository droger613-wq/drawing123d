//! 試玩中複製出來的物件與被刪掉的原物件；只在記憶體裡，停止就丟掉。
//!
//! 位置的算法見 `app/blocks_spawn.rs`，匯出的 HTML 對應 `copies.js`。

use geom::anim::AnimTarget;
use glam::{DMat4, DVec3};
use std::collections::HashSet;

/// 複製品的一塊；複製群組時有好幾塊。
pub(crate) struct CopyPart {
    /// 整個複製品的編號。
    pub(crate) uid: String,
    /// 這一塊的編號；只有一塊時和 `uid` 相同。
    pub(crate) id: String,
    /// 照哪一塊做的。
    pub(crate) source: AnimTarget,
    /// 自己與原物件在積木裡的寫法，事件與指令靠它認。
    pub(crate) names: Vec<String>,
    pub(crate) world: DMat4,
    /// 這一幀被刪掉；做完這一幀的指令才拿掉，才問得到它在哪裡。
    pub(crate) dead: bool,
}

#[derive(Default)]
pub(crate) struct Copies {
    pub(crate) list: Vec<CopyPart>,
    /// 被刪掉的原物件（零件的編號）。
    pub(crate) gone: HashSet<String>,
}

/// `names` 的物件是不是積木說的 `name`；結尾有 `!` 時只指原物件，不含複製品。
pub(crate) fn called(names: &[String], name: &str) -> bool {
    let has = |id: &str| names.iter().any(|n| n == id);
    match name.strip_suffix('!') {
        Some(id) => has(id) && !names[0].starts_with('@'),
        None => has(name),
    }
}

impl Copies {
    pub(crate) fn get(&self, id: &str) -> Option<&CopyPart> {
        self.list.iter().find(|c| c.id == id)
    }
}

/// 從 `start` 往 `dir` 射出時，中心要放在哪裡才不會卡在方框（最小, 最大）裡；`half` 是射出去的東西的一半大小。
pub(crate) fn muzzle(start: DVec3, dir: DVec3, (lo, hi): (DVec3, DVec3), half: DVec3) -> DVec3 {
    let ways = (0..3).filter(|k| dir[*k].abs() > 1e-9);
    let out = ways.map(|k| (if dir[k] > 0.0 { hi[k] + half[k] } else { lo[k] - half[k] } - start[k]) / dir[k]);
    let far = out.fold(f64::INFINITY, f64::min);
    // 留 1 mm，才不會一出來就碰到自己
    start + dir * (if far.is_finite() { far.max(0.0) } else { 0.0 } + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_original_alone_can_be_named() {
        let names = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let (first, copy) = (names(&["s_1", "g_1"]), names(&["@1", "s_1", "g_1"]));
        assert!(called(&first, "g_1") && called(&copy, "g_1") && called(&copy, "@1"));
        assert!(called(&first, "g_1!") && !called(&copy, "g_1!") && !called(&first, "s_2!"));
    }

    // 同樣的數字也在 tools/glb-viewer/test/copies.mjs
    #[test]
    fn a_shot_starts_just_outside_the_shooter() {
        let body = (DVec3::new(-10.0, -10.0, 0.0), DVec3::new(10.0, 10.0, 100.0));
        let from = |start, dir| muzzle(start, dir, body, DVec3::splat(5.0));
        assert_eq!(from(DVec3::new(0.0, 0.0, 90.0), DVec3::X), DVec3::new(16.0, 0.0, 90.0));
        assert_eq!(from(DVec3::new(0.0, 0.0, 90.0), DVec3::NEG_Z), DVec3::new(0.0, 0.0, -6.0));
        let up = from(DVec3::new(0.0, 0.0, 90.0), DVec3::new(0.0, 0.6, 0.8));
        assert!((up - DVec3::new(0.0, 11.85, 105.8)).length() < 1e-9, "{up}");
    }
}
