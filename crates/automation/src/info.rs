//! `new`（建立空專案）與 `info`（列出物件樹）。

use crate::args::{InfoArgs, NewArgs};
use crate::project::{self, PROJECT_EXTS};
use crate::{Api, ApiResult};
use doc::{Doc, HoleCountersink, HoleDepth, HoleFeature, SceneNode, SharedHoleFeature};
use geom::{EndPoint, Geom, PointRef, SketchConstraint, SketchEntity};
use serde::Serialize;
use serde_json::{json, Value};
use session::Session;

impl Api {
    pub fn create(&mut self, a: &NewArgs) -> ApiResult {
        let path = self.paths.output(&a.file, &PROJECT_EXTS, a.force)?;
        project::save(&Session::default(), &path)?;
        Ok(json!({ "file": path.display().to_string() }))
    }

    pub fn info(&mut self, a: &InfoArgs) -> ApiResult {
        let loaded = project::load(&self.paths, &a.file)?;
        Ok(info_json(&loaded.session.doc, &loaded.path.display().to_string()))
    }
}

/// 文件的 info JSON（`info` 指令、`run --dry-run` 與 in-memory 批次
/// 的執行後摘要共用；AI 面板組文件摘要給模型時也用這份）。
/// `file` 只是回報用的標籤，in-memory 情境傳 `"in-memory"`。
pub fn info_json(doc: &Doc, file: &str) -> Value {
    let mut counts = Counts::default();
    for n in &doc.nodes {
        counts.add(n);
    }
    counts.annotation = doc.annotations.len();
    json!({
        "file": file,
        "units": "mm",
        "display_unit": doc.display_unit.code(),
        "scenes": crate::ops::scenes::scenes_json(doc),
        "routes": crate::ops::places::routes_json(doc),
        "tags": crate::ops::tags::tags_json(doc),
        "storeys": crate::ops::storeys::storeys_json(doc),
        "sections": crate::ops::sections::sections_json(doc),
        "sheets": crate::ops::sheets::sheets_json(doc),
        "objects": doc.nodes.iter().map(|n| crate::ops::scenes::object_json(doc, n)).collect::<Vec<Value>>(),
        "counts": counts,
        "explode_percent": doc.explode_percent,
        "annotations": serde_json::to_value(&doc.annotations).unwrap_or(Value::Null),
        "part_library": part_library_json(doc),
        "hole_specs": hole_specs_json(doc),
        "shared_holes": shared_holes_json(doc),
        "thread_presets": thread_presets_json(),
        "custom_materials": custom_materials_json(doc),
        "interact_nodes": crate::ops::interact::nodes_json(doc),
        "interact_logic": crate::ops::logic::logic_json(doc),
        "interact_camera": crate::ops::camera::camera_json(doc),
        "guide": crate::ops::guide::guide_json(doc),
        "figures": crate::ops::figure::figures_json(doc),
        "interact_places": crate::ops::places::places_json(doc),
    })
}

/// 專案裡的自訂材質（匯入的 PBR／材質庫套用的），存檔時會跟著專案走。
fn custom_materials_json(doc: &Doc) -> Value {
    Value::Array(
        doc.custom_materials
            .iter()
            .map(|m| {
                json!({
                    "id": m.id,
                    "name": m.name,
                    "color": m.display_hex(),
                    "used_by": doc.custom_material_ref_count(&m.id),
                })
            })
            .collect(),
    )
}

/// 物件數量。群組內的子物件也要算進去。
#[derive(Default, Serialize)]
struct Counts {
    solid: usize,
    group: usize,
    sketch: usize,
    assembly: usize,
    instance: usize,
    annotation: usize,
}

impl Counts {
    fn add(&mut self, n: &SceneNode) {
        match n {
            SceneNode::Solid(_) => self.solid += 1,
            SceneNode::Group(g) => {
                self.group += 1;
                for c in &g.children {
                    self.add(c);
                }
            }
            SceneNode::Sketch(_) => self.sketch += 1,
            SceneNode::Assembly(_) => self.assembly += 1,
            SceneNode::Instance(_) => self.instance += 1,
        }
    }
}

