use crate::args::{QueryArgs, RunArgs};
use crate::{Api, Code, Paths, project, test_dir};
use serde_json::{Value, json};

fn run(api: &mut Api, ops: Value) -> crate::ApiResult {
    api.run(&RunArgs { file: "a.d123".into(), ops: serde_json::from_value(ops).unwrap(), in_place: true, ..Default::default() })
}

fn regions(api: &mut Api) -> Vec<(f64, [f64; 2])> {
    let q = api.query(&QueryArgs { file: "a.d123".into(), ..Default::default() }).unwrap();
    let all = q.to_string();
    let list = q["objects"].as_array().unwrap_or_else(|| panic!("{all}"));
    let sk = list.iter().find(|o| o["type"] == "sketch").unwrap_or_else(|| panic!("{all}"));
    let mut out: Vec<_> = sk["regions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["area"].as_f64().unwrap(), serde_json::from_value(r["point"].clone()).unwrap()))
        .collect();
    out.sort_by(|a: &(f64, [f64; 2]), b| a.0.total_cmp(&b.0));
    out
}

/// 箱子頂面用一條線分成兩塊，推高其中一塊，再把箱子加寬。
#[test]
fn divide_push_and_resize() {
    let dir = test_dir("divide_face");
    project::save(&session::Session::default(), &dir.join("a.d123")).unwrap();
    let mut api = Api::new(Paths::rooted(&dir).unwrap());
    run(&mut api, json!([
        {"op": "add_prim", "kind": "box", "params": {"w": 40, "d": 20, "h": 10}, "pos": [0, 0, 0], "as": "箱"},
        {"op": "divide_face", "id": "$箱", "face": "top_face", "lines": [[[-10, -50, 10], [-10, 50, 10]]], "as": "分割"},
    ]))
    .unwrap();
    let r = regions(&mut api);
    assert_eq!(r.iter().map(|x| x.0.round()).collect::<Vec<_>>(), [200.0, 600.0], "{r:?}");

    // 線沒有碰到兩邊
    let err = run(&mut api, json!([{"op": "divide_face", "id": "沒有", "face": 0, "lines": []}])).unwrap_err();
    assert!(matches!(err.code, Code::NotFound | Code::Op), "{err:?}");

    let info = api.info(&crate::args::InfoArgs { file: "a.d123".into() }).unwrap();
    let find = |kind: &str| info["objects"].as_array().unwrap().iter().find(|o| o["type"] == kind).unwrap()["id"].as_str().unwrap().to_owned();
    let (solid, sketch) = (find("solid"), find("sketch"));
    run(&mut api, json!([
        {"op": "fill_region", "id": sketch, "point": r[0].1, "color": "#c0603a"},
        {"op": "translate", "ids": [solid], "delta": [0, 0, 5]},
        {"op": "extrude", "sketch": sketch, "point": r[0].1, "dist": 6, "mode": "union"},
    ]))
    .unwrap();
    // 推高的那一塊已經是別的面，草圖剩下原本平面上的部分
    let r = regions(&mut api);
    assert_eq!(r.iter().map(|x| x.0.round()).collect::<Vec<_>>(), [600.0], "{r:?}");
}
