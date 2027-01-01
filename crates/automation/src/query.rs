//! `query`：每個實體的尺寸、體積、面與邊（量測值），草圖的選區域。
//! 面與邊的數值來自 `topology`（P2-04），網格來自幾何核心的 `mesh`。

use crate::args::QueryArgs;
use crate::project;
use crate::selector::{resolve_edges, resolve_faces, Selector, SelectorKind};
use crate::topology::{self, round6};
use crate::{Api, ApiError, ApiResult, Code};
use doc::{Doc, FlatSketch, FlatSolid, HoleFeature, SceneNode, SharedHoleFeature};
use kernel_api::GeometryKernel;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const DEFAULT_LIMIT: usize = 100;

impl Api {
    pub fn query(&mut self, a: &QueryArgs) -> ApiResult {
        let limit = a.limit.unwrap_or(DEFAULT_LIMIT);
        if limit == 0 {
            return Err(ApiError::new(Code::Usage, "limit 必須大於 0"));
        }
        // 語意選擇器先解析與驗名（未知名稱整體報錯；單一物件選不到
        // 則記在該物件的 selection_error，其他物件照常回傳）
        let select = match &a.select {
            None => None,
            Some(v) => {
                let sel: Selector = serde_json::from_value(v.clone()).map_err(|e| {
                    ApiError::new(Code::Schema, format!("select 格式錯誤：{e}"))
                        .with_hint("寫法：\"top_face\" 或 {\"select\":\"faces_by_normal\",\"normal\":[0,0,1]}")
                        .with_field("select")
                })?;
                sel.kind("select")?;
                Some(sel)
            }
        };
        if a.anim || a.clip.is_some() || a.t.is_some() {
            return self.query_anim(a);
        }
        let loaded = project::load(&self.paths, &a.file)?;
        let doc = &loaded.session.doc;
        if let Some(reference) = &a.deviation {
            let out = crate::deviation::query(&mut self.kernel, doc, reference, &a.ids, a.tolerance)?;
            return Ok(json!({ "file": loaded.path.display().to_string(), "deviation": out }));
        }

        // 沒指定 id 就查全部最上層物件；指定的 id 要存在（任何深度都找）
        let mut wanted: HashSet<String> = HashSet::new();
        if a.ids.is_empty() {
            for n in &doc.nodes {
                collect_leaf_ids(n, &mut wanted);
            }
        } else {
            for id in &a.ids {
                let n = doc.find(id).ok_or_else(|| {
                    ApiError::new(Code::NotFound, format!("找不到物件：{id}"))
                        .with_hint("先用 info 查目前的 id")
                })?;
                collect_leaf_ids(n, &mut wanted);
            }
        }

        let sources = source_map(doc);
        let mut objects = Vec::new();
        for flat in doc.flatten(true) {
            if wanted.contains(flat.id) {
                objects.push(solid_entry(&mut self.kernel, &flat, a, limit, sources.get(flat.id), select.as_ref()));
            }
        }
        for flat in doc.sketches(true) {
            if wanted.contains(&flat.node.id) {
                objects.push(sketch_entry(&mut self.kernel, &flat));
            }
        }

        Ok(json!({ "file": loaded.path.display().to_string(), "objects": objects }))
    }
}

/// 節點底下（含自己）所有實體（實體與草圖）的 id。群組本身不算。
fn collect_leaf_ids(n: &SceneNode, out: &mut HashSet<String>) {
    match n {
        SceneNode::Group(g) => {
            for c in &g.children {
                collect_leaf_ids(c, out);
            }
        }
        // Instance 節點本身就是葉：flatten 的 id 是節點 id
        SceneNode::Solid(_) | SceneNode::Sketch(_) | SceneNode::Instance(_) => {
            out.insert(n.id().to_owned());
        }
        // 組裝的葉是實例：flatten 的 id 是實例 id
        SceneNode::Assembly(a) => {
            for inst in &a.instances {
                out.insert(inst.id.clone());
            }
        }
    }
}

/// 孔的 query 揭露：孔 id／規格 id 加上規格的螺紋標示、螺距、
/// 底孔徑、深度與真牙型狀態（`depth` null＝貫穿；規格不存在時
/// 規格欄位為 null），量測時看得出這顆孔是哪條命名螺孔規格鑽的。
fn holes_source_json(doc: &Doc, holes: &[HoleFeature]) -> Value {
    Value::Array(
        holes
            .iter()
            .map(|h| {
                let spec = doc.hole_spec(&h.spec_id);
                json!({
                    "id": h.id,
                    "spec_id": h.spec_id,
                    "spec_name": spec.map(|s| s.name.clone()),
                    "thread": spec.and_then(|s| s.thread.clone()),
                    "pitch": spec.and_then(|s| s.pitch),
                    "diameter": spec.map(|s| s.diameter),
                    "depth": spec.and_then(|s| s.depth),
                    "nominal_diameter": spec.and_then(|s| s.nominal_diameter()),
                    "thread_profile": spec.map(|s| if s.thread_profile().is_some() { "modeled" } else { "tap_drill_only" }),
                })
            })
            .collect(),
    )
}