pub fn node_json(n: &SceneNode) -> Value {
    let t = n.transform();
    let (ty, kind, color, children) = match n {
        SceneNode::Solid(s) => ("solid", json!(geom_kind(&s.geom)), json!(s.color), Vec::<Value>::new()),
        SceneNode::Group(g) => (
            "group",
            Value::Null,
            Value::Null,
            g.children.iter().map(node_json).collect::<Vec<Value>>(),
        ),
        SceneNode::Sketch(_) => ("sketch", Value::Null, Value::Null, Vec::<Value>::new()),
        SceneNode::Assembly(_) => ("assembly", json!("step"), Value::Null, Vec::<Value>::new()),
        // kind 給 part_id（指向零件庫哪個零件），color 給顏色覆寫（沒有覆寫為 null）
        SceneNode::Instance(i) => ("instance", json!(i.part_id), json!(i.color), Vec::<Value>::new()),
    };
    let mut v = json!({
        "id": n.id(),
        "name": n.name(),
        "type": ty,
        "kind": kind,
        "hidden": n.hidden(),
        "color": color,
        "pos": t.p,
        "rot_deg": doc::quat_to_euler_deg(t.q),
        "scale": t.s,
        "children": children,
    });
    if let Some(props) = crate::ops::props::props_json(n) {
        v["props"] = props;
    }
    if let Some(tag) = &n.mark().tag {
        v["tag"] = json!(tag);
    }
    if let Some(storey) = &n.mark().storey {
        v["storey"] = json!(storey);
    }
    if n.mark().locked {
        v["locked"] = json!(true);
    }
    crate::ops::build::add_json(&mut v, n);
    // 草圖另外揭露圖元與約束（既有欄位不變、只加欄位），欄位名與 add_sketch／
    // add_constraint 的輸入一致，查到的 id 與值可直接拿去下操作。
    if let SceneNode::Sketch(sk) = n {
        v["entities"] = Value::Array(sk.entities.iter().map(entity_json).collect());
        v["constraints"] = Value::Array(sk.constraints.iter().map(constraint_json).collect());
        if sk.on_face.is_some() {
            v["host"] = json!(sk.host_id);
        }
        if !sk.fills.is_empty() {
            v["fills"] = json!(sk.fills);
        }
        // 草圖局部寬／高（sketch_smart_scale 算倍率用）；空草圖為 null
        v["size"] = match geom::sketch::entities_bbox(&sk.entities) {
            Some(b) => json!([b[2] - b[0], b[3] - b[1]]),
            None => Value::Null,
        };
    }
    // 一般實體揭露螺孔與共用孔已挖洞（欄位與 add_hole／
    // apply_shared_hole 輸入一致）。
    if let SceneNode::Solid(sol) = n {
        if !sol.paints.is_empty() {
            v["paints"] = json!(sol.paints);
        }
        // 材質：preset 名稱與自訂材質 id（見 custom_materials）；沒設過為 null
        v["material"] = match &sol.mat {
            Some(mat) => json!({"preset": mat.preset, "custom": mat.custom}),
            None => Value::Null,
        };
        v["holes"] = holes_json(&sol.holes);
        v["shared_holes"] = shared_hole_uses_json(&sol.shared_holes);
    }
    // 組裝揭露來源、原型與實例清單（不吐 STEP data blob）；實例 id 可直接
    // 拿去下 set_instance_hidden／add_hole 等操作，children 維持空陣列。
    if let SceneNode::Assembly(a) = n {
        v["source_name"] = json!(a.source_name);
        v["source_path"] = json!(a.source_path);
        v["protos"] = Value::Array(
            a.protos
                .iter()
                .map(|p| json!({"proto_id": p.proto_id, "name": p.name, "color": p.color}))
                .collect(),
        );
        v["instances"] = Value::Array(
            a.instances
                .iter()
                .map(|i| {
                    json!({
                        "id": i.id,
                        "proto_id": i.proto_id,
                        "name": i.name,
                        "parent": i.parent,
                        "color": i.color,
                        "hidden": i.hidden,
                        "part_id": i.part_id,
                        "holes": holes_json(&i.holes),
                        "shared_holes": shared_hole_uses_json(&i.shared_holes),
                        "explode_dir": i.explode_dir,
                        "explode_dist": i.explode_dist,
                    })
                })
                .collect(),
        );
    }
    // Instance 揭露正式的 part_id 欄位（kind 借用保留相容）、孔與爆炸覆寫。
    if let SceneNode::Instance(i) = n {
        v["part_id"] = json!(i.part_id);
        v["holes"] = holes_json(&i.holes);
        v["shared_holes"] = shared_hole_uses_json(&i.shared_holes);
        v["explode_dir"] = json!(i.explode_dir);
        v["explode_dist"] = json!(i.explode_dist);
    }
    v
}

