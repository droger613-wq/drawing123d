//! 試玩換場景走到哪一步；怎麼做在 `app/blocks_travel.rs`。

use logic_run::GoScene;

pub(crate) enum Travel {
    /// 淡出中，遊戲停住。
    Out { go: GoScene, since: f64 },
    /// 已經換了場景，等形狀算好。
    Load { go: GoScene, since: f64 },
    /// 等物理準備好。
    Start { secs: f64 },
    /// 新場景已經開始，淡入中。
    In { since: f64, secs: f64 },
}

impl Travel {
    /// 還沒開始玩下一個場景。
    pub(crate) fn away(&self) -> bool {
        !matches!(self, Self::In { .. })
    }

    /// 黑幕多濃，0 到 1。
    pub(crate) fn dark(&self, now: f64) -> f64 {
        let part = |since: f64, secs: f64| if secs > 0.0 { ((now - since) / (secs * 0.5)).clamp(0.0, 1.0) } else { 1.0 };
        match self {
            Self::Out { go, since } => part(*since, go.secs),
            Self::In { since, secs } => 1.0 - part(*since, *secs),
            Self::Load { .. } | Self::Start { .. } => 1.0,
        }
    }
}
