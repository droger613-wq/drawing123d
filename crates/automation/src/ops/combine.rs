//! `boolean`、`pattern`、`align`：布林運算、陣列與對齊。

use super::{require_top, run_checked, AxisName};
use crate::topology;
use crate::{ApiError, Code};
use doc::pattern::{Pattern, PatternDir};
use geom::align::{AlignHandle, AlignMode};
use geom::{encode_mesh_b64, hash_text, BBox, BoolOp, Geom, WeldedMesh};
use kernel_api::GeometryKernel;
use serde::Deserialize;
use session::{Command, Session};
use std::collections::BTreeSet;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirSpec {
    pub dir: [f64; 3],
    pub spacing: f64,
    pub count: u32,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum PatternSpec {
    Rect { dirs: Vec<DirSpec> },
    Circular {
        #[serde(default)]
        point: [f64; 3],
        axis: [f64; 3],
        count: u32,
        angle_deg: Option<f64>,
    },
    Path {
        points: Vec<[f64; 3]>,
        count: u32,
        #[serde(default)]
        spacing: f64,
    },
    Mirror {
        #[serde(default)]
        point: [f64; 3],
        normal: [f64; 3],
    },
}

impl PatternSpec {
    fn to_pattern(&self) -> Result<Pattern, ApiError> {
        Ok(match self {
            Self::Rect { dirs } => {
                if dirs.is_empty() || dirs.len() > 2 {
                    return Err(ApiError::new(Code::Schema, "矩形陣列需要 1 或 2 個方向"));
                }
                Pattern::Rect {
                    dirs: dirs
                        .iter()
                        .map(|d| PatternDir { dir: d.dir, spacing: d.spacing, count: d.count })
                        .collect(),
                }
            }
            Self::Circular { point, axis, count, angle_deg } => Pattern::Circular {
                point: *point,
                axis: *axis,
                count: *count,
                angle_deg: angle_deg.unwrap_or(360.0),
            },
            Self::Path { points, count, spacing } => Pattern::Path {
                points: points.clone(),
                count: *count,
                spacing: *spacing,
            },
            Self::Mirror { point, normal } => Pattern::Mirror { point: *point, normal: *normal },
        })
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlignTo {
    Min,
    Center,
    Max,
}

/// 布林：`ids[0]` 是目標，其餘是工具（`cut` 是目標減掉工具）。有網格時走網格布林。
pub fn boolean<K: GeometryKernel>(session: &mut Session, kernel: &mut K, kind: BoolOp, ids: &[String]) -> Result<String, ApiError> {
    require_top(&session.doc, ids)?;
    if ids.len() < 2 {
        return Err(ApiError::new(Code::Op, "布林運算至少要兩個物件"));
    }
    let (geom, t, color, _mat) = session.doc.make_boolean(kind, ids).map_err(|e| ApiError::new(Code::Op, e))?;
    let geom = if geom.has_mesh() {
        let Geom::Bool { groups, .. } = geom else {
            return Err(ApiError::new(Code::Internal, "布林資料不正確"));
        };
        let wire: Vec<Vec<([f64; 16], Geom)>> = groups
            .into_iter()
            .map(|g| g.into_iter().map(|o| (o.m, o.geom)).collect())
            .collect();
        let res = kernel.mesh_boolean(kind, &wire).map_err(|e| ApiError::new(Code::Kernel, e))?;
        if res.indices.is_empty() {
            return Err(ApiError::new(Code::Kernel, "布林結果是空的"));
        }
        let data = encode_mesh_b64(&WeldedMesh { positions: res.positions, indices: res.indices });
        let hash = hash_text(&data);
        Geom::Mesh { data, hash, name: Some(kind.display_name().into()), uv: None }
    } else {
        let out = kernel.mesh(&geom).map_err(|e| ApiError::new(Code::Kernel, e))?;
        if out.mesh.indices.is_empty() {
            return Err(ApiError::new(Code::Kernel, "布林結果是空的"));
        }
        geom
    };
    session
        .execute(Command::CommitBooleanMesh { op: kind, ids: ids.to_vec(), t, geom, color })
        .map_err(|e| ApiError::new(Code::Op, e))
}

pub fn pattern<K: GeometryKernel>(session: &mut Session, kernel: &mut K, ids: &[String], spec: &PatternSpec) -> Result<String, ApiError> {
    require_top(&session.doc, ids)?;
    let pattern = spec.to_pattern()?;
    run_checked(session, kernel, Command::Pattern { ids: ids.to_vec(), pattern })
}

/// 一個最上層物件的世界外框：它底下所有實體的外框聯集。
fn world_bbox_of<K: GeometryKernel>(session: &Session, kernel: &mut K, id: &str) -> Result<BBox, ApiError> {
    let mut union: Option<BBox> = None;
    for f in session.doc.flatten(true) {
        if f.top_id != id {
            continue;
        }
        let out = kernel.mesh(&f.geom).map_err(|e| ApiError::new(Code::Kernel, e))?;
        let b = topology::world_bbox(&out.mesh, &f.world);
        union = Some(match union {
            None => b,
            Some(u) => BBox {
                min: [u.min[0].min(b.min[0]), u.min[1].min(b.min[1]), u.min[2].min(b.min[2])],
                max: [u.max[0].max(b.max[0]), u.max[1].max(b.max[1]), u.max[2].max(b.max[2])],
            },
        });
    }
    union.ok_or_else(|| ApiError::new(Code::Op, format!("物件 {id} 沒有實體，不能對齊")))
}

pub fn align<K: GeometryKernel>(session: &mut Session, kernel: &mut K, ids: &[String], axis: AxisName, mode: AlignTo) -> Result<String, ApiError> {
    require_top(&session.doc, ids)?;
    let unique: BTreeSet<&String> = ids.iter().collect();
    if unique.len() < 2 {
        return Err(ApiError::new(Code::Schema, "對齊至少要兩個不同的物件"));
    }
    let mut items = Vec::new();
    for id in unique {
        let bbox = world_bbox_of(session, kernel, id)?;
        items.push((id.clone(), bbox));
    }
    let axis = match axis {
        AxisName::X => 0,
        AxisName::Y => 1,
        AxisName::Z => 2,
    };
    let mode = match mode {
        AlignTo::Min => AlignMode::Min,
        AlignTo::Center => AlignMode::Center,
        AlignTo::Max => AlignMode::Max,
    };
    run_checked(session, kernel, Command::Align { items, handle: AlignHandle { axis, mode } })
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

    fn solid_volume(dir: &Path, file: &str) -> Option<f64> {
        let v = query(dir, file);
        v["objects"].as_array()?.iter().find(|o| o["type"] == "solid")?["volume"].as_f64()
    }

    #[test]
    fn 方塊減圓柱_體積約正確() {
        let dir = test_dir("combine-cut");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 20, "d": 20, "h": 10}, "as": "box"}),
            json!({"op": "add_prim", "kind": "cylinder", "params": {"r": 4, "h": 20}, "pos": [0, 0, -5], "as": "cyl"}),
            json!({"op": "boolean", "kind": "cut", "ids": ["$box", "$cyl"]}),
        ];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let vol = solid_volume(&dir, "out.d123").expect("應有實體");
        let expect = 4000.0 - std::f64::consts::PI * 16.0 * 10.0;
        assert!((vol - expect).abs() / expect < 0.01, "體積應約 {expect}，實際 {vol}");
    }

    #[test]
    fn 不相交做_common_失敗且不寫檔() {
        let dir = test_dir("combine-common");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "as": "a"}),
            json!({"op": "add_prim", "kind": "box", "pos": [100, 0, 0], "as": "b"}),
            json!({"op": "boolean", "kind": "common", "ids": ["$a", "$b"]}),
        ];
        let err = run_on(&dir, "p.d123", ops, "out.d123").unwrap_err();
        assert!(matches!(err.code, Code::Kernel | Code::Op), "實際代碼 {:?}", err.code);
        assert!(!dir.join("out.d123").exists());
    }

    #[test]
    fn 布林只給一個物件回傳_op() {
        let dir = test_dir("combine-one");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "as": "a"}),
            json!({"op": "boolean", "kind": "union", "ids": ["$a"]}),
        ];
        let err = run_on(&dir, "p.d123", ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::Op);
    }

    #[test]
    fn 矩形陣列_一個方向_數量_3_產生_2_個複本() {
        let dir = test_dir("combine-rect");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "as": "a"}),
            json!({"op": "pattern", "ids": ["$a"], "pattern": {"type": "rect", "dirs": [{"dir": [1, 0, 0], "spacing": 30, "count": 3}]}}),
        ];
        let v = run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        assert_eq!(v["results"][1]["created"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn 鏡射複本在鏡射側() {
        let dir = test_dir("combine-mirror");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "pos": [10, 0, 0], "as": "a"}),
            json!({"op": "pattern", "ids": ["$a"], "pattern": {"type": "mirror", "point": [0, 0, 0], "normal": [1, 0, 0]}}),
        ];
        let v = run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let created = v["results"][1]["created"][0].as_str().unwrap().to_owned();
        assert_eq!(v["results"][1]["created"].as_array().unwrap().len(), 1);
        let q = query(&dir, "out.d123");
        let obj = q["objects"].as_array().unwrap().iter().find(|o| o["id"] == created.as_str()).unwrap();
        assert!((obj["bbox"]["max"][0].as_f64().unwrap() + 5.0).abs() < 1e-6, "複本應在 x 負側");
    }

    #[test]
    fn 對齊_z_min_後兩者最低點相同() {
        let dir = test_dir("combine-align");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "as": "a"}),
            json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 20}, "pos": [30, 0, 5], "as": "b"}),
            json!({"op": "align", "ids": ["$a", "$b"], "axis": "z", "mode": "min"}),
        ];
        let v = run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let a = v["aliases"]["a"][0].as_str().unwrap().to_owned();
        let b = v["aliases"]["b"][0].as_str().unwrap().to_owned();
        let q = query(&dir, "out.d123");
        let zmin = |id: &str| {
            q["objects"].as_array().unwrap().iter().find(|o| o["id"] == id).unwrap()["bbox"]["min"][2].as_f64().unwrap()
        };
        assert!((zmin(&a) - zmin(&b)).abs() < 1e-6);
    }

    #[test]
    fn 網格與方塊做聯集_結果是網格() {
        let dir = test_dir("combine-mesh");
        // 單位立方體的 12 個三角形（每個三角形 9 個 f32）
        let p = [[0.0f32, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0], [10.0, 0.0, 10.0], [10.0, 10.0, 10.0], [0.0, 10.0, 10.0]];
        let quads = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [2, 3, 7, 6], [1, 2, 6, 5], [0, 4, 7, 3]];
        let mut tris: Vec<f32> = Vec::new();
        for q in quads {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                for i in t {
                    tris.extend_from_slice(&p[i]);
                }
            }
        }
        let welded = geom::stl::weld_mesh(&tris, 1e-6);
        let data = geom::encode_mesh_b64(&welded);
        let hash = geom::hash_text(&data);
        let mut s = session::Session::default();
        s.execute(session::Command::AddMesh { data, hash, name: "網格".into() }).unwrap();
        let mesh_id = s.doc.nodes[0].id().to_owned();
        s.execute(session::Command::AddPrim {
            kind: geom::PrimKind::Box,
            params: geom::PrimKind::Box.default_params(),
            t: geom::Transform { p: [5.0, 5.0, 5.0], ..Default::default() },
        })
        .unwrap();
        let box_id = s.doc.nodes[1].id().to_owned();
        project::save(&s, &dir.join("p.d123")).unwrap();

        let ops = vec![json!({"op": "boolean", "kind": "union", "ids": [mesh_id, box_id]})];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        let node = loaded.session.doc.nodes.first().unwrap();
        match node {
            doc::SceneNode::Solid(sn) => assert!(matches!(sn.geom, geom::Geom::Mesh { .. })),
            _ => panic!("聯集結果應為實體"),
        }
    }
}