/// 零件庫揭露（不吐 STEP data blob）：`ref_count` 是引用它的
/// Instance 數（組裝實例＋Instance 節點），大於 0 時 delete_part 會被擋。
fn part_library_json(doc: &Doc) -> Value {
    Value::Array(
        doc.part_library
            .parts
            .iter()
            .map(|p| {
                json!({
                    "part_id": p.part_id,
                    "name": p.name,
                    "source_name": p.source_name,
                    "proto_id": p.proto_id,
                    "color": p.color,
                    "ref_count": doc.part_ref_count(&p.part_id),
                    // 變零件當下的孔模板：新增 Instance 會繼承這些孔
                    "holes": holes_json(&p.holes),
                    "shared_holes": shared_hole_uses_json(&p.shared_holes),
                })
            })
            .collect(),
    )
}

/// 命名螺紋孔規格庫揭露：欄位與 add_hole_spec 輸入一致
/// （`diameter` 是攻牙底孔徑、`depth` 為 null＝貫穿、`pitch` 為
/// null＝舊檔遷移的客製規格螺距未知），`ref_count` 是引用它的孔數，
/// 大於 0 時 delete_hole_spec 會被擋。真牙型揭露：`nominal_diameter`
/// 是推導的公稱徑（標示 M<數字> 優先，否則底孔徑＋螺距；推不出來
/// 為 null），`thread_profile` 是 "modeled"（切真螺旋牙型；圈數
/// 上限 `max_turns` 為 null＝自動，依需要牙長÷螺距算建議圈數，
/// 有值＝自訂上限，實際切削 = min(需要圈數, 上限)）或
/// "tap_drill_only"（螺距未知或參數不合，僅切底孔）。
fn hole_specs_json(doc: &Doc) -> Value {
    Value::Array(
        doc.hole_specs
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "name": s.name,
                    "diameter": s.diameter,
                    "thread": s.thread,
                    "pitch": s.pitch,
                    "nominal_diameter": s.nominal_diameter(),
                    "thread_profile": if s.thread_profile().is_some() { "modeled" } else { "tap_drill_only" },
                    "depth": s.depth,
                    "countersink": countersink_json(s.countersink),
                    "max_turns": s.max_turns,
                    "profile": s.effective_profile().as_str(),
                    "left_hand": s.left_hand,
                    "ref_count": doc.hole_spec_ref_count(&s.id),
                })
            })
            .collect(),
    )
}

/// 內建螺紋規格表揭露（與實體螺紋共用同一份表，順序即下拉順序）：
/// `preset` 代號可直接給 add_hole_spec／update_hole_spec，
/// 底孔徑、螺距與牙型是自動帶入的預設值。
fn thread_presets_json() -> Value {
    Value::Array(
        doc::THREAD_PRESETS
            .iter()
            .map(|p| {
                json!({
                    "preset": p.designation,
                    "nominal_diameter": p.nominal_diameter,
                    "pitch": p.pitch,
                    "tap_drill_diameter": p.tap_drill_diameter,
                    "label": p.label(),
                    "profile": p.profile.as_str(),
                })
            })
            .collect(),
    )
}

