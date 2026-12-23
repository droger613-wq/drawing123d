//! 網格與核心回傳資料：焊接／顯示網格、面範圍、STEP 匯入，以及網格 base64 編解碼。

use crate::{b64, Vec2, Vec3};

/// 2D 草圖的封閉區域（由核心剖分後回傳，供畫面填色預覽與點選擠出／旋轉）。
#[derive(Clone, Debug, PartialEq)]
pub struct SketchRegion {
    pub area: f64,
    pub point: Vec2,
    pub tris: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceRange {
    pub start: u32,
    pub count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BBox {
    pub min: Vec3,
    pub max: Vec3,
}

impl Default for BBox {
    fn default() -> Self {
        Self {
            min: [0.0; 3],
            max: [0.0; 3],
        }
    }
}

#[derive(Clone, Debug)]
pub struct WeldedMesh {
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct DisplayMesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    /// 每頂點 UV（0.3 階段 C，GLB 匯入網格保留）；無 UV 時為空，
    /// 渲染改走 triplanar。長度為頂點數×2（positions/3×2）。
    pub uv: Vec<f32>,
    pub indices: Vec<u32>,
    pub faces: Vec<FaceRange>,
    pub edges: Vec<f32>,
    pub edge_ranges: Vec<FaceRange>,
    pub volume: f64,
    pub bbox: BBox,
}

#[derive(Clone, Debug)]
pub struct StepAssemblyInstance {
    pub proto_id: u32,
    pub matrix: [f64; 16],
    pub color: Option<String>,
    /// 預留：STEP 階層／名稱讀取鏈尚未擴充（見 V0.19 規劃 2.4 備案），目前一律為 `None`。
    pub name: Option<String>,
    /// 預留：父實例在 `StepAssembly::instances` 中的索引，目前一律為 `None`。
    pub parent: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct StepAssembly {
    pub proto_count: u32,
    pub instances: Vec<StepAssemblyInstance>,
}

/// 已由核心解析、待寫入文件的一個 STEP 零件。
#[derive(Clone, Debug)]
pub struct StepImport {
    pub name: String,
    pub data: String,
    pub hash: String,
    /// 零件顏色；有值時覆蓋 STEP 內各實例的顏色。
    pub color: Option<String>,
    pub asm: StepAssembly,
}

#[derive(Clone, Debug)]
pub struct MeshBoolResult {
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
    pub volume: f64,
}

pub fn encode_mesh_b64(m: &WeldedMesh) -> String {
    let nv = (m.positions.len() / 3) as u32;
    let nt = (m.indices.len() / 3) as u32;
    let mut bytes = Vec::with_capacity(8 + (m.positions.len() + m.indices.len()) * 4);
    bytes.extend_from_slice(&nv.to_le_bytes());
    bytes.extend_from_slice(&nt.to_le_bytes());
    for &v in &m.positions {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    for &i in &m.indices {
        bytes.extend_from_slice(&i.to_le_bytes());
    }
    b64::encode(&bytes)
}

pub fn decode_mesh_b64(data: &str) -> Result<WeldedMesh, String> {
    let bytes = b64::decode(data)?;
    if bytes.len() < 8 {
        return Err("網格資料長度不足".into());
    }
    let nv = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
    let nt = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let need = 8 + nv * 12 + nt * 12;
    if bytes.len() < need {
        return Err("網格資料截斷".into());
    }
    let mut positions = Vec::with_capacity(nv * 3);
    let mut off = 8;
    for _ in 0..(nv * 3) {
        positions.push(f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()));
        off += 4;
    }
    let mut indices = Vec::with_capacity(nt * 3);
    for _ in 0..(nt * 3) {
        indices.push(u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()));
        off += 4;
    }
    Ok(WeldedMesh { positions, indices })
}
