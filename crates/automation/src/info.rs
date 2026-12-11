//! `new`（建立空專案）與 `info`（列出物件樹）。

use crate::args::{InfoArgs, NewArgs};
use crate::project::{self, PROJECT_EXTS};
use crate::{Api, ApiResult};
use doc::SceneNode;
use geom::Geom;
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
        let doc = &loaded.session.doc;
        let mut counts = Counts::default();
        for n in &doc.nodes {
            counts.add(n);
        }
        counts.annotation = doc.annotations.len();
        Ok(json!({
            "file": loaded.path.display().to_string(),
            "units": "mm",
            "objects": doc.nodes.iter().map(node_json).collect::<Vec<Value>>(),
            "counts": counts,
        }))
    }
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
    json!({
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
    })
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
            id: "g1".into(),
            name: "群組 1".into(),
            auto: None,
            t: Transform::default(),
            children: vec![SceneNode::Solid(SolidNode {
                id: "s1".into(),
                name: "方塊 1".into(),
                auto: None,
                t: Transform::default(),
                geom: Geom::Prim { kind: PrimKind::Box, params: BTreeMap::new() },
                color: "#ff0000".into(),
                mat: None,
                hidden: false,
            })],
            hidden: false,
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
}