fn countersink_json(cs: Option<HoleCountersink>) -> Value {
    match cs {
        Some(cs) => json!({"diameter": cs.diameter, "depth": cs.depth, "conical": cs.conical}),
        None => Value::Null,
    }
}

/// 螺孔清單揭露：位置／方向是宿主局部座標，與 add_hole 輸入一致。
/// `depth_override` 是這顆孔自己的深度選擇：null＝用規格深度
/// （查 hole_specs 的 depth，null 貫穿）、"through"＝貫穿覆寫、
/// 數字＝盲孔深 mm 覆寫。
fn holes_json(holes: &[HoleFeature]) -> Value {
    Value::Array(
        holes
            .iter()
            .map(|h| {
                json!({
                    "id": h.id,
                    "position": h.position,
                    "direction": h.direction,
                    "spec_id": h.spec_id,
                    "depth_override": match h.depth_override {
                        None => Value::Null,
                        Some(HoleDepth::Through) => json!("through"),
                        Some(HoleDepth::Blind(d)) => json!(d),
                    },
                })
            })
            .collect(),
    )
}

/// 共用孔定義庫揭露（零件庫內的草圖外型）：圖元／約束格式與
/// add_sketch／add_constraint 輸入一致，`point` 是區域選取點
/// （擷取正規化後為原點），`ref_count` 是引用它的已挖洞數，
/// 大於 0 時 delete_shared_hole 會被擋。
fn shared_holes_json(doc: &Doc) -> Value {
    Value::Array(
        doc.part_library
            .shared_holes
            .iter()
            .map(|h| {
                json!({
                    "id": h.id,
                    "name": h.name,
                    "entities": h.entities.iter().map(entity_json).collect::<Vec<Value>>(),
                    "constraints": h.constraints.iter().map(constraint_json).collect::<Vec<Value>>(),
                    "point": h.point,
                    "draft": h.draft,
                    "ref_count": doc.shared_hole_ref_count(&h.id),
                })
            })
            .collect(),
    )
}

/// 共用孔已挖洞揭露：位置／方向／面內基準是宿主局部座標，
/// 與 apply_shared_hole 輸入一致；`depth` null＝貫穿。
fn shared_hole_uses_json(holes: &[SharedHoleFeature]) -> Value {
    Value::Array(
        holes
            .iter()
            .map(|h| {
                json!({
                    "id": h.id,
                    "shared_id": h.shared_id,
                    "position": h.position,
                    "direction": h.direction,
                    "x_dir": h.x_dir,
                    "depth": h.depth,
                })
            })
            .collect(),
    )
}

/// 圖元的揭露格式：`id`、`type` 加幾何參數；角度用度（`a0_deg`／`a1_deg`／
/// `rot_deg`），與 `add_sketch` 的 entities 輸入同名同單位。
fn entity_json(e: &SketchEntity) -> Value {
    match e {
        SketchEntity::Line { id, a, b } => {
            let length = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            json!({"id": id, "type": "line", "a": a, "b": b, "length": length})
        }
        SketchEntity::Circle { id, c, r } => json!({"id": id, "type": "circle", "c": c, "r": r}),
        SketchEntity::Arc { id, c, r, a0, a1 } => {
            json!({"id": id, "type": "arc", "c": c, "r": r,
                   "a0_deg": a0.to_degrees(), "a1_deg": a1.to_degrees()})
        }
        SketchEntity::Ellipse { id, c, rx, ry, rot } => {
            json!({"id": id, "type": "ellipse", "c": c, "rx": rx, "ry": ry,
                   "rot_deg": rot.to_degrees()})
        }
        SketchEntity::Spline { id, pts, closed } => {
            json!({"id": id, "type": "spline", "pts": pts, "closed": closed})
        }
    }
}

