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
    /// 原網格的 id：`ids` 的每個實體回 `deviation`（與它的距離統計）。
    #[serde(default)]
    pub deviation: Option<String>,
    /// 偏差比例用的容差（mm），預設 0.1。
    #[serde(default)]
    pub tolerance: Option<f64>,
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
    /// 全部段落接續匯出（0.38.1）：選取段落依清單順序合併成一段
    /// （跳過 0 秒空段落）再匯出，HTML／GLB 只含一條接續動畫。
    #[serde(default)]
    pub sequence: bool,
    /// HTML 介面語言（zh-TW、en），預設 zh-TW。
    #[serde(default)]
    pub lang: Option<String>,
    /// HTML 匯出樣式（0.33.5）：normal 一般模式（格線＋邊線）或
    /// render 渲染樣式（環境光、無格線邊線，預設）。
    #[serde(default)]
    pub style: Option<String>,
    /// HTML 與 Bevy 專案要放的內容：all（預設，全部）、animation、interact、logic、physics、camera、guide 或 figures（Bevy 專案才有）。
    #[serde(default)]
    pub include: Option<String>,
    /// Bevy 專案（.zip）：只要 `drawing123d` 資料夾，換進已經有的專案。
    #[serde(default)]
    pub model_only: bool,
    /// HTML 要放哪些場景：all 或 current。省略時有多個場景就全部放，指定了 `ids` 或 `clips` 則只放目前的。
    #[serde(default)]
    pub scenes: Option<String>,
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
    /// 算繪引擎：raster 光柵（預設）；擬真算繪單張 PNG 用 auto（有 GPU 用 GPU，否則 CPU）、gpu 或 cpu。
    #[serde(default)]
    pub engine: Option<String>,
    /// 路徑追蹤每像素取樣數，預設 16，上限 256。
    #[serde(default)]
    pub spp: Option<u32>,
    /// 擬真算繪後降噪，預設開。
    #[serde(default)]
    pub denoise: Option<bool>,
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
    /// 輸出格式：png 連續圖（預設）或 mp4 影片（0.36.0）。
    #[serde(default)]
    pub format: Option<String>,
    /// 算繪引擎：raster 光柵（png 預設）；擬真算繪用 auto（mp4 預設）、gpu 或 cpu。
    #[serde(default)]
    pub engine: Option<String>,
    /// 路徑追蹤每像素取樣數，預設 16，上限 256。
    #[serde(default)]
    pub spp: Option<u32>,
    /// 擬真算繪後降噪，預設開。
    #[serde(default)]
    pub denoise: Option<bool>,
    /// 全部段落接續匯出（0.38.1）：全部段落依清單順序合併成一段
    /// （跳過 0 秒空段落）逐格輸出，`clip` 可給 all。
    #[serde(default)]
    pub sequence: bool,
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
    /// 接觸圖 NEAR_GAP 門檻 mm（預設 1.0）。
    #[serde(default)]
    pub near_gap: Option<f64>,
    /// 接觸圖 CONTACT 距離容差 mm（預設 0.01）。
    #[serde(default)]
    pub contact_tol: Option<f64>,
    #[serde(default)]
    pub strict: bool,
}

/// section 剖面查詢參數（0.37.0）：軸向平面切面 loop 與面積。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionArgs {
    pub file: String,
    /// 剖面軸 x／y／z（預設 z，即指定高度）。
    #[serde(default)]
    pub axis: Option<String>,
    /// 平面在該軸的座標 mm（預設 0）。
    #[serde(default)]
    pub offset: f64,
    /// 匯出剖面 2D 圖檔（.svg／.dxf，單位 mm，含孔洞）；省略只回報告。
    #[serde(default)]
    pub out: Option<String>,
    #[serde(default)]
    pub force: bool,
}

