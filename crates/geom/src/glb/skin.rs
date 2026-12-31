//! 網格跟著骨頭動：每個頂點的骨頭與比重，以及骨架。

use super::{GlbWriter, push_view, to_gltf_matrix};
use crate::figure::{VertexMap, WHOLE};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// 一個節點的網格跟著哪些骨頭。
#[derive(Clone, Debug)]
pub struct GlbSkin {
    pub node: usize,
    /// 骨頭是第幾個節點；頂點的編號指到這裡。
    pub joints: Vec<usize>,
    /// 每根骨頭：網格的座標換到骨頭的座標（mm、Z 向上，欄優先）。
    pub inverse: Vec<[f64; 16]>,
    /// 每個頂點跟著哪些骨頭；`None` 是整個跟著第一根。
    pub vertices: Option<Arc<VertexMap>>,
}

impl GlbWriter {
    fn vec4(&mut self, bytes: &[u8], component: u32, count: usize) -> usize {
        let view = push_view(&mut self.bin, &mut self.buffer_views, bytes, Some(34962));
        self.accessors.push(json!({ "bufferView": view, "componentType": component, "count": count, "type": "VEC4" }));
        self.accessors.len() - 1
    }

    /// 頂點的骨頭與比重；`positions` 是寫進檔案的頂點（mm、Z 向上）。
    pub(super) fn wear(&mut self, skin: &GlbSkin, positions: &[f32], attributes: &mut Map<String, Value>) {
        let (mut joints, mut weights) = (Vec::new(), Vec::new());
        for p in positions.chunks_exact(3) {
            let to = skin.vertices.as_ref().map_or(WHOLE, |v| v.at(p));
            for (bone, weight) in to {
                // 沒有比重的位置依規定寫 0
                let bone = if weight > 0.0 { bone } else { 0 };
                joints.extend_from_slice(&bone.to_le_bytes());
                weights.extend_from_slice(&weight.to_le_bytes());
            }
        }
        let count = positions.len() / 3;
        attributes.insert("JOINTS_0".into(), json!(self.vec4(&joints, 5123, count)));
        attributes.insert("WEIGHTS_0".into(), json!(self.vec4(&weights, 5126, count)));
    }

    /// `skins` 的一項。
    pub(super) fn skin(&mut self, skin: &GlbSkin) -> Value {
        let inverse: Vec<f32> = skin.inverse.iter().flat_map(|m| to_gltf_matrix(m).map(|v| v as f32)).collect();
        let binds = self.push_f32(&inverse, "MAT4", skin.inverse.len(), false);
        json!({ "joints": skin.joints, "inverseBindMatrices": binds })
    }
}

#[cfg(test)]
#[path = "skin_tests.rs"]
mod tests;
