//! 碰撞預覽與干涉檢查（0.50.0，規劃 P1）。
//!
//! - [`sweep`]：沿動畫找出每對零件的首次接觸（P1a）。姿態由 `geom::anim`
//!   求值，與播放、GLB、PNG 輸出一致；搜尋不依賴顯示幀率：先依動作起訖
//!   分段，再依運動誤差細分，用 Parry 的非線性掃掠求接觸區間，最後以
//!   精確姿態二分法收斂到接觸容差以內。
//! - [`run`]：從文件層給的 [`geom::collide_plan::CollidePlan`] 三角化、
//!   建立碰撞形狀並執行；CLI、MCP、桌面與網頁背景工作共用。
//!
//! 單位：長度 mm、時間秒、角度度。

pub mod mesh;
pub mod run;
pub mod shape;
pub mod sweep;

use serde::{Deserialize, Serialize};

pub use shape::ShapeMode;

/// 檢查設定。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CollideOpts {
    /// 接觸容差（mm）：距離小於等於這個值就算接觸。
    pub contact_tol: f64,
    /// 路徑細分容差（mm）：區間內以螺旋運動近似時，零件外框角點偏離實際姿態的上限。
    pub path_tol: f64,
    /// 三角化弦高（mm）。
    pub linear: f64,
    pub shape: ShapeMode,
    /// 查詢區間（秒，段落時間）；缺省為整段。
    pub t0: Option<f64>,
    pub t1: Option<f64>,
    /// 忽略的零件配對（實體 id），只作用於這次查詢。
    pub ignore: Vec<(String, String)>,
    /// 碰到就停：只回報最早的接觸。
    pub stop_at_first: bool,
}

impl Default for CollideOpts {
    fn default() -> Self {
        Self {
            contact_tol: 0.01,
            path_tol: 0.01,
            linear: 0.1,
            shape: ShapeMode::Mesh,
            t0: None,
            t1: None,
            ignore: Vec::new(),
            stop_at_first: false,
        }
    }
}

/// 報告中的零件。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyRef {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// 查詢起點就已有體積重疊（頂點深入另一件超過接觸容差）。
    InitialOverlap,
    /// 查詢起點已貼合（距離在接觸容差內，可能是允許的配合面）。
    InitialTouch,
    /// 運動中新出現的接觸。
    Contact,
}

/// 零件在事件當下相對查詢起點的運動量。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BodyMotion {
    /// 旋轉角（度，0–180）。
    pub angle_deg: f64,
    /// 原點位移（mm）。
    pub travel_mm: f64,
}

/// 一筆接觸。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CollideEvent {
    pub kind: EventKind,
    pub a: BodyRef,
    pub b: BodyRef,
    /// 段落時間（秒）。
    pub t: f64,
    /// 接觸位置（世界座標 mm）；無法取得時為 `None`。
    pub point: Option<[f64; 3]>,
    /// 由 a 指向 b 的接觸法向。
    pub normal: Option<[f64; 3]>,
    /// 起始重疊的估計深度（mm）。
    pub depth: Option<f64>,
    pub a_motion: BodyMotion,
    pub b_motion: BodyMotion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitCode {
    /// 區間內縮放改變，碰撞形狀不再對應。
    ScaleChange,
    /// 矩陣帶剪切或退化，無法以剛體姿態表示。
    NotRigid,
    /// 網格不封閉：只檢查表面，無法判斷包覆或體積重疊。
    OpenMesh,
    /// 沒有可用的網格（三角化失敗或空白）。
    NoMesh,
    /// 碰撞函式庫不支援這組形狀查詢。
    Unsupported,
    /// 使用者中途取消，之後的區間未檢查。
    Cancelled,
}

/// 未驗證的區間或限制。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limitation {
    pub code: LimitCode,
    pub body: Option<BodyRef>,
    /// 未驗證的時間區間（秒）；整段時為查詢起訖。
    pub t0: f64,
    pub t1: f64,
    pub detail: String,
}

/// 結論。起始重疊或播放中有新的接觸是 `Contact`；起始貼合（鉸鏈、靠牆）是允許的
/// 配合，只列在事件裡、不算碰撞。只有沒有碰撞、也沒有任何未驗證區間時才是 `NoContact`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Contact,
    NoContact,
    /// 沒找到接觸，但有未驗證的區間，不能當作安全通過。
    Unverified,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CollideStats {
    pub bodies: usize,
    pub moving: usize,
    /// 實際搜尋的配對數。
    pub pairs: usize,
    /// 全程相對靜止、略過的配對數（交給靜態干涉檢查）。
    pub pairs_static: usize,
    /// 掃過範圍不相交而略過的配對數。
    pub pairs_far: usize,
    pub pairs_ignored: usize,
    pub segments: usize,
    pub casts: usize,
    pub triangles: usize,
    pub elapsed_ms: f64,
}

/// 檢查結果。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CollideReport {
    pub clip_id: Option<String>,
    pub t0: f64,
    pub t1: f64,
    pub verdict: Verdict,
    pub events: Vec<CollideEvent>,
    pub limitations: Vec<Limitation>,
    /// 使用的方法與容差（報告必附）。
    pub method: MethodInfo,
    pub stats: CollideStats,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MethodInfo {
    pub engine: String,
    pub shape: ShapeMode,
    pub contact_tol: f64,
    pub path_tol: f64,
    pub linear: f64,
}

impl MethodInfo {
    pub fn new(opts: &CollideOpts) -> Self {
        Self {
            engine: format!("parry3d-f64 {}", PARRY_VERSION),
            shape: opts.shape,
            contact_tol: opts.contact_tol,
            path_tol: opts.path_tol,
            linear: opts.linear,
        }
    }
}

/// 鎖定的 Parry 版本（與工作區 Cargo.toml 一致）。
pub const PARRY_VERSION: &str = "0.31.1";

/// 中途取消與進度回報。
#[derive(Debug, Default)]
pub struct Control {
    pub cancel: std::sync::atomic::AtomicBool,
    /// 已完成的配對數／總配對數。
    pub done: std::sync::atomic::AtomicUsize,
    pub total: std::sync::atomic::AtomicUsize,
}

impl Control {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests;
