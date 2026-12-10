//! 帶著純 Rust 曲面分區提示轉換。
use crate::direct::{write_step, OcctManifoldKernel};
use crate::mesh_volume;
use cadrum::d123::Shape;
use geom::recognize::curved_candidates;
use geom::stl::fill_small_holes;
use geom::WeldedMesh;
use kernel_api::MeshToStepResult;

fn diagonal(positions: &[f32]) -> f64 {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in positions.chunks_exact(3) {
        for c in 0..3 {
            lo[c] = lo[c].min(f64::from(p[c]));
            hi[c] = hi[c].max(f64::from(p[c]));
        }
    }
    (0..3).map(|c| (hi[c] - lo[c]).max(0.0).powi(2)).sum::<f64>().sqrt()
}

/// 分區提示：每個三角形的曲面編號，以及每張曲面打包好的參數（`meshfit::PACKED_LEN` 個數一組，索引就是編號）。
/// 分區失敗時兩者都是空的，C++ 端會退回完全自己擬合。
pub(crate) fn hints_for(mesh: &WeldedMesh) -> (Vec<i32>, Vec<f64>) {
    let options = meshfit::SegmentOptions::for_diagonal(diagonal(&mesh.positions));
    match meshfit::segment(&mesh.positions, &mesh.indices, &curved_candidates(mesh), &options) {
        Ok(s) => {
            let prims = s.surfaces.iter().flat_map(|f| meshfit::pack_primitive(&f.primitive)).collect();
            (s.labels, prims)
        }
        Err(_) => (Vec::new(), Vec::new()),
    }
}

impl OcctManifoldKernel {
    pub fn mesh_to_step_hinted(&mut self, mesh: &WeldedMesh, mode: u32) -> Result<(MeshToStepResult, u32), String> {
        self.mesh_to_step_hinted_with(mesh, mode, true)
    }

    /// `send_prims` 為假時只送分區編號、不送擬合參數，C++ 端自己擬合（比較用）。
    pub fn mesh_to_step_hinted_with(&mut self, mesh: &WeldedMesh, mode: u32, send_prims: bool) -> Result<(MeshToStepResult, u32), String> {
        let filled = fill_small_holes(mesh).mesh;
        let (hints, mut prims) = if mode >= 2 { hints_for(&filled) } else { (Vec::new(), Vec::new()) };
        if !send_prims {
            prims.clear();
        }
        let (shape, planes, cylinders, others) = Shape::mesh_solid_hinted(&mesh.positions, &mesh.indices, &filled.indices, mode, &hints, &prims)?;
        let volume = mesh_volume(&filled.positions, &filled.indices);
        let bytes = write_step(&shape)?;
        let step_text = String::from_utf8(bytes).map_err(|_| "STEP 文字編碼無效".to_owned())?;
        Ok((
            MeshToStepResult {
                step_text,
                faces: shape.face_count(),
                solids: shape.solid_count(),
                planes,
                cylinders,
                volume,
            },
            others,
        ))
    }
}
