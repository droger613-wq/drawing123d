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
    /// 剛產生、畫面還沒畫到時用的中心。
    pub(crate) center: DVec3,
    /// 這一幀被刪掉；做完這一幀的指令才拿掉，才問得到它在哪裡。
    pub(crate) dead: bool,
}

#[derive(Default)]
pub(crate) struct Copies {
    pub(crate) list: Vec<CopyPart>,
    /// 被刪掉的原物件（零件的編號）。
    pub(crate) gone: HashSet<String>,
}

impl Copies {
    pub(crate) fn get(&self, id: &str) -> Option<&CopyPart> {
        self.list.iter().find(|c| c.id == id)
    }
}