fn point_ref_json(p: &PointRef) -> Value {
    let point = match p.point {
        EndPoint::Start => "start",
        EndPoint::End => "end",
        EndPoint::Center => "center",
    };
    json!({"entity": p.entity, "point": point})
}

/// 約束的揭露格式：`id`、`type`（snake_case，同 add_constraint 輸入）、參數、
/// `enabled`。距離／半徑給 `value`（mm），角度只給 `value_deg`（度），
/// 與 update_dimension 的欄位對應，不揭露內部弧度。
fn constraint_json(c: &SketchConstraint) -> Value {
    match c {
        SketchConstraint::Coincident { id, a, b, enabled } => json!({
            "id": id, "type": "coincident",
            "a": point_ref_json(a), "b": point_ref_json(b), "enabled": enabled,
        }),
        SketchConstraint::Horizontal { id, line, enabled } => {
            json!({"id": id, "type": "horizontal", "line": line, "enabled": enabled})
        }
        SketchConstraint::Vertical { id, line, enabled } => {
            json!({"id": id, "type": "vertical", "line": line, "enabled": enabled})
        }
        SketchConstraint::Parallel { id, a, b, enabled } => {
            json!({"id": id, "type": "parallel", "a": a, "b": b, "enabled": enabled})
        }
        SketchConstraint::Perpendicular { id, a, b, enabled } => {
            json!({"id": id, "type": "perpendicular", "a": a, "b": b, "enabled": enabled})
        }
        SketchConstraint::Tangent { id, a, b, enabled } => {
            json!({"id": id, "type": "tangent", "a": a, "b": b, "enabled": enabled})
        }
        SketchConstraint::Equal { id, a, b, enabled } => {
            json!({"id": id, "type": "equal", "a": a, "b": b, "enabled": enabled})
        }
        SketchConstraint::PointOnLine { id, point, line, enabled } => json!({
            "id": id, "type": "point_on_line",
            "point": point_ref_json(point), "line": line, "enabled": enabled,
        }),
        SketchConstraint::Distance { id, a, b, value, enabled, reference, axis } => json!({
            "id": id, "type": "distance",
            "a": point_ref_json(a), "b": point_ref_json(b),
            "value": value, "enabled": enabled, "reference": reference, "axis": axis,
        }),
        SketchConstraint::Angle { id, a, b, value, enabled, reference } => json!({
            "id": id, "type": "angle", "a": a, "b": b,
            "value_deg": value.to_degrees(), "enabled": enabled, "reference": reference,
        }),
        SketchConstraint::Radius { id, circle, value, enabled, reference } => json!({
            "id": id, "type": "radius", "circle": circle,
            "value": value, "enabled": enabled, "reference": reference,
        }),
    }
}

