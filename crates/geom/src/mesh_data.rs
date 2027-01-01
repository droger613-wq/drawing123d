//! 網格與核心回傳資料：焊接／顯示網格、面範圍、STEP 匯入，以及網格 base64 編解碼。

use crate::{b64, Vec2, Vec3};

/// 2D 草圖的封閉區域（由核心剖分後回傳，供畫面填色預覽與點選擠出／旋轉）。
#[derive(Clone, Debug, PartialEq)]
pub struct SketchRegion {
    pub area: f64,
    pub point: Vec2,
    pub tris: Vec<f32>,
}

impl SketchRegion {
    /// 點在區域裡；區域自己的代表點一定算。
    pub fn holds(&self, p: Vec2) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let tri = |t: &[f32]| -> Vec<Vec2> { t.chunks_exact(2).map(|v| [f64::from(v[0]), f64::from(v[1])]).collect() };
        (near(self.point[0], p[0]) && near(self.point[1], p[1]))
            || self.tris.chunks_exact(6).any(|t| crate::import2d::in_face(&[tri(t)], p))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 一個面（或一條邊）在網格裡的範圍，以三角形（或線段）計，不是索引。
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

impl DisplayMesh {
    /// 套用仿射矩陣（欄主序、行列式為正）；面與邊的編號不變。
    pub fn transformed(&self, m: &[f64; 16]) -> Self {
        let col = |c: usize| [m[c * 4], m[c * 4 + 1], m[c * 4 + 2]];
        let cross = |a: Vec3, b: Vec3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let (x, y, z) = (col(0), col(1), col(2));
        // 法線用餘因子矩陣（與反轉置只差正倍率，之後會正規化）
        let cof = [cross(y, z), cross(z, x), cross(x, y)];
        let det: f64 = (0..3).map(|r| x[r] * cof[0][r]).sum();
        let linear = |a: [Vec3; 3], p: &[f32]| -> Vec3 {
            std::array::from_fn(|r| (0..3).map(|c| a[c][r] * f64::from(p[c])).sum())
        };
        let points = |src: &[f32]| -> Vec<f32> {
            src.chunks_exact(3)
                .flat_map(|p| {
                    let q = linear([x, y, z], p);
                    [0, 1, 2].map(|r| (q[r] + m[12 + r]) as f32)
                })
                .collect()
        };
        let normals = self
            .normals
            .chunks_exact(3)
            .flat_map(|n| {
                let q = linear(cof, n);
                let len = q.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-300);
                q.map(|v| (v / len) as f32)
            })
            .collect();
        let positions = points(&self.positions);
        let mut bbox = BBox { min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3] };
        for p in positions.chunks_exact(3) {
            for a in 0..3 {
                bbox.min[a] = bbox.min[a].min(f64::from(p[a]));
                bbox.max[a] = bbox.max[a].max(f64::from(p[a]));
            }
        }
        Self {
            normals,
            bbox: if positions.is_empty() { BBox::default() } else { bbox },
            positions,
            uv: self.uv.clone(),
            indices: self.indices.clone(),
            faces: self.faces.clone(),
            edges: points(&self.edges),
            edge_ranges: self.edge_ranges.clone(),
            volume: self.volume * det,
        }
    }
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
