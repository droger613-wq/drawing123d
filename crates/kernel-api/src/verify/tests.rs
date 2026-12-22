use super::*;
use geom::{
    BBox, DisplayMesh, FaceRange, MeshBoolResult, Operand, PrimKind, SketchEntity, SketchRegion,
    StepAssembly, WeldedMesh, geom_key,
};
use std::collections::{BTreeMap, HashMap};

const IDENTITY: [f64; 16] = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];

/// 依幾何鍵回傳預先指定的（體積、實體數、壞面數、面數）。
#[derive(Default)]
struct FakeKernel(HashMap<String, (f64, u32, u32, usize)>);

impl FakeKernel {
    fn with(mut self, geom: &Geom, volume: f64, solids: u32, bad: u32, faces: usize) -> Self {
        self.0.insert(geom_key(geom), (volume, solids, bad, faces));
        self
    }
}

impl GeometryKernel for FakeKernel {
    fn mesh(&mut self, geom: &Geom) -> Result<MeshOutput, String> {
        let (volume, solids, bad_faces, faces) = *self.0.get(&geom_key(geom)).ok_or("未指定")?;
        Ok(MeshOutput {
            mesh: DisplayMesh {
                positions: Vec::new(),
                normals: Vec::new(),
                uv: Vec::new(),
                indices: Vec::new(),
                faces: vec![FaceRange { start: 0, count: 0 }; faces],
                edges: Vec::new(),
                edge_ranges: Vec::new(),
                volume,
                bbox: BBox::default(),
            },
            solids,
            bad_faces,
            repaired_faces: 0,
            read_sec: 0.0,
            mesh_sec: 0.0,
        })
    }
    fn step_assembly(&mut self, _: &[u8], _: &str) -> Result<StepAssembly, String> {
        unimplemented!()
    }
    fn mesh_boolean(&mut self, _: BoolOp, _: &[Vec<([f64; 16], Geom)>]) -> Result<MeshBoolResult, String> {
        unimplemented!()
    }
    fn mesh_repair(&mut self, _: &WeldedMesh) -> Result<MeshBoolResult, String> {
        unimplemented!()
    }
    fn mesh_to_step(&mut self, _: &WeldedMesh, _: u32) -> Result<crate::MeshToStepResult, String> {
        unimplemented!()
    }
    fn rebuild_to_step(&mut self, _: u32, _: &[f64], _: &[f64; 16]) -> Result<String, String> {
        unimplemented!()
    }
    fn export_step(&mut self, _: &[([f64; 16], Geom)]) -> Result<Vec<u8>, String> {
        unimplemented!()
    }
    fn export_stl(&mut self, _: &[([f64; 16], Geom)], _: f64) -> Result<Vec<f32>, String> {
        unimplemented!()
    }
    fn sketch_regions(&mut self, _: &[SketchEntity]) -> Result<Vec<SketchRegion>, String> {
        unimplemented!()
    }
    fn project_face(&mut self, _: &Geom, _: u32, _: &[f64; 16]) -> Result<Vec<SketchEntity>, String> {
        unimplemented!()
    }
}

fn prim(size: f64) -> Geom {
    Geom::Prim {
        kind: PrimKind::Box,
        params: BTreeMap::from([("w".to_owned(), size)]),
    }
}

fn bool_of(op: BoolOp, groups: &[&[&Geom]]) -> Geom {
    Geom::Bool {
        op,
        groups: groups
            .iter()
            .map(|g| g.iter().map(|&geom| Operand { geom: geom.clone(), m: IDENTITY }).collect())
            .collect(),
    }
}

fn shell_of(base: &Geom) -> Geom {
    Geom::Shell {
        native_ids: false,
        base: Box::new(base.clone()),
        faces: vec![0],
        t: 1.0,
        dir: None,
    }
}

