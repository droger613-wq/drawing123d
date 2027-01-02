//! 0.25.1 補上的指令列操作：自由曲面、貼齊、智慧縮放、3D 文字、邊微調、材質、標註等。

use crate::args::{InfoArgs, RunArgs};
use crate::{project, test_dir, Api, ApiResult, Code, Paths};
use serde_json::{json, Value};
use std::path::Path;

fn new_project(dir: &Path) {
    project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
}

fn run_on(dir: &Path, ops: Vec<Value>) -> ApiResult {
    let mut api = Api::new(Paths::rooted(dir).unwrap());
    api.run(&RunArgs { file: "p.d123".into(), ops, out: Some("out.d123".into()), force: true, ..Default::default() })
}

fn info_of(dir: &Path) -> Value {
    let mut api = Api::new(Paths::rooted(dir).unwrap());
    api.info(&InfoArgs { file: "out.d123".into() }).unwrap()
}

fn rect(w: f64, h: f64) -> Value {
    let (a, b) = (-w / 2.0, -h / 2.0);
    let (c, d) = (w / 2.0, h / 2.0);
    json!([
        {"type": "line", "a": [a, b], "b": [c, b]},
        {"type": "line", "a": [c, b], "b": [c, d]},
        {"type": "line", "a": [c, d], "b": [a, d]},
        {"type": "line", "a": [a, d], "b": [a, b]}
    ])
}

fn box_op(alias: &str) -> Value {
    json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "as": alias})
}

fn kind_of(info: &Value, idx: usize) -> String {
    info["objects"][idx]["kind"].as_str().unwrap_or_default().to_owned()
}

#[test]
fn 放樣兩張矩形草圖成自由曲面() {
    let dir = test_dir("nurbs-loft");
    new_project(&dir);
    let v = run_on(
        &dir,
        vec![
            json!({"op": "add_sketch", "entities": rect(20.0, 20.0), "as": "a"}),
            json!({"op": "add_sketch", "entities": rect(10.0, 10.0), "pos": [0, 0, 15], "as": "b"}),
            json!({"op": "nurbs", "kind": "loft", "sketch_ids": ["$a", "$b"], "as": "曲面"}),
        ],
    )
    .unwrap();
    assert_eq!(v["results"][2]["created"].as_array().unwrap().len(), 1);
    let info = info_of(&dir);
    assert_eq!(info["counts"]["solid"], 1);
    assert_eq!(info["counts"]["sketch"], 2);
}

#[test]
fn 旋轉成形與掃掠都能建出曲面() {
    let dir = test_dir("nurbs-revolve-sweep");
    new_project(&dir);
    let v = run_on(
        &dir,
        vec![
            // 圓繞草圖 y 軸轉一圈：甜甜圈
            json!({"op": "add_sketch", "entities": [{"type": "circle", "c": [10, 0], "r": 2}], "as": "r"}),
            json!({"op": "nurbs", "kind": "revolve", "sketch_ids": ["$r"], "axis": "y"}),
            // 圓斷面沿一條直線路徑（路徑從斷面平面 z=0 出發往上）
            json!({"op": "add_sketch", "entities": [{"type": "circle", "c": [50, 0], "r": 3}], "pos": [0, 0, 0], "as": "p"}),
            json!({"op": "add_sketch", "entities": [{"type": "line", "a": [50, 0], "b": [50, 25]}], "rot_deg": [90, 0, 0], "as": "q"}),
            json!({"op": "nurbs", "kind": "sweep", "sketch_ids": ["$p", "$q"]}),
        ],
    );
    let v = v.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(v["results"][1]["created"].as_array().unwrap().len(), 1);
    assert_eq!(v["results"][4]["created"].as_array().unwrap().len(), 1);
    assert_eq!(info_of(&dir)["counts"]["solid"], 2);
}

