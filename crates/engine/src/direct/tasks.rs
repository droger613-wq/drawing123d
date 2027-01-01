//! 背景工作的請求與回覆型別。

use super::*;

/// 在專屬背景執行緒執行幾何運算與 I/O，避免阻塞 egui 繪圖迴圈。
pub enum WorkerTask {
    Mesh {
        key: String,
        geom: Geom,
    },
    FeaturePreview {
        request_id: u64,
        geom: Geom,
    },
    VerifyGeoms {
        request_id: u64,
        geoms: Vec<Geom>,
    },
    SketchRegions {
        sig: String,
        entities: Vec<SketchEntity>,
    },
    ProjectFace {
        sketch_id: String,
        geom: Geom,
        face: u32,
        matrix: [f64; 16],
    },
    /// 貼在面上的草圖要的輪廓；`tag` 由要求的人自己認。
    FaceOutline {
        tag: u64,
        geom: Geom,
        face: u32,
        matrix: [f64; 16],
    },
    OcctBoolean {
        request_id: u64,
        op: BoolOp,
        ids: Vec<String>,
        geom: Geom,
        t: Transform,
        color: String,
    },
    MeshBoolean {
        request_id: u64,
        op: BoolOp,
        groups: Vec<Vec<([f64; 16], Geom)>>,
        ids: Vec<String>,
    },
    ImportStep {
        name: String,
        text: String,
        hash: String,
    },
    Import123dx {
        file: String,
        base: String,
        bytes: Vec<u8>,
    },
    /// SketchUp .skp（OpenSKP 轉 GLB 再解析）；大檔要幾秒，放背景。
    ImportSkp {
        name: String,
        bytes: Vec<u8>,
    },
    Export2dView {
        path: PathBuf,
        dxf: bool,
        unit: geom::LengthUnit,
        solids: Vec<([f64; 16], Geom)>,
        sketches: Vec<geom::view2d::ViewSketch>,
        cam: ([f64; 3], [f64; 3], [f64; 3]),
    },
    ExportStep {
        path: PathBuf,
        items: Vec<([f64; 16], Geom)>,
    },
    /// 實體存成零件庫幾何：以 `matrix` 把擺放烘進幾何後匯出 STEP，
    /// 並解析回來驗證是單一實體，回傳 (STEP 文字, 雜湊, 解析結果)。
    /// 納入零件庫時 matrix 是單位矩陣（擺放留在 Instance 的 Transform，
    /// 之後加入的 Instance 從原點開始）；零件編輯存回時 matrix 是編輯
    /// 實體的世界擺放（移動／智慧縮放都烘進零件幾何）。
    SolidPartStep {
        request_id: u64,
        geom: Geom,
        matrix: [f64; 16],
    },
    ExportStl {
        path: PathBuf,
        items: Vec<([f64; 16], Geom)>,
        linear: f64,
        unit: geom::LengthUnit,
    },
    /// 匯出 3MF（0.29.0）：逐物件網格＋名稱＋顏色，mm 宣告、無單位對話框。
    Export3mf {
        path: PathBuf,
        items: Vec<ExportItem>,
        linear: f64,
    },
    /// 匯出 GLB（0.29.0）：逐物件網格＋名稱＋PBR 材質，公尺 Y-up 宣告、無單位對話框。
    ExportGlb {
        path: PathBuf,
        items: Vec<ExportItem>,
        linear: f64,
    },
    /// 含動畫的 GLB，或包成離線單檔 HTML（0.32.0）。節點階層與關鍵
    /// 影格由文件層 `Doc::anim_export_plan` 先算好。
    ExportAnim {
        path: PathBuf,
        meshes: Vec<ExportItem>,
        nodes: Vec<geom::glb::GlbSceneNode>,
        animations: Vec<geom::glb::GlbAnimation>,
        linear: f64,
        html: Option<crate::anim_export::HtmlOpts>,
    },
}

pub enum WorkerDone {
    Mesh {
        key: String,
        result: Result<MeshOutput, String>,
    },
    FeaturePreview {
        request_id: u64,
        geom: Geom,
        result: Result<MeshOutput, String>,
    },
    VerifiedGeoms {
        request_id: u64,
        result: Result<Vec<(String, DisplayMesh)>, String>,
    },
    SketchRegions {
        sig: String,
        result: Result<Vec<SketchRegion>, String>,
    },
    ProjectFace {
        sketch_id: String,
        result: Result<Vec<SketchEntity>, String>,
    },
    FaceOutline {
        tag: u64,
        result: Result<Vec<SketchEntity>, String>,
    },
    OcctBoolean {
        request_id: u64,
        op: BoolOp,
        ids: Vec<String>,
        geom: Geom,
        t: Transform,
        color: String,
        result: Result<MeshOutput, String>,
    },
    MeshBoolean {
        request_id: u64,
        op: BoolOp,
        ids: Vec<String>,
        result: Result<MeshBoolResult, String>,
    },
    ImportStep {
        name: String,
        text: String,
        hash: String,
        result: Result<StepAssembly, String>,
    },
    Import123dx {
        file: String,
        result: Result<Imported123dx, String>,
    },
    ImportSkp {
        name: String,
        result: Result<geom::glb::GlbImport, String>,
    },
    ExportFinished {
        message: Result<String, String>,
    },
    SolidPartStep {
        request_id: u64,
        result: Result<(String, String, StepAssembly), String>,
    },
    #[cfg(target_arch = "wasm32")]
    ExportBytes {
        filename: String,
        bytes: Vec<u8>,
        message: String,
    },
}