/// 共用孔已挖洞的 query 揭露：洞 id／共用孔 id 加上定義名稱與
/// 深度（`depth` null＝貫穿；定義不存在時名稱為 null）。
fn shared_holes_source_json(doc: &Doc, holes: &[SharedHoleFeature]) -> Value {
    Value::Array(
        holes
            .iter()
            .map(|h| {
                json!({
                    "id": h.id,
                    "shared_id": h.shared_id,
                    "shared_name": doc.shared_hole(&h.shared_id).map(|d| d.name.clone()),
                    "depth": h.depth,
                })
            })
            .collect(),
    )
}

/// 葉實體的來源標示（既有欄位不變、只加欄位）：組裝實例給
/// `assembly_id`／`proto_id`／`name`／`part_id`（未連結零件庫為 null）／
/// `hole_count`／`holes`；Instance 節點給 `part_id`／`hole_count`／
/// `holes`；一般 Solid 不在表裡、不加欄位。`top_id` 在群組內只是
/// 最上層節點，組裝實例的所屬組裝要看 `assembly_id`。
fn source_map(doc: &Doc) -> HashMap<String, Value> {
    fn walk(doc: &Doc, n: &SceneNode, out: &mut HashMap<String, Value>) {
        match n {
            SceneNode::Group(g) => {
                for c in &g.children {
                    walk(doc, c, out);
                }
            }
            SceneNode::Assembly(a) => {
                for inst in &a.instances {
                    out.insert(
                        inst.id.clone(),
                        json!({
                            "assembly_id": a.id,
                            "proto_id": inst.proto_id,
                            "name": inst.name,
                            "part_id": inst.part_id,
                            "hole_count": inst.holes.len(),
                            "holes": holes_source_json(doc, &inst.holes),
                            "shared_hole_count": inst.shared_holes.len(),
                            "shared_holes": shared_holes_source_json(doc, &inst.shared_holes),
                        }),
                    );
                }
            }
            SceneNode::Instance(i) => {
                out.insert(
                    i.id.clone(),
                    json!({
                        "part_id": i.part_id,
                        "hole_count": i.holes.len(),
                        "holes": holes_source_json(doc, &i.holes),
                        "shared_hole_count": i.shared_holes.len(),
                        "shared_holes": shared_holes_source_json(doc, &i.shared_holes),
                    }),
                );
            }
            SceneNode::Solid(sol) => {
                if !sol.shared_holes.is_empty() {
                    out.insert(
                        sol.id.clone(),
                        json!({
                            "shared_hole_count": sol.shared_holes.len(),
                            "shared_holes": shared_holes_source_json(doc, &sol.shared_holes),
                        }),
                    );
                }
            }
            SceneNode::Sketch(_) => {}
        }
    }
    let mut out = HashMap::new();
    for n in &doc.nodes {
        walk(doc, n, &mut out);
    }
    out
}

/// 一個實體的量測值。網格失敗時只把這一筆改成錯誤，其他物件照常回傳。
/// `source` 是來源標示欄位（見 `source_map`），成功與錯誤都附上。
fn solid_entry<K: GeometryKernel>(
    kernel: &mut K,
    f: &FlatSolid,
    a: &QueryArgs,
    limit: usize,
    source: Option<&Value>,
    select: Option<&Selector>,
) -> Value {
    let mut entry = match kernel.mesh(&f.geom) {
        Err(msg) => json!({
            "id": f.id,
            "top_id": f.top_id,
            "type": "solid",
            "error": msg,
        }),
        Ok(out) => {
            let mesh = &out.mesh;
            let bbox = topology::world_bbox(mesh, &f.world);
            let size = [
                round6(bbox.max[0] - bbox.min[0]),
                round6(bbox.max[1] - bbox.min[1]),
                round6(bbox.max[2] - bbox.min[2]),
            ];
            let mut entry = json!({
                "id": f.id,
                "top_id": f.top_id,
                "type": "solid",
                "hidden": f.hidden,
                "bbox": { "min": bbox.min, "max": bbox.max },
                "size": size,
                "volume": topology::world_volume(mesh, &f.world),
                "face_count": mesh.faces.len(),
                "edge_count": mesh.edge_ranges.len(),
            });
            // 只要有一份清單沒取完就標記 truncated
            let mut truncated = false;
            if a.faces {
                let all = topology::faces(mesh, &f.world);
                truncated |= all.len() > a.offset + limit;
                let page: Vec<_> = all.into_iter().skip(a.offset).take(limit).collect();
                entry["faces"] = json!(page);
            }
            if a.edges {
                let all = topology::edges(mesh, &f.world);
                truncated |= all.len() > a.offset + limit;
                let page: Vec<_> = all.into_iter().skip(a.offset).take(limit).collect();
                entry["edges"] = json!(page);
            }
            entry["truncated"] = json!(truncated);
            if let Some(sel) = select {
                entry["selection"] = selection_json(sel, mesh, &f.world, f.id);
            }
            entry
        }
    };
    if let (Some(source), Some(obj)) = (source, entry.as_object_mut())
        && let Some(fields) = source.as_object()
    {
        for (k, v) in fields {
            obj.insert(k.clone(), v.clone());
        }
    }
    entry
}

