//! glTF `animations`：軌道換成公尺、Y 向上寫出。

use super::{GlbAnimation, GlbChannel, GlbPath, GlbWriter, push_view, to_gltf_rotation, to_gltf_scale, to_gltf_translation};
use serde_json::{Map, Value, json};

/// 一條軌道的數值。
fn values(c: &GlbChannel) -> Vec<f32> {
    let one = |k: &[f64]| match c.path {
        GlbPath::Translation => to_gltf_translation([k[0], k[1], k[2]]).to_vec(),
        GlbPath::Rotation => to_gltf_rotation([k[0], k[1], k[2], k[3]]).to_vec(),
        GlbPath::Scale => to_gltf_scale([k[0], k[1], k[2]]).to_vec(),
    };
    c.values.chunks_exact(c.path.width()).flat_map(one).map(|v| v as f32).collect()
}

impl GlbWriter {
    /// 四元數寫成 16 位元整數，比浮點省一半。
    fn short_turns(&mut self, data: &[f32]) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()).collect();
        let view = push_view(&mut self.bin, &mut self.buffer_views, &bytes, None);
        self.accessors.push(json!({
            "bufferView": view, "componentType": 5122, "normalized": true, "count": data.len() / 4, "type": "VEC4",
        }));
        self.accessors.len() - 1
    }

    /// 沒有可寫的軌道時是 `None`。
    pub(super) fn animation(&mut self, a: &GlbAnimation, nodes: usize) -> Option<Value> {
        let mut samplers: Vec<Value> = Vec::new();
        let mut channels: Vec<Value> = Vec::new();
        for c in &a.channels {
            let width = c.path.width();
            if c.times.is_empty() || c.values.len() != c.times.len() * width || c.node >= nodes {
                continue;
            }
            let times: Vec<f32> = c.times.iter().map(|t| *t as f32).collect();
            let values = values(c);
            let input = self.push_f32(&times, "SCALAR", times.len(), true);
            let output = match c.path {
                GlbPath::Rotation if a.compact => self.short_turns(&values),
                GlbPath::Rotation => self.push_f32(&values, "VEC4", times.len(), false),
                _ => self.push_f32(&values, "VEC3", times.len(), false),
            };
            samplers.push(json!({ "input": input, "output": output, "interpolation": "LINEAR" }));
            channels.push(json!({
                "sampler": samplers.len() - 1,
                "target": { "node": c.node, "path": c.path.name() },
            }));
        }
        if channels.is_empty() {
            return None;
        }
        let mut out = Map::new();
        out.insert("name".into(), json!(a.name));
        out.insert("samplers".into(), samplers.into());
        out.insert("channels".into(), channels.into());
        if !a.extras.is_null() {
            out.insert("extras".into(), a.extras.clone());
        }
        Some(out.into())
    }
}