/// 目標 10、工具 4 的布林，結果由參數指定。
fn run(op: BoolOp, volume: f64, solids: u32, bad: u32, faces: usize) -> Result<(), String> {
    let (a, b) = (prim(1.0), prim(2.0));
    let geom = bool_of(op, &[&[&a], &[&b]]);
    let mut kernel = FakeKernel::default()
        .with(&a, 10.0, 1, 0, 6)
        .with(&b, 4.0, 1, 0, 6)
        .with(&geom, volume, solids, bad, faces);
    strict_boolean_mesh(&mut kernel, op, &geom).map(|_| ())
}

#[test]
fn boolean_within_bounds_passes() {
    assert!(run(BoolOp::Union, 12.0, 1, 0, 6).is_ok());
    assert!(run(BoolOp::Cut, 8.0, 1, 0, 6).is_ok());
    assert!(run(BoolOp::Common, 2.0, 1, 0, 6).is_ok());
}

#[test]
fn boolean_outside_bounds_is_rejected() {
    for (op, volume) in [
        (BoolOp::Union, 15.0),
        (BoolOp::Union, 9.0),
        (BoolOp::Cut, 10.1),
        (BoolOp::Common, 4.1),
    ] {
        let err = run(op, volume, 1, 0, 6).unwrap_err();
        assert!(err.starts_with(STRICT_PREFIX), "{err}");
    }
}

#[test]
fn boolean_without_solid_or_with_bad_faces_is_rejected() {
    assert!(run(BoolOp::Cut, 8.0, 0, 0, 6).is_err());
    assert!(run(BoolOp::Cut, 8.0, 1, 1, 6).is_err());
    assert!(run(BoolOp::Cut, 0.0, 1, 0, 6).is_err());
}

#[test]
fn boolean_on_heavy_models_allows_mesh_volume_error() {
    assert!(run(BoolOp::Cut, 10.05, 1, 0, 301).is_ok());
    assert!(run(BoolOp::Cut, 11.0, 1, 0, 301).is_err());
}

#[test]
fn union_of_overlapping_group_is_not_rejected() {
    // 同組兩個完全重疊的 10：整組加總 20，聯集實際是 10
    let (a, b, c) = (prim(1.0), prim(2.0), prim(3.0));
    let geom = bool_of(BoolOp::Union, &[&[&a, &b], &[&c]]);
    let mut kernel = FakeKernel::default()
        .with(&a, 10.0, 1, 0, 6)
        .with(&b, 10.0, 1, 0, 6)
        .with(&c, 1.0, 1, 0, 6)
        .with(&geom, 11.0, 1, 0, 6);
    assert!(strict_boolean_mesh(&mut kernel, BoolOp::Union, &geom).is_ok());
}

fn run_shell(volume: f64, solids: u32, bad: u32, base_bad: u32) -> Result<(), String> {
    let base = prim(1.0);
    let geom = shell_of(&base);
    let mut kernel = FakeKernel::default()
        .with(&base, 10.0, 1, base_bad, 6)
        .with(&geom, volume, solids, bad, 11);
    verified_mesh(&mut kernel, &geom).map(|_| ())
}

#[test]
fn feature_result_must_stay_a_solid() {
    assert!(run_shell(3.0, 1, 0, 0).is_ok());
    assert!(run_shell(3.0, 0, 0, 0).is_err());
    assert!(run_shell(0.0, 1, 0, 0).is_err());
}

#[test]
fn feature_may_keep_but_not_add_bad_faces() {
    assert!(run_shell(3.0, 1, 1, 0).is_err());
    assert!(run_shell(3.0, 1, 2, 2).is_ok());
    assert!(run_shell(3.0, 1, 3, 2).is_err());
}

#[test]
fn non_feature_geometry_is_not_judged() {
    let geom = prim(1.0);
    let mut kernel = FakeKernel::default().with(&geom, 0.0, 0, 0, 0);
    assert!(verified_mesh(&mut kernel, &geom).is_ok());
}