#[test]
fn 掃掠會繞過轉角_開放的線能拉成面() {
    let dir = test_dir("nurbs-corner-pull");
    new_project(&dir);
    let path = json!([{"type": "line", "a": [0, 0], "b": [100, 0]}, {"type": "line", "a": [100, 0], "b": [100, 50]}]);
    run_on(
        &dir,
        vec![
            json!({"op": "add_sketch", "entities": path, "as": "路徑"}),
            // 直立、和路徑起點垂直的斷面
            json!({"op": "add_sketch", "entities": [{"type": "circle", "c": [0, 0], "r": 4}], "rot_deg": [0, 90, 0], "as": "斷面"}),
            json!({"op": "nurbs", "kind": "sweep", "sketch_ids": ["$路徑", "$斷面"], "capped": true}),
            json!({"op": "extrude", "sketch": "$路徑", "dist": 30}),
        ],
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(info_of(&dir)["counts"]["solid"], 2);
}

#[test]
fn 繞轉角掃掠斷面不垂直會回報夾角與提示() {
    let dir = test_dir("nurbs-corner-angle");
    new_project(&dir);
    let rect_path = rect(100.0, 80.0);
    let err = run_on(
        &dir,
        vec![
            json!({"op": "add_sketch", "entities": rect_path, "as": "路徑"}),
            json!({"op": "add_sketch", "entities": [{"type": "circle", "c": [0, 0], "r": 4}], "pos": [0, -40, 0], "rot_deg": [90, 45, 0], "as": "斷面"}),
            json!({"op": "nurbs", "kind": "sweep", "sketch_ids": ["$斷面", "$路徑"]}),
        ],
    )
    .unwrap_err();
    assert!(err.message.contains("45°") && err.hint.is_some(), "{err:?}");
}

#[test]
fn 曲面的草圖數量與種類要正確() {
    let dir = test_dir("nurbs-bad");
    new_project(&dir);
    let e = run_on(
        &dir,
        vec![
            json!({"op": "add_sketch", "entities": rect(10.0, 10.0), "as": "a"}),
            json!({"op": "nurbs", "kind": "loft", "sketch_ids": ["$a"]}),
        ],
    )
    .unwrap_err();
    assert_eq!(e.code, Code::Schema);
    let e = run_on(
        &dir,
        vec![box_op("b"), json!({"op": "nurbs", "kind": "revolve", "sketch_ids": ["$b"]})],
    )
    .unwrap_err();
    assert_eq!(e.code, Code::Op, "實體不是草圖");
}

#[test]
fn 不封口的曲面可以移動控制點_封口的端面不能動() {
    let dir = test_dir("nurbs-points");
    new_project(&dir);
    let setup = |capped: bool| {
        vec![
            json!({"op": "add_sketch", "entities": rect(20.0, 20.0), "as": "a"}),
            json!({"op": "add_sketch", "entities": rect(10.0, 10.0), "pos": [0, 0, 15], "as": "b"}),
            json!({"op": "nurbs", "kind": "loft", "sketch_ids": ["$a", "$b"], "capped": capped, "as": "s"}),
        ]
    };
    let mut ops = setup(false);
    ops.push(json!({"op": "set_nurbs_points", "id": "$s", "points": [{"i": 1, "j": 1, "to": [3, 3, 20]}]}));
    run_on(&dir, ops).unwrap();
    // 超出範圍
    let mut ops = setup(false);
    ops.push(json!({"op": "set_nurbs_points", "id": "$s", "points": [{"i": 99, "j": 0, "to": [0, 0, 0]}]}));
    assert_eq!(run_on(&dir, ops).unwrap_err().code, Code::NotFound);
    // 封口時端面（j 是 0 或最後一排）不可動
    let mut ops = setup(true);
    ops.push(json!({"op": "set_nurbs_points", "id": "$s", "points": [{"i": 1, "j": 0, "to": [0, 0, 0]}]}));
    assert_eq!(run_on(&dir, ops).unwrap_err().code, Code::Op);
}

#[test]
fn 面貼齊把物件底面放到目標面上() {
    let dir = test_dir("snap-face");
    new_project(&dir);
    run_on(
        &dir,
        vec![
            box_op("b"),
            json!({"op": "snap_face", "id": "$b", "from_point": [0, 0, 0], "from_normal": [0, 0, -1],
                   "to_point": [0, 0, 30], "to_normal": [0, 0, 1]}),
        ],
    )
    .unwrap();
    let z = info_of(&dir)["objects"][0]["pos"][2].as_f64().unwrap();
    assert!((z - 30.0).abs() < 1e-6, "底面應落在 z=30，實際 {z}");
    // 零向量法向
    let e = run_on(
        &dir,
        vec![
            box_op("b"),
            json!({"op": "snap_face", "id": "$b", "from_point": [0, 0, 0], "from_normal": [0, 0, 0],
                   "to_point": [0, 0, 30], "to_normal": [0, 0, 1]}),
        ],
    )
    .unwrap_err();
    assert_eq!(e.code, Code::Schema);
}

#[test]
fn 智慧縮放改基本形體的參數() {
    let dir = test_dir("smart-scale");
    new_project(&dir);
    run_on(&dir, vec![box_op("b"), json!({"op": "smart_scale", "id": "$b", "factor": [2, 1, 1]})]).unwrap();
    assert_eq!(kind_of(&info_of(&dir), 0), "prim:box", "基本形體縮放後仍是基本形體");
    let e = run_on(&dir, vec![box_op("b"), json!({"op": "smart_scale", "id": "$b", "factor": 0})]).unwrap_err();
    assert_eq!(e.code, Code::Schema);
}

#[test]
fn 文字拉伸成實體_也能對主體做差集() {
    let dir = test_dir("text-extrude");
    new_project(&dir);
    let v = run_on(&dir, vec![json!({"op": "text_extrude", "text": "A1", "dist": 2, "size": 10})]).unwrap();
    assert_eq!(v["results"][0]["created"].as_array().unwrap().len(), 1);
    // 在方塊頂面刻字（差集）：結果仍是一個實體
    run_on(
        &dir,
        vec![
            box_op("b"),
            json!({"op": "text_extrude", "text": "A", "dist": -1, "size": 6, "pos": [0, 0, 10], "host": "$b", "mode": "cut"}),
        ],
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(info_of(&dir)["counts"]["solid"], 1);
    let e = run_on(&dir, vec![json!({"op": "text_extrude", "text": "  ", "dist": 2})]).unwrap_err();
    assert_eq!(e.code, Code::Schema);
}

#[test]
fn 邊微調與面轉草圖() {
    let dir = test_dir("edge-tweak");
    new_project(&dir);
    run_on(&dir, vec![box_op("b"), json!({"op": "edge_tweak", "id": "$b", "edges": [0], "delta": [0, 0, 2]})])
        .unwrap_or_else(|e| panic!("{e:?}"));
    let e = run_on(&dir, vec![box_op("b"), json!({"op": "edge_tweak", "id": "$b", "delta": [0, 0, 2]})]).unwrap_err();
    assert_eq!(e.code, Code::Schema);
    // 一般草圖不是 2D 面，轉換要失敗；2D 面則成功
    let e = run_on(
        &dir,
        vec![json!({"op": "add_sketch", "entities": rect(5.0, 5.0), "as": "s"}), json!({"op": "face_to_sketch", "id": "$s"})],
    )
    .unwrap_err();
    assert_eq!(e.code, Code::Op);
    // 匯入 SVG 得到 2D 面，轉成草圖後就能編輯圖元
    std::fs::write(
        dir.join("shape.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20"><rect x="2" y="2" width="10" height="10"/></svg>"#,
    )
    .unwrap();
    run_on(&dir, vec![json!({"op": "import", "path": "shape.svg"}), json!({"op": "face_to_sketch", "id": "$last"})])
        .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn 材質_顯示全部_取代圖元() {
    let dir = test_dir("material-show");
    new_project(&dir);
    let preset = geom::material::MATERIAL_CATEGORIES[1].items[0].id;
    run_on(
        &dir,
        vec![
            box_op("b"),
            json!({"op": "set_material", "ids": ["$b"], "preset": preset, "color": "#336699"}),
            json!({"op": "set_hidden", "ids": ["$b"], "hidden": true}),
            json!({"op": "show_all"}),
        ],
    )
    .unwrap();
    assert_eq!(info_of(&dir)["objects"][0]["hidden"], false);
    let e = run_on(&dir, vec![box_op("b"), json!({"op": "set_material", "ids": ["$b"], "preset": "nope"})]).unwrap_err();
    assert_eq!(e.code, Code::Schema);
    run_on(
        &dir,
        vec![
            json!({"op": "add_sketch", "entities": rect(5.0, 5.0), "as": "s"}),
            json!({"op": "set_sketch_entities", "id": "$s", "entities": [{"type": "circle", "c": [0, 0], "r": 4}]}),
        ],
    )
    .unwrap();
    assert_eq!(info_of(&dir)["objects"][0]["entities"][0]["type"], "circle");
}

#[test]
fn 爆炸對象設定百分比() {
    let dir = test_dir("explode-objects");
    new_project(&dir);
    run_on(
        &dir,
        vec![
            box_op("a"),
            json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "pos": [30, 0, 0], "as": "b"}),
            json!({"op": "set_explode_objects", "ids": ["$a", "$b"], "percent": 50}),
        ],
    )
    .unwrap();
    assert_eq!(info_of(&dir)["explode_percent"], 50.0);
    let e = run_on(&dir, vec![box_op("a"), json!({"op": "set_explode_objects", "ids": ["$a"], "percent": 150})]).unwrap_err();
    assert_eq!(e.code, Code::Schema);
}

#[test]
fn 標註新增_別名刪除_清除() {
    let dir = test_dir("annotations");
    new_project(&dir);
    let v = run_on(
        &dir,
        vec![
            json!({"op": "add_annotation", "annotation": {"kind": "dim", "a": [0, 0, 0], "b": [20, 0, 0], "offset": 5}, "as": "d"}),
            json!({"op": "add_annotation", "annotation": {"kind": "note", "p": [0, 0, 0], "offset": [0, 0, 10], "text": "備註"}}),
        ],
    )
    .unwrap();
    assert_eq!(v["results"][0]["created"].as_array().unwrap().len(), 1, "標註 id 要進 created");
    assert_eq!(info_of(&dir)["annotations"].as_array().unwrap().len(), 2);
    run_on(
        &dir,
        vec![
            json!({"op": "add_annotation", "annotation": {"kind": "dim", "a": [0, 0, 0], "b": [20, 0, 0]}, "as": "d"}),
            json!({"op": "remove_annotation", "id": "$d"}),
        ],
    )
    .unwrap();
    assert_eq!(info_of(&dir)["annotations"].as_array().unwrap().len(), 0);
    run_on(
        &dir,
        vec![
            json!({"op": "add_annotation", "annotation": {"kind": "dim", "a": [0, 0, 0], "b": [20, 0, 0]}}),
            json!({"op": "clear_annotations"}),
        ],
    )
    .unwrap();
    assert_eq!(run_on(&dir, vec![json!({"op": "clear_annotations"})]).unwrap_err().code, Code::Op);
    assert_eq!(
        run_on(&dir, vec![json!({"op": "remove_annotation", "id": "nope"})]).unwrap_err().code,
        Code::NotFound
    );
}

#[test]
fn 尺寸改參考與過度約束改用新的() {
    let dir = test_dir("constraint-ref");
    new_project(&dir);
    let base = || {
        vec![
            json!({"op": "add_sketch", "entities": [
                {"type": "line", "a": [0, 0], "b": [10, 0]},
                {"type": "circle", "c": [20, 0], "r": 3}
            ], "as": "s"}),
            json!({"op": "add_constraint", "sketch_id": "$s", "constraint": {"type": "radius", "circle": "e_2", "value": 4}, "as": "r"}),
        ]
    };
    let mut ops = base();
    ops.push(json!({"op": "set_constraint_reference", "sketch_id": "$s", "constraint_id": "$r", "reference": true}));
    run_on(&dir, ops).unwrap();
    // 同一個圓再加一條半徑：過度約束，直接加會失敗，改用新的就停用舊的
    let mut ops = base();
    ops.push(json!({"op": "add_constraint", "sketch_id": "$s", "constraint": {"type": "radius", "circle": "e_2", "value": 6}}));
    assert!(run_on(&dir, ops).is_err());
    let mut ops = base();
    ops.push(json!({"op": "add_constraint_replacing", "sketch_id": "$s",
                    "constraint": {"type": "radius", "circle": "e_2", "value": 6}, "disable_ids": ["$r"]}));
    run_on(&dir, ops).unwrap_or_else(|e| panic!("{e:?}"));
    let r = info_of(&dir)["objects"][0]["entities"][1]["r"].as_f64().unwrap();
    assert!((r - 6.0).abs() < 1e-6, "新半徑要生效，實際 {r}");
}
