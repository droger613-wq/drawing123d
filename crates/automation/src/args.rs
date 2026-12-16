//! 各指令的參數。MCP 與 CLI 都用同一組型別反序列化，多出來的欄位直接報錯。

use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewArgs {
    pub file: String,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InfoArgs {
    pub file: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryArgs {
    pub file: String,
    #[serde(default)]
    pub ids: Vec<String>,
    #[serde(default)]
    pub faces: bool,
    #[serde(default)]
    pub edges: bool,
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: usize,
    /// 語意選擇器（字串簡寫或帶參數物件，同 ops 的面／邊欄位）：
    /// 只解析不修改，每個實體回 `selection`（編號＋面／邊資訊）。
    #[serde(default)]
    pub select: Option<serde_json::Value>,
    /// 列出動畫段落、動作排程與診斷（0.32.0），不量測實體。
    #[serde(default)]
    pub anim: bool,
    /// 查這個動畫段落在 `t` 秒的各物件姿態（與 `t` 一起給）。
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default)]
    pub t: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunArgs {
    pub file: String,
    pub ops: Vec<serde_json::Value>,
    pub out: Option<String>,
    #[serde(default)]
    pub in_place: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportArgs {
    pub file: String,
    pub out: String,
    #[serde(default)]
    pub ids: Vec<String>,
    pub view: Option<String>,
    pub linear: Option<f64>,
    /// 匯出單位代號（mm/cm/m/km/in/ft/mi）：STL/SVG/DXF 縮放座標；
    /// STEP/3MF 維持 mm 宣告、GLB 固定公尺，指定非 mm 會報錯。省略時 STL/3MF 用 mm、
    /// SVG/DXF 跟隨文件顯示單位。
    #[serde(default)]
    pub unit: Option<String>,
    /// 動畫段落 id 或名稱（0.32.0）。GLB 有值時輸出含階層與動畫的 GLB；
    /// HTML 省略時輸出全部段落。`all` 代表全部段落。
    #[serde(default)]
    pub clips: Vec<String>,
    /// HTML 介面語言（zh-TW、en），預設 zh-TW。
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotArgs {
    pub file: String,
    pub out: Option<String>,
    #[serde(default)]
    pub ids: Vec<String>,
    pub view: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// 渲染預覽風格（0.3）：PBR＋ACES、環境背景、無邊線；省略＝一般模式。
    #[serde(default)]
    pub render: bool,
    #[serde(default)]
    pub force: bool,
}

/// 逐格 PNG 輸出（0.32.0）：一段動畫依幀率畫成 `frame_0001.png`… 與 `frames.json`。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FramesArgs {
    pub file: String,
    /// 動畫段落 id 或名稱。
    pub clip: String,
    /// 輸出資料夾（不存在會建立）。
    pub out: String,
    /// 幀率：30、29.97 或 30000/1001，預設 30。
    #[serde(default)]
    pub fps: Option<serde_json::Value>,
    pub view: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// 渲染預覽風格（同 snapshot）。
    #[serde(default)]
    pub render: bool,
    /// 清掉資料夾內舊的影格與 frames.json 重新輸出；省略時同設定續做，不同設定另開資料夾。
    #[serde(default)]
    pub force: bool,
}

/// 動畫碰撞預覽（0.50.0，P1a）：沿一段動畫找每對零件的首次接觸。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollideArgs {
    pub file: String,
    /// 動畫段落 id 或名稱。
    pub clip: String,
    /// 只檢查這些實體（最上層或內部 id）；省略＝全部可見實體。
    #[serde(default)]
    pub ids: Vec<String>,
    /// 查詢起點（秒），預設 0。
    pub from: Option<f64>,
    /// 查詢終點（秒），預設段落長度。
    pub to: Option<f64>,
    /// 接觸容差 mm，預設 0.01。
    pub tol: Option<f64>,
    /// 路徑細分容差 mm，預設 0.01。
    pub path_tol: Option<f64>,
    /// 碰撞形狀：mesh（預設）、hull、convex。
    pub shape: Option<String>,
    /// 忽略的配對：[["門","牆"], …]，只作用於這次查詢。
    #[serde(default)]
    pub ignore: Vec<Vec<String>>,
    /// 碰到就停：只回報最早的接觸。
    #[serde(default)]
    pub stop: bool,
}

/// lint 參數：門檻省略用預設（FDM 假設，見 `lint::LintOptions`），
/// 設 0 停用該檢查。`interference` 省略＝自動（實體數不多才跑布林）。
/// `strict` 只影響 CLI 結束碼（warning 也非 0），Api 本身忽略。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LintArgs {
    pub file: String,
    #[serde(default)]
    pub min_wall: Option<f64>,
    #[serde(default)]
    pub min_hole_d: Option<f64>,
    #[serde(default)]
    pub min_fillet_r: Option<f64>,
    #[serde(default)]
    pub min_chamfer_d: Option<f64>,
    #[serde(default)]
    pub tiny_face_area: Option<f64>,
    #[serde(default)]
    pub short_edge: Option<f64>,
    #[serde(default)]
    pub interference: Option<bool>,
    #[serde(default)]
    pub strict: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpsArgs {
    pub name: Option<String>,
    /// 一次回全部操作的完整說明（參數、預設值、enum、範例）與通用規則；
    /// 給了 name 時忽略（單一操作本來就是完整說明）。
    #[serde(default)]
    pub detail: bool,
}
