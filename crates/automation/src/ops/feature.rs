//! 草圖與實體特徵：拉伸、旋轉、倒角、圓角、抽殼、面拉伸。

use super::{require_node, run_checked, solid_mesh_world, Dir, Mode, RevolveAxis};
use crate::selector::{resolve_edge_pick, resolve_face_one, resolve_face_pick, EdgePick, FaceOne, FacePick};
use crate::{ApiError, Code};
use doc::{SceneNode, SketchNode};
use kernel_api::GeometryKernel;
use session::{Command, Session, SketchSweep};
use std::borrow::Cow;

/// 草圖節點（必須是草圖）。
fn sketch_node<'a>(session: &'a Session, id: &str) -> Result<&'a SketchNode, ApiError> {
    match require_node(&session.doc, id)? {
        SceneNode::Sketch(sk) => Ok(sk),
        _ => Err(ApiError::new(Code::Op, format!("物件 {id} 不是草圖"))),
    }
}

/// 選區域：2D 面整個拉伸，`point` 用 [0,0]；沒給 `point` 時由核心找封閉區域。
pub(super) fn resolve_point<K: GeometryKernel>(
    kernel: &mut K,
    sk: &SketchNode,
    point: Option<[f64; 2]>,
) -> Result<[f64; 2], ApiError> {
    if sk.face_contours.is_some() {
        return Ok([0.0, 0.0]);
    }
    if let Some(p) = point {
        return Ok(p);
    }
    let regions = kernel
        .sketch_regions(&sk.region_entities())
        .map_err(|e| ApiError::new(Code::Kernel, e))?;
    match regions.len() {
        0 => Err(ApiError::new(Code::Op, "草圖沒有封閉區域")),
        1 => Ok(regions[0].point),
        n => {
            let list = regions
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    format!(
                        "{}：面積 {}、代表點 ({}, {})",
                        i + 1,
                        crate::topology::round6(r.area),
                        crate::topology::round6(r.point[0]),
                        crate::topology::round6(r.point[1]),
                    )
                })
                .collect::<Vec<_>>()
                .join("；");
            Err(ApiError::new(Code::Ambiguous, format!("草圖有 {n} 個封閉區域：{list}"))
                .with_hint("用 point 指定要用哪一個"))
        }
    }
}

/// 要拉成面的線：指定的線，或沒有封閉區域時的整張草圖（空清單）；`None` 是照常擠出區域。
/// `plain`：沒有給只適用於區域的參數。
pub fn lines_to_extrude<'a, K: GeometryKernel>(
    session: &Session,
    kernel: &mut K,
    sketch: &str,
    lines: Option<&'a [String]>,
    plain: bool,
) -> Result<Option<&'a [String]>, ApiError> {
    if lines.is_some() {
        let only_regions = || ApiError::new(Code::Schema, "擠出線段不能和 point、draft_deg、布林模式一起用");
        return if plain { Ok(lines) } else { Err(only_regions()) };
    }
    let sk = sketch_node(session, sketch)?;
    if !plain || sk.face_contours.is_some() || sk.entities.is_empty() {
        return Ok(None);
    }
    let regions = kernel.sketch_regions(&sk.region_entities()).map_err(|e| ApiError::new(Code::Kernel, e))?;
    Ok(regions.is_empty().then_some(&[][..]))
}

pub fn extrude_lines<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    sketch: &str,
    lines: &[String],
    connected: bool,
    dist: f64,
) -> Result<String, ApiError> {
    run_checked(session, kernel, Command::ExtrudeLines { sketch_id: sketch.to_owned(), lines: lines.to_vec(), connected, dist })
}

pub fn extrude<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    sketch: &str,
    dist: f64,
    draft_deg: f64,
    mode: Mode,
    point: Option<[f64; 2]>,
) -> Result<String, ApiError> {
    let point = {
        let sk = sketch_node(session, sketch)?;
        resolve_point(kernel, sk, point)?
    };
    let mode = mode.to_session();
    let sweep = SketchSweep { sketch_id: sketch, point, dist, draft: draft_deg, mode };
    let through = if sweep.cuts() {
        let regions = kernel
            .sketch_regions(&sketch_node(session, sketch)?.region_entities())
            .map_err(|e| ApiError::new(Code::Kernel, e))?;
        session.solids_cut_through(sweep, &regions, |g| kernel.mesh(g).ok().map(|out| Cow::Owned(out.mesh)))
    } else {
        Vec::new()
    };
    run_checked(
        session,
        kernel,
        Command::ExtrudeSketch { sketch_id: sketch.to_owned(), point, dist, draft: draft_deg, mode, through },
    )
}

