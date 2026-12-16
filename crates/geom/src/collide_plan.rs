//! 碰撞檢查的輸入資料（0.50.0，規劃 P1）：文件層把可碰撞的實體、
//! 各自對應的動畫目標與網格整理成這份資料，`collide` crate 據此三角化、
//! 建立碰撞形狀並求首次接觸或靜態干涉。這裡只有純資料，不依賴碰撞函式庫。

use crate::Geom;
use crate::anim::math::M4;
use crate::anim::{AnimClip, AnimScene, AnimTarget};

/// 一個參與碰撞檢查的實體。
#[derive(Clone, Debug)]
pub struct CollideBody {
    /// 實體節點 id 或組裝實例 id（忽略配對、報告都用這個）。
    pub id: String,
    pub name: String,
    /// 帶動這個實體的動畫目標（實例或節點）。
    pub target: AnimTarget,
    /// 實體相對目標節點的偏移：世界矩陣 = 目標世界矩陣 × `offset`。
    pub offset: M4,
    /// [`CollidePlan::meshes`] 的索引（相同幾何共用）。
    pub mesh: usize,
}

/// 一次碰撞檢查的輸入。
#[derive(Clone, Debug)]
pub struct CollidePlan {
    pub scene: AnimScene,
    /// 動畫段落；`None` 時只做靜止姿態的檢查。
    pub clip: Option<AnimClip>,
    /// 不重複的幾何（各自的局部座標）。
    pub meshes: Vec<Geom>,
    pub bodies: Vec<CollideBody>,
}
