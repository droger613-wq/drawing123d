use super::*;
use crate::direct::OcctManifoldKernel;
use geom::export_item::ExportPaint;
use geom::{FacePaint, PrimKind};

fn item() -> ExportItem {
    let params = [("w", 40.0), ("d", 20.0), ("h", 10.0)].map(|(k, v)| (k.to_owned(), v)).into();
    let look = FacePaint { point: [0.0, 0.0, 10.0], normal: [0.0, 0.0, 1.0], color: "#ff0000".into(), mat: None, place: Default::default() };
    ExportItem {
        name: "牆".into(),
        world: DMat4::from_translation(DVec3::X * 100.0).to_cols_array(),
        geom: Geom::Prim { kind: PrimKind::Box, params },
        color: "#00ff00".into(),
        mat: None,
        custom: None,
        textures: Vec::new(),
        paints: vec![ExportPaint { look, custom: None, textures: Vec::new() }],
    }
}

#[test]
fn a_painted_face_gets_its_own_material() {
    let mut kernel = OcctManifoldKernel::new();
    let soup = Soup::new(&mut kernel, &item(), 0.1).unwrap();
    assert_eq!((soup.tris.len(), soup.cuts.as_slice()), (12 * 9, [(10 * 9, 0)].as_slice()));
    assert!(soup.tris[90..].chunks_exact(3).all(|p| p[2] == 10.0 && p[0] >= 80.0), "頂面排在後面，位置有套用");

    let bytes = static_glb(&mut kernel, &[item()], 0.1).unwrap();
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
    let parts = json["meshes"][0]["primitives"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    let color = |i: usize| &json["materials"][parts[i]["material"].as_u64().unwrap() as usize]["pbrMetallicRoughness"]["baseColorFactor"];
    assert_eq!(color(0), &serde_json::json!([0.0, 1.0, 0.0, 1.0]));
    assert_eq!(color(1), &serde_json::json!([1.0, 0.0, 0.0, 1.0]));
}