pub fn revolve<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    sketch: &str,
    axis: RevolveAxis,
    angle_deg: Option<f64>,
    mode: Mode,
    point: Option<[f64; 2]>,
) -> Result<String, ApiError> {
    let axis = axis.to_axis()?;
    let point = {
        let sk = sketch_node(session, sketch)?;
        resolve_point(kernel, sk, point)?
    };
    run_checked(
        session,
        kernel,
        Command::RevolveSketch {
            sketch_id: sketch.to_owned(),
            point,
            axis,
            angle_deg: angle_deg.unwrap_or(360.0),
            mode: mode.to_session(),
        },
    )
}

pub fn fillet<K: GeometryKernel>(session: &mut Session, kernel: &mut K, id: &str, edges: &EdgePick, r: f64) -> Result<String, ApiError> {
    let (mesh, world) = solid_mesh_world(session, kernel, id)?;
    let edges = resolve_edge_pick(edges, &crate::topology::edges(&mesh, &world), id, "edges", false)?;
    run_checked(session, kernel, Command::Fillet { id: id.to_owned(), edges, r })
}

pub fn chamfer<K: GeometryKernel>(session: &mut Session, kernel: &mut K, id: &str, edges: &EdgePick, d: f64) -> Result<String, ApiError> {
    let (mesh, world) = solid_mesh_world(session, kernel, id)?;
    let edges = resolve_edge_pick(edges, &crate::topology::edges(&mesh, &world), id, "edges", false)?;
    run_checked(session, kernel, Command::Chamfer { id: id.to_owned(), edges, d })
}

pub fn shell<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    faces: &FacePick,
    thickness: f64,
    dir: Dir,
) -> Result<String, ApiError> {
    let (mesh, world) = solid_mesh_world(session, kernel, id)?;
    let faces = resolve_face_pick(faces, &crate::topology::faces(&mesh, &world), id, "faces")?;
    run_checked(
        session,
        kernel,
        Command::Shell { id: id.to_owned(), faces, t: thickness, dir: dir.to_session() },
    )
}

pub fn face_extrude<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    face: &FaceOne,
    dist: f64,
    draft_deg: f64,
    mode: Mode,
) -> Result<String, ApiError> {
    let (mesh, world) = solid_mesh_world(session, kernel, id)?;
    let face = resolve_face_one(face, &crate::topology::faces(&mesh, &world), id, "face")?;
    // 群組內的物件只能建立新實體，不能和群組外的實體做布林
    let top_level = session.doc.get(id).is_some();
    if !top_level && !matches!(mode, Mode::New) {
        return Err(ApiError::new(Code::Op, "群組內的物件做面拉伸只能用 mode=new"));
    }
    run_checked(
        session,
        kernel,
        Command::FaceExtrude { id: id.to_owned(), face, dist, draft: draft_deg, mode: mode.to_session() },
    )
}

#[cfg(test)]
mod tests {
    use crate::args::{QueryArgs, RunArgs};
    use crate::{project, test_dir, Api, ApiResult, Code, Paths};
    use serde_json::{json, Value};
    use std::path::Path;

    fn new_project(dir: &Path) {
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
    }

    fn run_on(dir: &Path, file: &str, ops: Vec<Value>, out: &str) -> ApiResult {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.run(&RunArgs { file: file.into(), ops, out: Some(out.into()), ..Default::default() })
    }

    fn query(dir: &Path, file: &str) -> Value {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.query(&QueryArgs { file: file.into(), faces: true, ..Default::default() }).unwrap()
    }

    /// 第一個實體的體積（沒有實體回 None）。
    fn solid_volume(dir: &Path, file: &str) -> Option<f64> {
        let v = query(dir, file);
        v["objects"].as_array()?.iter().find(|o| o["type"] == "solid")?["volume"].as_f64()
    }

