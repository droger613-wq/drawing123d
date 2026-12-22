//! `mesh_section` 與偏差查詢。

use crate::args::{InfoArgs, QueryArgs, RunArgs};
use crate::{project, test_dir, Api, ApiResult, Paths};
use serde_json::{json, Value};
use std::path::Path;

fn run_on(dir: &Path, ops: Vec<Value>) -> ApiResult {
    project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mesh-samples/box_hole_40x40x10_d10.stl");
    std::fs::copy(sample, dir.join("part.stl")).unwrap();
    let mut api = Api::new(Paths::rooted(dir).unwrap());
    api.run(&RunArgs { file: "p.d123".into(), ops, out: Some("out.d123".into()), force: true, ..Default::default() })
}

fn info_of(dir: &Path) -> Value {
    let mut api = Api::new(Paths::rooted(dir).unwrap());
    api.info(&InfoArgs { file: "out.d123".into() }).unwrap()
}

fn import(alias: &str) -> Value {
    json!({"op": "import", "path": "part.stl", "as": alias})
}

#[test]
fn a_section_becomes_a_sketch_that_can_be_extruded() {
    let dir = test_dir("mesh-section-extrude");
    run_on(
        &dir,
        vec![
            import("m"),
            json!({"op": "mesh_section", "id": "$m", "spline": true, "as": "s"}),
            // 方板帶孔有兩個封閉區，指定擠出孔外面那一塊
            json!({"op": "extrude", "sketch": "$s", "point": [-15, 0], "dist": 10, "mode": "new"}),
        ],
    )
    .unwrap();
    let info = info_of(&dir);
    assert_eq!(info["counts"]["sketch"], 1);
    assert_eq!(info["counts"]["solid"], 2, "原網格保留，另外多一個擠出的實體");
}

#[test]
fn automatic_constraints_come_with_the_section_or_afterwards() {
    let dir = test_dir("mesh-section-constrain");
    let v = run_on(
        &dir,
        vec![
            import("m"),
            json!({"op": "mesh_section", "id": "$m", "constrain": true, "as": "s"}),
            json!({"op": "mesh_section", "id": "$m", "as": "t"}),
            json!({"op": "auto_constrain", "sketch_id": "$t"}),
        ],
    )
    .unwrap();
    // 方板四角重合、兩水平兩垂直
    assert!(v["results"][1]["message"].as_str().unwrap().contains("自動約束 8 條"), "{v}");
    assert!(v["results"][3]["message"].as_str().unwrap().contains("8 條約束"), "{v}");
    let again = json!({"op": "auto_constrain", "sketch_id": "$s"});
    let ops = vec![import("m"), json!({"op": "mesh_section", "id": "$m", "constrain": true, "as": "s"}), again];
    assert!(run_on(&dir, ops).is_err(), "沒有新的約束可加");
}

#[test]
fn several_sections_can_be_lofted_at_any_angle() {
    let dir = test_dir("mesh-section-loft");
    let v = run_on(
        &dir,
        vec![
            json!({"op": "add_prim", "kind": "cylinder", "as": "c"}),
            json!({"op": "mesh_section", "id": "$c", "normal": [0, 0.1, 1], "at": -2, "to": 2, "count": 3}),
        ],
    )
    .unwrap();
    assert_eq!(v["results"][1]["created"].as_array().unwrap().len(), 3, "{v}");
}

#[test]
fn bad_section_arguments_are_rejected() {
    for bad in [
        json!({"plane": "ab"}),
        json!({"plane": "xy", "normal": [0, 0, 1]}),
        json!({"normal": [0, 0, 0]}),
        json!({"tolerance": 0}),
        json!({"count": 0}),
        json!({"to": 3}),
        json!({"at": 500}),
    ] {
        let dir = test_dir("mesh-section-bad");
        let mut op = json!({"op": "mesh_section", "id": "$m"});
        op.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert!(run_on(&dir, vec![import("m"), op]).is_err(), "{bad}");
    }
}

#[test]
fn deviation_of_identical_meshes_is_zero() {
    let dir = test_dir("mesh-deviation");
    let v = run_on(&dir, vec![import("a"), import("b")]).unwrap();
    let id = |i: usize| v["results"][i]["created"][0].as_str().unwrap().to_owned();
    let mut api = Api::new(Paths::rooted(&dir).unwrap());
    let query = |api: &mut Api, ids: Vec<String>| {
        api.query(&QueryArgs { file: "out.d123".into(), ids, deviation: Some(id(0)), ..Default::default() })
    };
    let d = query(&mut api, vec![id(1)]).unwrap()["deviation"].clone();
    assert_eq!(d["within_percent"].as_f64(), Some(100.0), "{d}");
    assert!(d["max"].as_f64().unwrap() < 1e-3 && d["missing_max"].as_f64().unwrap() < 1e-3, "{d}");
    assert!(query(&mut api, Vec::new()).is_err(), "要指定比對的實體");
    assert!(query(&mut api, vec![id(0)]).is_err(), "不能和自己比");
}
