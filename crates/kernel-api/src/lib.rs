//! L0 幾何核心抽象 Trait：將文件／會話層與具體幾何核心（OCCT + manifold-rust 或未來 solidcore）完全解耦。
use geom::{BoolOp, DisplayMesh, Geom, MeshBoolResult, SketchEntity, SketchRegion, StepAssembly, WeldedMesh};

mod verify;
pub use verify::{STRICT_PREFIX, strict_boolean_mesh, verified_mesh};

#[derive(Clone, Debug)]
pub struct MeshOutput {
    pub mesh: DisplayMesh,
    pub solids: u32,
    pub bad_faces: u32,
    pub repaired_faces: u32,
    pub read_sec: f64,
    pub mesh_sec: f64,
}

#[derive(Clone, Debug)]
pub struct MeshToStepResult {
    pub step_text: String,
    pub faces: u32,
    pub solids: u32,
    pub planes: u32,
    pub cylinders: u32,
    pub volume: f64,
}

/// 所有幾何核心後端實作的統一介面（可在背景執行緒長期持有並快取形體）。
pub trait GeometryKernel: Send {
    fn mesh(&mut self, geom: &Geom) -> Result<MeshOutput, String>;
    fn step_assembly(&mut self, data: &[u8], hash: &str) -> Result<StepAssembly, String>;
    fn mesh_boolean(&mut self, op: BoolOp, groups: &[Vec<([f64; 16], Geom)>]) -> Result<MeshBoolResult, String>;
    fn mesh_repair(&mut self, mesh: &WeldedMesh) -> Result<MeshBoolResult, String>;
    fn mesh_to_step(&mut self, mesh: &WeldedMesh, mode: u32) -> Result<MeshToStepResult, String>;
    /// 帶曲面分區提示的網格轉實體，回傳（結果, 保留為其他曲面的數量）。
    /// 沒有提示能力的核心用預設實作（等同 [`mesh_to_step`](Self::mesh_to_step)）。
    fn mesh_to_step_hinted(&mut self, mesh: &WeldedMesh, mode: u32) -> Result<(MeshToStepResult, u32), String> {
        self.mesh_to_step(mesh, mode).map(|r| (r, 0))
    }
    /// 依特徵辨識結果重建實體並套用矩陣，回傳 STEP 文字（kind 與資料格式見 `d123_rebuild`）。
    fn rebuild_to_step(&mut self, kind: u32, data: &[f64], matrix: &[f64; 16]) -> Result<String, String>;
    fn export_step(&mut self, items: &[([f64; 16], Geom)]) -> Result<Vec<u8>, String>;
    fn export_stl(&mut self, items: &[([f64; 16], Geom)], linear: f64) -> Result<Vec<f32>, String>;
    fn sketch_regions(&mut self, entities: &[SketchEntity]) -> Result<Vec<SketchRegion>, String>;
    fn project_face(&mut self, geom: &Geom, face: u32, matrix: &[f64; 16]) -> Result<Vec<SketchEntity>, String>;
}