/// schedule 數量表參數：讀取參數化建築元件與零件/物件清單，可匯出 CSV。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleArgs {
    pub file: String,
    #[serde(default)]
    pub by_storey: bool,
    /// 省略 = 全部；空字串 = 未標記；其他 = 標記 id 或名稱。
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
    /// 匯出 UTF-8 BOM CSV；省略只回 JSON 報告。
    #[serde(default)]
    pub out: Option<String>,
    #[serde(default)]
    pub force: bool,
}

/// model 網格造型參數（0.38.0）。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelArgs {
    pub file: String,
    pub id: String,
    /// decimate／shell／bevel／subsurf。
    pub op: String,
    #[serde(default)]
    pub target_faces: Option<usize>,
    #[serde(default)]
    pub ratio: Option<f64>,
    #[serde(default)]
    pub thickness: Option<f64>,
    #[serde(default)]
    pub open_top: bool,
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub levels: Option<u32>,
    #[serde(default)]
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
pub struct OpsArgs {
    pub name: Option<String>,
    /// 一次回全部操作的完整說明（參數、預設值、enum、範例）與通用規則；
    /// 給了 name 時忽略（單一操作本來就是完整說明）。
    #[serde(default)]
    pub detail: bool,
}

/// collision 參數（0.33.0 P1）：有 clip 時做動畫首次接觸預覽＋在 t 秒
/// 做干涉複核；沒 clip 只做靜態干涉檢查。容差省略用預設。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollisionArgs {
    pub file: String,
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default)]
    pub t: Option<f64>,
    #[serde(default)]
    pub tolerance_mm: Option<f64>,
    #[serde(default)]
    pub volume_tolerance_mm3: Option<f64>,
    /// 忽略配對 "idA:idB"（可重複，名稱也可以）。
    #[serde(default)]
    pub ignore: Vec<String>,
    #[serde(default)]
    pub stop_at_contact: bool,
    /// 碰撞形狀：mesh（預設）／hull 凸包／convex 凸形組合。
    #[serde(default)]
    pub shape_mode: Option<String>,
    /// 只影響 CLI 結束碼（有接觸／干涉／無法判定時非 0）。
    #[serde(default)]
    pub strict: bool,
}

/// physics 參數（0.35.0 P2）：設定預設用文件內存的物理設定，
/// `setup` 可給完整 JSON 覆寫。預設只回報告；`bake` 才把設定與
/// 烘焙段落寫到 `out` 或原檔（`in_place`，先備份 .bak）。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicsArgs {
    pub file: String,
    /// 完整物理設定 JSON（bodies／joints／gravity／duration／dt／
    /// sample_fps／ground_enabled／ground_height；bodies 含
    /// bounce_dir／bounce_speed）。
    #[serde(default)]
    pub setup: Option<serde_json::Value>,
    /// 覆寫模擬時長（秒）。
    #[serde(default)]
    pub duration: Option<f64>,
    /// 動態／碰撞後動態物件缺密度時的預設密度 kg/m³。
    #[serde(default)]
    pub density: Option<f64>,
    /// 把設定與烘焙段落寫檔（需 out 或 in_place）。
    #[serde(default)]
    pub bake: bool,
    /// 烘焙段落名稱，預設「物理模擬」（同名段落取代）。
    #[serde(default)]
    pub clip_name: Option<String>,
    /// 段落銜接：接此段落（id 或名稱）末姿態起跑，前段移動中的
    /// 固定物件延續推擠；省略從靜止姿態起跑。
    #[serde(default)]
    pub handoff_clip: Option<String>,
    /// 關閉地面（地面預設開、高度 0＝底板格線面）。
    #[serde(default)]
    pub no_ground: bool,
    /// 覆寫地面高度 mm（同時開啟地面，除非 no_ground）。
    #[serde(default)]
    pub ground_height: Option<f64>,
    #[serde(default)]
    pub out: Option<String>,
    #[serde(default)]
    pub in_place: bool,
    #[serde(default)]
    pub force: bool,
}