/// 語意選擇器解析結果（只解析不修改）：成功回編號清單與每筆面／邊
/// 資訊；選不到或歧義回 `error` 物件（code／message／hint），不讓
/// 整個 query 失敗。座標與面／邊清單同為世界座標。
fn selection_json(sel: &Selector, mesh: &geom::DisplayMesh, world: &glam::DMat4, id: &str) -> Value {
    let base = json!({ "selector": sel.name() });
    let mut out = base;
    let result = match sel.kind("select") {
        Ok(SelectorKind::Faces) => {
            let faces = topology::faces(mesh, world);
            resolve_faces(sel, &faces, id, "select").map(|indices| {
                let infos: Vec<Value> = indices
                    .iter()
                    .filter_map(|&i| faces.get(i as usize))
                    .map(|f| json!(f))
                    .collect();
                ("faces", indices, infos)
            })
        }
        Ok(SelectorKind::Edges) => {
            let edges = topology::edges(mesh, world);
            resolve_edges(sel, &edges, id, "select").map(|indices| {
                let infos: Vec<Value> = indices
                    .iter()
                    .filter_map(|&i| edges.get(i as usize))
                    .map(|e| json!(e))
                    .collect();
                ("edges", indices, infos)
            })
        }
        Err(e) => Err(e),
    };
    match result {
        Ok((kind, indices, infos)) => {
            out["kind"] = json!(kind);
            out["indices"] = json!(indices);
            out[kind] = json!(infos);
        }
        Err(e) => {
            out["error"] = json!({
                "code": e.code.as_str(),
                "message": e.message,
                "hint": e.hint,
            });
        }
    }
    out
}

