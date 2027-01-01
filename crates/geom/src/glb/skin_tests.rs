use super::*;
use crate::figure::{Skin, Weights};
use crate::glb::{GlbAnimation, GlbChannel, GlbItem, GlbPath, GlbSceneNode, write_glb_figures};
use crate::{WeldedMesh, anim::math::IDENTITY};

const TRIS: [f32; 18] = [0.0, 0.0, 0.0, 100.0, 0.0, 0.0, 100.0, 0.0, 50.0, 0.0, 0.0, 0.0, 100.0, 0.0, 50.0, 0.0, 0.0, 50.0];

fn node(name: &str, parent: Option<usize>, mesh: Option<usize>) -> GlbSceneNode {
    GlbSceneNode { name: name.into(), extras: None, parent, local: IDENTITY, mesh }
}

/// 一片板子：左邊跟著第一根骨頭，右邊各半。
fn plate() -> GlbSkin {
    let mesh = WeldedMesh { positions: vec![0.0, 0.0, 0.0, 100.0, 0.0, 0.0, 100.0, 0.0, 50.0, 0.0, 0.0, 50.0], indices: vec![0, 1, 2, 0, 2, 3] };
    let (one, half) = ([(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)], [(0, 0.5), (1, 0.5), (0, 0.0), (0, 0.0)]);
    let skin = Skin { bones: Vec::new(), weights: Some(Weights::new("h".into(), &[one, half, half, one])) };
    assert!(VertexMap::new(&skin, &mesh, "改過了").is_none());
    let mut lifted = IDENTITY;
    lifted[14] = -1000.0;
    let vertices = VertexMap::new(&skin, &mesh, "h").map(Arc::new);
    GlbSkin { node: 1, joints: vec![2, 3], inverse: vec![IDENTITY, lifted], vertices }
}

struct Read {
    json: Value,
    bin: Vec<u8>,
}

impl Read {
    fn new(glb: &[u8]) -> Self {
        let len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        Self { json: serde_json::from_slice(&glb[20..20 + len]).unwrap(), bin: glb[28 + len..].to_vec() }
    }

    fn bytes(&self, accessor: &Value) -> (&Value, &[u8]) {
        let a = &self.json["accessors"][accessor.as_u64().unwrap() as usize];
        let view = &self.json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let at = view["byteOffset"].as_u64().unwrap_or(0) as usize;
        (a, &self.bin[at..at + view["byteLength"].as_u64().unwrap() as usize])
    }

    fn floats(&self, accessor: &Value) -> Vec<f32> {
        self.bytes(accessor).1.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
    }
}

#[test]
fn a_mesh_follows_its_bones() {
    let item = GlbItem { parts: Vec::new(), tris: &TRIS, name: "板", color: "#808080", mat: None, custom: None, double_sided: false, uv: None, textures: &[] };
    let nodes = [node("人", None, None), node("板", Some(0), Some(0)), node("根", Some(0), None), node("手", Some(2), None)];
    let turn = std::f64::consts::FRAC_1_SQRT_2;
    let channels = vec![GlbChannel { node: 3, path: GlbPath::Rotation, times: vec![0.0, 1.0], values: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, turn, turn] }];
    let show = GlbAnimation { name: "演".into(), channels, extras: Value::Null, compact: true };
    let read = Read::new(&write_glb_figures(&[item], &nodes, &[show], &[plate()], &[0], None).unwrap());
    assert_eq!(read.json["nodes"][1]["skin"], 0);
    assert_eq!(read.json["skins"][0]["joints"], json!([2, 3]));
    // 矩陣換成公尺、Y 朝上
    let binds = read.floats(&read.json["skins"][0]["inverseBindMatrices"]);
    assert_eq!((binds.len(), binds[28 + 1]), (32, -1.0), "{binds:?}");
    let attributes = &read.json["meshes"][0]["primitives"][0]["attributes"];
    let (places, weights) = (read.floats(&attributes["POSITION"]), read.floats(&attributes["WEIGHTS_0"]));
    let (kind, joints) = read.bytes(&attributes["JOINTS_0"]);
    assert_eq!((&kind["componentType"], joints.len()), (&json!(5123), places.len() / 3 * 8));
    for (p, w) in places.chunks_exact(3).zip(weights.chunks_exact(4)) {
        assert_eq!(w, if p[0] > 0.05 { [0.5, 0.5, 0.0, 0.0] } else { [1.0, 0.0, 0.0, 0.0] });
    }
    let (turns, bytes) = read.bytes(&read.json["animations"][0]["samplers"][0]["output"]);
    assert_eq!((&turns["componentType"], &turns["normalized"], bytes.len()), (&json!(5122), &json!(true), 16));
    assert!(read.json["animations"][0].get("extras").is_none());
}

#[test]
fn nothing_changes_without_people() {
    let item = GlbItem { parts: Vec::new(), tris: &TRIS, name: "板", color: "#808080", mat: None, custom: None, double_sided: false, uv: None, textures: &[] };
    let read = Read::new(&write_glb_figures(&[item], &[node("板", None, Some(0))], &[], &[], &[0], None).unwrap());
    assert!(read.json.get("skins").is_none() && read.json["nodes"][0].get("skin").is_none());
    assert!(read.json["meshes"][0]["primitives"][0]["attributes"].get("JOINTS_0").is_none());
}
