//! L0 基礎幾何型別、雜湊鍵與純資料結構（相容 V16 .d123 檔案格式）。
pub mod align;
pub mod anim;
pub mod app_dirs;
pub mod b64;
pub mod build;
pub mod dx123;
pub mod face_paint;
pub mod face_prim;
pub mod glb;
pub mod guide;
pub mod figure;
pub mod guide_sound;
pub mod import2d;
pub mod interact;
pub mod material;
pub mod mp4;
pub mod material_lib;
pub mod material_preview;
pub mod mesh3mf;
pub mod mesh_ops;
pub mod mesh_prep;
pub mod msg;
pub mod reach;
pub mod recognize;
pub mod reorient;
pub mod resize;
pub mod sketch;
pub mod sketch_auto;
pub mod sketch_constraints;
pub mod sketch_diagnosis;
pub mod skp;
pub mod sheet;
pub mod view2d;
pub mod bevy_project;
pub mod viewer_html;
pub mod viewer_scenes;
pub use sketch_constraints::{DimAxis, EndPoint, PointRef, SketchConstraint, SolveResult};
pub mod stl;
pub mod text;
pub mod texture;
pub mod units;
pub use units::LengthUnit;
pub mod nurbs;
pub mod nurbs_step;
pub mod physics;

// 型別依主題分檔，對外名稱維持在 crate 根（`geom::Geom` 等不變）。
pub mod export_item;
mod geom_def;
mod hash;
mod keys;
mod material_def;
mod mesh_data;
mod prim;
mod sketch_entity;

pub use face_paint::{FacePaint, TexturePlace};
pub use export_item::{ExportFace, ExportItem, export_pairs, referenced_textures};
pub use geom_def::{Axis3D, Geom, Operand, ProfileRef};
pub use hash::{hash_bytes, hash_text};
pub use keys::{geom_key, sketch_entities_sig};
pub use material_def::{
    AlphaMode, CustomMaterial, MaterialSpec, MaterialTextures, StoredTexture, TextureRef,
    TextureTransform, rgb_to_hex,
};
pub use mesh_data::{
    BBox, DisplayMesh, FaceRange, MeshBoolResult, SketchRegion, StepAssembly, StepAssemblyInstance,
    StepImport, WeldedMesh, decode_mesh_b64, encode_mesh_b64,
};
pub use prim::{BoolOp, PrimKind, Quat, Transform, Vec2, Vec3};
pub use sketch_entity::SketchEntity;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_b64_and_key_roundtrip() {
        let m = WeldedMesh {
            positions: vec![
                0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0,
            ],
            indices: vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3],
        };
        let b64 = encode_mesh_b64(&m);
        let back = decode_mesh_b64(&b64).unwrap();
        assert_eq!(back.positions, m.positions);
        assert_eq!(back.indices, m.indices);

        let g = Geom::Imported {
            format: "step".into(),
            data: String::new(),
            hash: "abc".into(),
            name: None,
            part: Some(2),
        };
        assert_eq!(geom_key(&g), "step(abc#p2)");
    }

    #[test]
    fn prim_param_validation_and_fields() {
        assert_eq!(PrimKind::Box.param_fields().len(), 3);
        let mut p = PrimKind::Box.default_params();
        assert!(PrimKind::Box.validate_params(&p).is_ok());
        p.insert("w".into(), 0.0);
        assert!(PrimKind::Box.validate_params(&p).is_err());

        let mut torus = PrimKind::Torus.default_params();
        assert!(PrimKind::Torus.validate_params(&torus).is_ok());
        torus.insert("r".into(), 12.0);
        assert!(PrimKind::Torus.validate_params(&torus).is_err());
    }

    #[test]
    fn nurbs_geom_key_and_hash() {
        let s = nurbs::NurbsSurfaceData {
            split: false,
            degree_u: 1,
            degree_v: 1,
            knots_u: vec![0.0, 0.0, 1.0, 1.0],
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            count_u: 2,
            count_v: 2,
            points: vec![
                [0.0, 0.0, 0.0],
                [0.0, 20.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 20.0, 0.0],
            ],
            weights: vec![1.0; 4],
        };
        let a = Geom::nurbs(s.clone(), false);
        assert_eq!(geom_key(&a), geom_key(&Geom::nurbs(s.clone(), false)));
        let mut moved = s.clone();
        moved.set_point(1, 1, [10.0, 21.0, 0.0]);
        assert_ne!(geom_key(&a), geom_key(&Geom::nurbs(moved, false)));
        assert_ne!(geom_key(&a), geom_key(&Geom::nurbs(s, true)));
        let json = serde_json::to_string(&a).unwrap();
        assert!(json.contains("\"type\":\"nurbs\""));
        let back: Geom = serde_json::from_str(&json).unwrap();
        assert_eq!(back, a);
    }
}