/// 草圖：`face` 為真表示整個面一起拉伸，不需要選區域，`regions` 給空陣列。
fn sketch_entry<K: GeometryKernel>(kernel: &mut K, f: &FlatSketch) -> Value {
    let face = f.node.face_contours.is_some();
    let mut entry = json!({
        "id": f.node.id,
        "top_id": f.top_id,
        "type": "sketch",
        "face": face,
        "entity_count": f.node.entities.len(),
    });
    if face {
        entry["regions"] = json!([]);
        return entry;
    }
    match kernel.sketch_regions(&f.node.region_entities()) {
        Ok(regions) => {
            let list: Vec<Value> = regions
                .iter()
                .map(|r| json!({ "area": round6(r.area), "point": [round6(r.point[0]), round6(r.point[1])] }))
                .collect();
            entry["regions"] = json!(list);
            entry
        }
        Err(msg) => json!({
            "id": f.node.id,
            "top_id": f.top_id,
            "type": "sketch",
            "error": msg,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir;
    use geom::{PrimKind, Transform};
    use session::{Command, Session};
    use std::collections::BTreeMap;

    /// 建立 w=10、d=20、h=30 的方塊專案 `box.d123`，回傳資料夾。
    fn box_project(name: &str) -> std::path::PathBuf {
        let dir = test_dir(name);
        let mut s = Session::default();
        let params = BTreeMap::from([("w".to_owned(), 10.0), ("d".to_owned(), 20.0), ("h".to_owned(), 30.0)]);
        s.execute(Command::AddPrim { kind: PrimKind::Box, params, t: Transform::default() }).unwrap();
        project::save(&s, &dir.join("box.d123")).unwrap();
        dir
    }

    fn query_box(dir: &std::path::Path, faces: bool, edges: bool, limit: Option<usize>, offset: usize) -> ApiResult {
        let mut api = Api::new(crate::Paths::rooted(dir).unwrap());
        api.query(&QueryArgs { file: "box.d123".into(), faces, edges, limit, offset, ..Default::default() })
    }

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() < tol
    }

    #[test]
    fn 方塊的尺寸_體積_面數與邊數() {
        let dir = box_project("query-size");
        let v = query_box(&dir, false, false, None, 0).unwrap();
        let o = &v["objects"][0];
        assert_eq!(o["type"], "solid");
        assert!(near(o["size"][0].as_f64().unwrap(), 10.0, 1e-6));
        assert!(near(o["size"][1].as_f64().unwrap(), 20.0, 1e-6));
        assert!(near(o["size"][2].as_f64().unwrap(), 30.0, 1e-6));
        assert!(near(o["volume"].as_f64().unwrap(), 6000.0, 1e-3));
        assert_eq!(o["face_count"], 6);
        assert_eq!(o["edge_count"], 12);
    }

    #[test]
    fn 外框為置中_底面在_z_0() {
        let dir = box_project("query-bbox");
        let v = query_box(&dir, false, false, None, 0).unwrap();
        let min = &v["objects"][0]["bbox"]["min"];
        assert!(near(min[0].as_f64().unwrap(), -5.0, 1e-6));
        assert!(near(min[1].as_f64().unwrap(), -10.0, 1e-6));
        assert!(near(min[2].as_f64().unwrap(), 0.0, 1e-6));
    }

    #[test]
    fn 頂面的法向為_z_且中心在_z_30() {
        let dir = box_project("query-faces");
        let v = query_box(&dir, true, false, None, 0).unwrap();
        let faces = v["objects"][0]["faces"].as_array().unwrap();
        assert_eq!(faces.len(), 6);
        let top = faces
            .iter()
            .find(|f| near(f["normal"][2].as_f64().unwrap(), 1.0, 1e-6))
            .expect("應有法向 (0,0,1) 的面");
        assert!(near(top["center"][2].as_f64().unwrap(), 30.0, 1e-6));
        assert_eq!(top["planar"], true);
    }

    #[test]
    fn limit_與_offset_分頁與_truncated() {
        let dir = box_project("query-page");
        let v = query_box(&dir, true, false, Some(2), 4).unwrap();
        let o = &v["objects"][0];
        assert_eq!(o["faces"].as_array().unwrap().len(), 2);
        assert_eq!(o["truncated"], false);

        let v = query_box(&dir, true, false, Some(2), 0).unwrap();
        assert_eq!(v["objects"][0]["truncated"], true);
    }

    #[test]
    fn limit_為零回傳_usage() {
        let dir = box_project("query-limit0");
        let err = query_box(&dir, false, false, Some(0), 0).unwrap_err();
        assert_eq!(err.code, Code::Usage);
    }

    #[test]
    fn select_解析頂面與垂直邊() {
        let dir = box_project("query-select");
        let mut api = Api::new(crate::Paths::rooted(&dir).unwrap());
        let v = api
            .query(&QueryArgs {
                file: "box.d123".into(),
                select: Some(json!("top_face")),
                ..Default::default()
            })
            .unwrap();
        let sel = &v["objects"][0]["selection"];
        assert_eq!(sel["kind"], "faces");
        assert_eq!(sel["indices"].as_array().unwrap().len(), 1);
        assert!(near(sel["faces"][0]["center"][2].as_f64().unwrap(), 30.0, 1e-4));

        let v = api
            .query(&QueryArgs {
                file: "box.d123".into(),
                select: Some(json!("vertical_edges")),
                ..Default::default()
            })
            .unwrap();
        let sel = &v["objects"][0]["selection"];
        assert_eq!(sel["kind"], "edges");
        assert_eq!(sel["indices"].as_array().unwrap().len(), 4);

        // 選不到：記在 selection.error，query 本身成功
        let v = api
            .query(&QueryArgs {
                file: "box.d123".into(),
                select: Some(json!("curved_faces")),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(v["objects"][0]["selection"]["error"]["code"], "E_NOT_FOUND");

        // 未知名稱：整體 E_SCHEMA
        let err = api
            .query(&QueryArgs {
                file: "box.d123".into(),
                select: Some(json!("top_fce")),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(err.code, Code::Schema);
    }

    #[test]
    fn 不存在的_id_回傳_not_found() {
        let dir = box_project("query-missing");
        let mut api = Api::new(crate::Paths::rooted(&dir).unwrap());
        let err = api
            .query(&QueryArgs { file: "box.d123".into(), ids: vec!["沒有這個".into()], ..Default::default() })
            .unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }
}
