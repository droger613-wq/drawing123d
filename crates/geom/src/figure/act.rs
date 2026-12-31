//! 解說的一步裡，人物走去哪裡、伸手碰什麼、手上拿什麼、做哪一段動作。
//!
//! 這裡是要做的事與時間安排；某一秒的樣子在 `stage.rs`。

use crate::Vec3;
use crate::anim::AnimTarget;
use serde::{Deserialize, Serialize};

/// 一步最多幾個人物做事。
pub const ACT_MAX: usize = 8;
/// 轉身、手伸過去、手收回來各幾秒。
pub(super) const TURN: f64 = 0.35;
pub(super) const OUT: f64 = 0.5;
pub(super) const BACK: f64 = 0.5;
/// 每秒走身高的幾倍。
const PACE: f64 = 0.75;

/// 一個人物在一步裡做的事，照這個順序：走過去、拿起或放回工具、伸手、做動作。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FigureAct {
    /// 人物（群組）的 id。
    pub figure: String,
    /// 走到哪個定點：那個場景的入口 id。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub go: Option<String>,
    #[serde(default, skip_serializing_if = "Hold::is_keep")]
    pub hold: Hold,
    /// 伸手碰哪個物件，一直碰到這一步結束；物件被動畫帶著走時手也跟著。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<AnimTarget>,
    /// 做哪一段動作（這套骨架的動作 id）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<String>,
    /// 用左手伸手與拿東西；沒有時用右手。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left: bool,
}

/// 手上的東西怎麼變。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// 維持原來的樣子。
    #[default]
    Keep,
    /// 拿起來；另一手的東西不變。
    Take(Grip),
    /// 放回原來的位置。
    Back,
}

impl Hold {
    fn is_keep(&self) -> bool {
        *self == Self::Keep
    }
}

/// 工具怎麼拿。沒調整時長的方向和手臂垂直，手臂垂下時朝前。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grip {
    pub tool: AnimTarget,
    /// 握在長的方向的哪裡，0 是一端、1 是另一端。
    pub along: f64,
    /// 再轉幾度：繞工具的長邊、繞手臂、繞手掌兩側。
    #[serde(default)]
    pub turn: Vec3,
}

impl Grip {
    pub fn new(tool: AnimTarget) -> Self {
        Self { tool, along: 0.15, turn: [0.0; 3] }
    }

    /// 改握另一頭。
    pub fn flip(&mut self) {
        self.along = 1.0 - self.along;
        self.turn[2] = if self.turn[2] > 0.0 { self.turn[2] - 180.0 } else { self.turn[2] + 180.0 };
    }
}

impl FigureAct {
    /// 用哪隻手：0 是左手、1 是右手。
    pub(super) fn side(&self) -> usize {
        usize::from(!self.left)
    }

    pub fn is_idle(&self) -> bool {
        *self == Self { figure: self.figure.clone(), left: self.left, ..Default::default() }
    }
}

/// 一步裡的人物安排合不合理：一個人物只出現一次，數值正常。
pub fn check_acts(acts: &[FigureAct]) -> Result<(), String> {
    if acts.len() > ACT_MAX {
        return Err("一個解說步驟最多 8 個人物做事".into());
    }
    if acts.iter().enumerate().any(|(i, a)| acts[..i].iter().any(|b| b.figure == a.figure)) {
        return Err("同一個解說步驟裡，每個人物只能安排一次".into());
    }
    let good = |g: &Grip| (0.0..=1.0).contains(&g.along) && g.turn.iter().all(|v| v.is_finite());
    if acts.iter().any(|a| matches!(&a.hold, Hold::Take(g) if !good(g))) {
        return Err("工具的握法不正確".into());
    }
    Ok(())
}

/// 走這段路要幾秒；`tall` 是人物的身高。很短就當作沒動。
pub fn walk_secs(from: Vec3, to: Vec3, tall: f64) -> f64 {
    let far = crate::anim::math::dist(from, to);
    if far < 1.0 { 0.0 } else { far / (tall.max(1.0) * PACE) }
}

/// 一個人物做的事各從第幾秒開始。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beats {
    /// 開始走與走到的時間；沒有走時兩個一樣。
    pub walk: (f64, f64),
    /// 面向要去的方向的時間。
    pub faced: f64,
    /// 碰到工具的時間。
    pub grab: Option<f64>,
    /// 碰到物件的時間。
    pub reach: Option<f64>,
    /// 開始做動作的時間。
    pub motion: f64,
    /// 全部做完的時間；動作只算一次。
    pub end: f64,
}

impl Beats {
    /// `walk` 是走路的秒數，`motion` 是動作的長度。
    pub fn new(act: &FigureAct, walk: f64, motion: Option<f64>) -> Self {
        let mut out = Self::default();
        let mut now = 0.0;
        if act.go.is_some() {
            out.walk = if walk > 0.0 { (TURN, TURN + walk) } else { (0.0, 0.0) };
            now = out.walk.1 + TURN;
            out.faced = now;
        }
        if act.hold != Hold::Keep {
            out.grab = Some(now + TURN + OUT);
            now += TURN + OUT + BACK;
        }
        if act.reach.is_some() {
            now += TURN + OUT;
            out.reach = Some(now);
        }
        out.motion = now;
        out.end = now + motion.unwrap_or(0.0);
        out
    }

    /// 這一步的動畫等到這時候才開始：手碰到東西了才一起動。
    pub fn cue(all: &[Self]) -> f64 {
        all.iter().filter_map(|b| b.reach).fold(0.0, f64::max)
    }
}

#[cfg(test)]
#[path = "act_tests.rs"]
mod tests;