    /// 法向符合的面的編號。
    fn face_with_normal(dir: &Path, file: &str, n: [f64; 3]) -> u64 {
        let v = query(dir, file);
        let faces = v["objects"][0]["faces"].as_array().unwrap();
        let hit = faces
            .iter()
            .find(|f| (0..3).all(|i| (f["normal"][i].as_f64().unwrap() - n[i]).abs() < 1e-6))
            .expect("應有符合法向的面");
        hit["index"].as_u64().unwrap()
    }

    #[test]
    fn add_face_矩形拉伸成實體_體積約_2000() {
        let dir = test_dir("feat-extrude");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_face", "kind": "rect", "params": {"w": 20, "d": 20}, "as": "f"}),
            json!({"op": "extrude", "sketch": "$f", "dist": 5}),
        ];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let vol = solid_volume(&dir, "out.d123").expect("應有實體");
        assert!((vol - 2000.0).abs() < 1e-3, "體積應約 2000，實際 {vol}");
    }

    #[test]
    fn 兩個圓不指定_point_回傳_ambiguous() {
        let dir = test_dir("feat-ambiguous");
        new_project(&dir);
        let entities = json!([
            {"type": "circle", "c": [0, 0], "r": 5},
            {"type": "circle", "c": [30, 0], "r": 5}
        ]);
        let base = vec![json!({"op": "add_sketch", "entities": entities, "as": "s"})];

        let mut ops = base.clone();
        ops.push(json!({"op": "extrude", "sketch": "$s", "dist": 5}));
        let err = run_on(&dir, "p.d123", ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::Ambiguous);

        let mut ops = base;
        ops.push(json!({"op": "extrude", "sketch": "$s", "dist": 5, "point": [0, 0]}));
        run_on(&dir, "p.d123", ops, "out2.d123").unwrap();
        assert!(solid_volume(&dir, "out2.d123").is_some());
    }

    #[test]
    fn 沒有封閉區域的草圖拉伸成面_要布林時回傳_op() {
        let dir = test_dir("feat-open");
        new_project(&dir);
        let run = |extra: serde_json::Value| {
            let mut ext = json!({"op": "extrude", "sketch": "$s", "dist": 5});
            ext.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let line = json!({"op": "add_sketch", "entities": [{"type": "line", "a": [0, 0], "b": [10, 0]}], "as": "s"});
            run_on(&dir, "p.d123", vec![line, ext], "out.d123")
        };
        assert_eq!(run(json!({"mode": "cut"})).unwrap_err().code, Code::Op);
        assert_eq!(run(json!({"lines": ["gone"]})).unwrap_err().code, Code::Op);
        assert_eq!(run(json!({"lines": ["gone"], "draft_deg": 5})).unwrap_err().code, Code::Schema);
        let v = run(json!({})).unwrap();
        assert_eq!(v["results"][1]["created"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn 方塊圓角_成功_半徑過大失敗且不寫檔() {
        let dir = test_dir("feat-fillet");
        new_project(&dir);
        let base = json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "as": "b"});
        let ok = vec![base.clone(), json!({"op": "fillet", "id": "$b", "edges": [0], "r": 2})];
        run_on(&dir, "p.d123", ok, "ok.d123").unwrap();

        let bad = vec![base, json!({"op": "fillet", "id": "$b", "edges": [0], "r": 500})];
        let err = run_on(&dir, "p.d123", bad, "bad.d123").unwrap_err();
        assert!(matches!(err.code, Code::Op | Code::Kernel), "實際代碼 {:?}", err.code);
        assert!(!dir.join("bad.d123").exists());
    }

    #[test]
    fn 圓角的邊編號超出範圍回傳_not_found() {
        let dir = test_dir("feat-edge-range");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "as": "b"}),
            json!({"op": "fillet", "id": "$b", "edges": [99], "r": 2}),
        ];
        let err = run_on(&dir, "p.d123", ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }

    #[test]
    fn 方塊抽殼_頂面_體積變小() {
        let dir = test_dir("feat-shell");
        new_project(&dir);
        run_on(&dir, "p.d123", vec![json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}})], "box.d123")
            .unwrap();
        let before = solid_volume(&dir, "box.d123").unwrap();
        let top = face_with_normal(&dir, "box.d123", [0.0, 0.0, 1.0]);
        let ops = vec![json!({"op": "shell", "id": query(&dir, "box.d123")["objects"][0]["id"], "faces": [top], "thickness": 1})];
        run_on(&dir, "box.d123", ops, "shell.d123").unwrap();
        let after = solid_volume(&dir, "shell.d123").unwrap();
        assert!(after < before, "抽殼後體積應變小：{before} → {after}");
        assert!(after > 0.0);
    }

    #[test]
    fn 抽殼用_top_face_選擇器_與編號同結果() {
        let dir = test_dir("feat-shell-selector");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "as": "b"}),
            json!({"op": "shell", "id": "$b", "faces": "top_face", "thickness": 1}),
        ];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let vol = solid_volume(&dir, "out.d123").unwrap();
        // 10³ − 8×8×9 = 424
        assert!((vol - 424.0).abs() < 5.0, "體積應約 424，實際 {vol}");
    }

    #[test]
    fn 旋轉後_top_face_以世界座標解析() {
        let dir = test_dir("feat-selector-world");
        new_project(&dir);
        // 方塊繞 X 軸轉 90 度：世界頂面是原本的側面，抽殼開口朝上
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 20, "d": 10, "h": 5},
                   "rot_deg": [90, 0, 0], "as": "b"}),
            json!({"op": "shell", "id": "$b", "faces": "top_face", "thickness": 1}),
        ];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let vol = solid_volume(&dir, "out.d123").unwrap();
        assert!(vol > 0.0 && vol < 1000.0, "抽殼後體積應小於 1000，實際 {vol}");
    }

    #[test]
    fn 圓角用_vertical_edges_面拉伸用_top_face() {
        let dir = test_dir("feat-selector-fillet");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 20, "d": 20, "h": 10}, "as": "b"}),
            json!({"op": "fillet", "id": "$b", "edges": "vertical_edges", "r": 2}),
            json!({"op": "face_extrude", "id": "$b", "face": "top_face", "dist": 5}),
        ];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let vol = solid_volume(&dir, "out.d123").unwrap();
        assert!(vol > 4000.0, "面拉伸後體積應大於 4000，實際 {vol}");
    }

    #[test]
    fn 選擇器歧義與零筆與未知名稱() {
        let dir = test_dir("feat-selector-errors");
        new_project(&dir);
        // 正方體 largest_face 六面平局
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "as": "b"}),
            json!({"op": "shell", "id": "$b", "faces": "largest_face", "thickness": 1}),
        ];
        let err = run_on(&dir, "p.d123", ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::Ambiguous);
        assert_eq!(err.field.as_deref(), Some("faces"));
        // 方塊沒有曲面
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "as": "b"}),
            json!({"op": "shell", "id": "$b", "faces": "curved_faces", "thickness": 1}),
        ];
        let err = run_on(&dir, "p.d123", ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        // 未知選擇器名
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "as": "b"}),
            json!({"op": "fillet", "id": "$b", "edges": "top_fce", "r": 1}),
        ];
        let err = run_on(&dir, "p.d123", ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::Schema);
        assert!(!dir.join("out.d123").exists());
    }

    #[test]
    fn edge_tweak_邊編號超界回_not_found_選擇器可用() {
        let dir = test_dir("feat-edge-tweak-selector");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "as": "b"}),
            json!({"op": "edge_tweak", "id": "$b", "edges": [99], "delta": [0, 0, 2]}),
        ];
        let err = run_on(&dir, "p.d123", ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 20, "d": 10, "h": 5}, "as": "b"}),
            json!({"op": "edge_tweak", "id": "$b", "edges": "top_edges", "delta": [0, 0, 1]}),
        ];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
    }

    #[test]
    fn 圓形草圖繞_y_軸旋轉_360_度成功() {
        let dir = test_dir("feat-revolve");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_sketch", "entities": [{"type": "circle", "c": [10, 0], "r": 2}], "as": "s"}),
            json!({"op": "revolve", "sketch": "$s", "axis": "y", "angle_deg": 360}),
        ];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        assert!(solid_volume(&dir, "out.d123").is_some());
    }
}