/// 幾何的種類名稱。不把整個 `Geom` 序列化，因為裡面可能有很大的網格或曲面資料。
/// 這裡不用 `_` 萬用分支，新增變體時編譯器會逼人補上這裡。
fn geom_kind(g: &Geom) -> String {
    match g {
        Geom::Prim { kind, .. } => {
            let name = serde_json::to_value(kind)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            format!("prim:{name}")
        }
        Geom::Bool { .. } => "bool".into(),
        Geom::Extrude { .. } => "extrude".into(),
        Geom::Revolve { .. } => "revolve".into(),
        Geom::FaceExtrude { .. } => "face_extrude".into(),
        Geom::Fillet { .. } => "fillet".into(),
        Geom::Chamfer { .. } => "chamfer".into(),
        Geom::EdgeTweak { .. } => "edge_tweak".into(),
        Geom::Shell { .. } => "shell".into(),
        Geom::Imported { format, .. } => format!("imported:{format}"),
        Geom::Mesh { .. } => "mesh".into(),
        Geom::TextExtrude { .. } => "text_extrude".into(),
        Geom::Nurbs { .. } => "nurbs".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{test_dir, ApiError, Code, Paths};
    use doc::{GroupNode, SolidNode};
    use geom::{PrimKind, Transform};
    use std::collections::BTreeMap;

    fn new_args(file: &str, force: bool) -> NewArgs {
        NewArgs { file: file.into(), force }
    }

    #[test]
    fn 新建後列出空清單_重複建立要加_force() {
        let dir = test_dir("info-new");
        let mut api = Api::new(Paths::rooted(&dir).unwrap());

        let created = api.create(&new_args("a.d123", false)).unwrap();
        assert!(created["file"].as_str().unwrap().ends_with("a.d123"));

        let info = api.info(&InfoArgs { file: "a.d123".into() }).unwrap();
        assert_eq!(info["units"], "mm");
        assert_eq!(info["objects"].as_array().unwrap().len(), 0);
        assert_eq!(info["counts"]["solid"], 0);
        assert_eq!(info["counts"]["group"], 0);

        let again: ApiResult<Value> = api.create(&new_args("a.d123", false));
        assert_eq!(again.unwrap_err().code, Code::Exists);

        assert!(api.create(&new_args("a.d123", true)).is_ok());
    }

    #[test]
    fn 群組內的物件會列出並計入數量() {
        let dir = test_dir("info-tree");
        let mut session = Session::default();
        session.doc.nodes = vec![SceneNode::Group(GroupNode {
            opening: None,
            mark: Default::default(),
            id: "g1".into(),
            name: "群組 1".into(),
            auto: None,
            t: Transform::default(),
            children: vec![SceneNode::Solid(SolidNode {
                build: None,
                mark: Default::default(),
                id: "s1".into(),
                name: "方塊 1".into(),
                auto: None,
                t: Transform::default(),
                geom: Geom::Prim { kind: PrimKind::Box, params: BTreeMap::new() },
                color: "#ff0000".into(),
                mat: None,
                paints: Vec::new(),
                hidden: false,
                holes: Vec::new(),
                shared_holes: Vec::new(),
                skin: None,
                props: Vec::new(),
            })],
            hidden: false,
            rig: None,
            props: Vec::new(),
        })];
        project::save(&session, &dir.join("tree.d123")).unwrap();

        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let info = api.info(&InfoArgs { file: "tree.d123".into() }).unwrap();
        assert_eq!(info["counts"]["group"], 1);
        assert_eq!(info["counts"]["solid"], 1);

        let group = &info["objects"][0];
        assert_eq!(group["type"], "group");
        assert_eq!(group["id"], "g1");
        let solid = &group["children"][0];
        assert_eq!(solid["type"], "solid");
        assert_eq!(solid["kind"], "prim:box");
        assert_eq!(solid["color"], "#ff0000");
    }

    #[test]
    fn 找不到檔案回傳_io() {
        let dir = test_dir("info-missing");
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let err: ApiError = api.info(&InfoArgs { file: "none.d123".into() }).unwrap_err();
        assert_eq!(err.code, Code::Io);
    }
    #[test]
    fn 草圖揭露_entities_與_constraints() {
        use doc::SketchNode;
        use geom::{EndPoint, PointRef, SketchConstraint, SketchEntity, Transform};

        let dir = test_dir("info-sketch");
        let mut session = Session::default();
        session.doc.nodes = vec![SceneNode::Sketch(SketchNode {
            mark: Default::default(),
            id: "sketch_1".into(),
            name: "草圖 1".into(),
            auto: None,
            t: Transform::default(),
            entities: vec![
                SketchEntity::Line { id: "e_1".into(), a: [0.0, 0.0], b: [10.0, 0.0] },
                SketchEntity::Circle { id: "e_2".into(), c: [20.0, 0.0], r: 3.0 },
                SketchEntity::Arc { id: "e_3".into(), c: [0.0, 10.0], r: 5.0, a0: 0.0, a1: std::f64::consts::FRAC_PI_2 },
                SketchEntity::Ellipse { id: "e_4".into(), c: [30.0, 0.0], rx: 4.0, ry: 2.0, rot: 0.0 },
                SketchEntity::Spline { id: "e_5".into(), pts: vec![[0.0, 0.0], [1.0, 1.0]], closed: false },
            ],
            constraints: vec![
                SketchConstraint::Horizontal { id: "c_1".into(), line: "e_1".into(), enabled: false },
                SketchConstraint::Angle {
                    id: "c_2".into(),
                    a: "e_1".into(),
                    b: "e_1".into(),
                    value: std::f64::consts::FRAC_PI_2,
                    enabled: true,
                    reference: false,
                },
                SketchConstraint::Distance {
                    id: "c_3".into(),
                    a: PointRef { entity: "e_1".into(), point: EndPoint::Start },
                    b: PointRef { entity: "e_2".into(), point: EndPoint::Center },
                    value: 20.0,
                    enabled: true,
                    reference: false,
                    axis: geom::DimAxis::Aligned,
                },
            ],
            face_contours: None,
            split: false,
            on_face: None,
            fills: Vec::new(),
            host_id: None,
            hidden: false,
        })];
        project::save(&session, &dir.join("sketch.d123")).unwrap();

        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let info = api.info(&InfoArgs { file: "sketch.d123".into() }).unwrap();
        assert_eq!(info["counts"]["sketch"], 1);
        let sketch = &info["objects"][0];
        // 既有欄位不變
        assert_eq!(sketch["type"], "sketch");
        assert_eq!(sketch["children"], json!([]));

        let entities = sketch["entities"].as_array().unwrap();
        assert_eq!(entities.len(), 5);
        assert_eq!(entities[0], json!({"id": "e_1", "type": "line", "a": [0.0, 0.0], "b": [10.0, 0.0], "length": 10.0}));
        assert_eq!(entities[1]["type"], "circle");
        assert_eq!(entities[1]["r"], 3.0);
        assert_eq!(entities[2]["type"], "arc");
        assert!((entities[2]["a1_deg"].as_f64().unwrap() - 90.0).abs() < 1e-9);
        assert_eq!(entities[3]["type"], "ellipse");
        assert_eq!(entities[3]["rx"], 4.0);
        assert_eq!(entities[4]["type"], "spline");
        assert_eq!(entities[4]["closed"], false);

        let constraints = sketch["constraints"].as_array().unwrap();
        assert_eq!(constraints.len(), 3);
        assert_eq!(
            constraints[0],
            json!({"id": "c_1", "type": "horizontal", "line": "e_1", "enabled": false})
        );
        assert_eq!(constraints[1]["type"], "angle");
        assert!((constraints[1]["value_deg"].as_f64().unwrap() - 90.0).abs() < 1e-9);
        assert!(constraints[1].get("value").is_none(), "角度只給 value_deg");
        assert_eq!(constraints[2]["type"], "distance");
        assert_eq!(constraints[2]["a"], json!({"entity": "e_1", "point": "start"}));
        assert_eq!(constraints[2]["b"], json!({"entity": "e_2", "point": "center"}));
        assert_eq!(constraints[2]["value"], 20.0);
    }

    #[test]
    fn 組裝_零件庫_孔規格揭露與_ref_count() {
        use doc::{
            AssemblyInstance, AssemblyNode, AssemblyProto, HoleCountersink, HoleFeature, HoleSpec,
            InstanceNode, PartLibraryEntry,
        };
        use geom::Transform;

        let dir = test_dir("info-assembly");
        let hole = |id: &str| HoleFeature {
            id: id.into(),
            position: [0.0, 0.0, 10.0],
            direction: [0.0, 0.0, 1.0],
            spec_id: "spec_1".into(),
            depth_override: None,
        };
        let mut session = Session::default();
        session.doc.explode_percent = 25.0;
        session.doc.part_library.parts.push(PartLibraryEntry {
            part_id: "part_1".into(),
            name: "螺絲".into(),
            source_name: "asm.step".into(),
            source_step_hash: "h".into(),
            source_step_path: Some("asm.step".into()),
            proto_id: 0,
            data: "STEP-BLOB".into(),
            color: Some("#00ff00".into()),
            holes: Vec::new(),
            shared_holes: Vec::new(),
        });
        session.doc.hole_specs.push(HoleSpec {
            id: "spec_1".into(),
            name: "M6".into(),
            diameter: 6.0,
            thread: Some("M6 × 1.0".into()),
            pitch: Some(1.0),
            depth: None,
            countersink: Some(HoleCountersink { diameter: 10.0, depth: 3.0, conical: true }),
            max_turns: None,
            profile: None,
            left_hand: false,
        });
        session.doc.nodes = vec![
            SceneNode::Assembly(AssemblyNode {
                mark: Default::default(),
                id: "asm_1".into(),
                name: "組裝".into(),
                auto: None,
                t: Transform::default(),
                source_name: "asm".into(),
                source_hash: "h".into(),
                source_path: Some("asm.step".into()),
                data: "STEP-BLOB".into(),
                protos: vec![AssemblyProto { proto_id: 0, name: None, color: None }],
                instances: vec![AssemblyInstance {
                    id: "ai_1".into(),
                    proto_id: 0,
                    matrix: [0.0; 16],
                    name: None,
                    parent: None,
                    color: None,
                    hidden: true,
                    part_id: Some("part_1".into()),
                    holes: vec![hole("hole_1")],
                    shared_holes: Vec::new(),
                    explode_dir: Some([1.0, 0.0, 0.0]),
                    explode_dist: Some(20.0),
                }],
                hidden: false,
                props: Vec::new(),
            }),
            SceneNode::Instance(InstanceNode {
                mark: Default::default(),
                id: "inst_1".into(),
                name: "實例".into(),
                auto: None,
                t: Transform::default(),
                part_id: "part_1".into(),
                color: None,
                hidden: false,
                holes: vec![hole("hole_2")],
                shared_holes: Vec::new(),
                explode_dir: None,
                explode_dist: None,
                props: Vec::new(),
            }),
        ];
        project::save(&session, &dir.join("a.d123")).unwrap();

        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let info = api.info(&InfoArgs { file: "a.d123".into() }).unwrap();
        assert_eq!(info["explode_percent"], 25.0);
        assert_eq!(info["counts"]["assembly"], 1);
        assert_eq!(info["counts"]["instance"], 1);
        // 不吐 data blob
        assert!(!info.to_string().contains("STEP-BLOB"));

        let part = &info["part_library"][0];
        assert_eq!(part["part_id"], "part_1");
        assert_eq!(part["source_name"], "asm.step");
        assert_eq!(part["ref_count"], 2, "組裝實例＋Instance 節點");
        let spec = &info["hole_specs"][0];
        assert_eq!(spec["id"], "spec_1");
        assert_eq!(spec["depth"], Value::Null);
        assert_eq!(spec["countersink"], json!({"diameter": 10.0, "depth": 3.0, "conical": true}));
        assert_eq!(spec["ref_count"], 2);

        let asm = &info["objects"][0];
        assert_eq!(asm["type"], "assembly");
        assert_eq!(asm["children"], json!([]), "既有欄位不變");
        assert_eq!(asm["source_name"], "asm");
        assert_eq!(asm["source_path"], "asm.step");
        assert_eq!(asm["protos"][0]["proto_id"], 0);
        let inst = &asm["instances"][0];
        assert_eq!(inst["id"], "ai_1");
        assert_eq!(inst["hidden"], true);
        assert_eq!(inst["part_id"], "part_1");
        assert_eq!(inst["holes"][0]["id"], "hole_1");
        assert_eq!(inst["explode_dir"], json!([1.0, 0.0, 0.0]));
        assert_eq!(inst["explode_dist"], 20.0);

        let node = &info["objects"][1];
        assert_eq!(node["type"], "instance");
        assert_eq!(node["part_id"], "part_1");
        assert_eq!(node["kind"], "part_1", "kind 借用保留相容");
        assert_eq!(node["holes"][0]["spec_id"], "spec_1");
        assert_eq!(node["explode_dir"], Value::Null);
    }
}
