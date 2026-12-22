//! 2D 草圖約束操作：`add_constraint`、`remove_constraint`、`update_dimension`、
//! `set_constraint_enabled`。
//!
//! CLI 表面用自訂的 `ConstraintSpec`（`type` 用 snake_case、角度用 `value_deg`），
//! 不直接 re-export `geom::SketchConstraint` 的 serde 形狀（它的 tag 是 lowercase，
//! 例如 `pointonline`，角度存弧度），免得內部格式變成對外承諾。
//!
//! 草圖必須是最上層物件：session 的 `AddConstraint`／`UpdateDimension`／
//! `SetConstraintEnabled` 只找最上層（`Doc::get`），`RemoveConstraint` 雖可找任何
//! 深度，這裡四個操作統一要求最上層，群組內的草圖給一致的錯誤訊息。

use super::{require_top, run_checked};
use crate::{ApiError, Code, Kernel};
use doc::{Doc, SceneNode, SketchNode};
use geom::sketch_constraints::DimAxis;
use geom::{EndPoint, PointRef, SketchConstraint, SketchEntity};
use serde::Deserialize;
use session::{Command, Session};
use std::collections::HashSet;

/// 草圖上的一個點：圖元 id 加上哪個點（`start`／`end`／`center`）。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointRefSpec {
    pub entity: String,
    pub point: EndPointSpec,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EndPointSpec {
    Start,
    End,
    Center,
}

impl PointRefSpec {
    fn to_point_ref(&self) -> PointRef {
        PointRef {
            entity: self.entity.clone(),
            point: match self.point {
                EndPointSpec::Start => EndPoint::Start,
                EndPointSpec::End => EndPoint::End,
                EndPointSpec::Center => EndPoint::Center,
            },
        }
    }
}

/// 一條約束的 JSON 形式。`id` 可省略，省略時自動產生 `c_1`、`c_2`…（避開該草圖
/// 既有約束與文件內其他物件的 id）；`enabled` 可省略，預設啟用。
/// `distance`／`radius` 的 `value` 是 mm，`angle` 的 `value_deg` 是度（0..=180）。
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConstraintSpec {
    Coincident {
        #[serde(default)]
        id: Option<String>,
        a: PointRefSpec,
        b: PointRefSpec,
        #[serde(default)]
        enabled: Option<bool>,
    },
    Horizontal {
        #[serde(default)]
        id: Option<String>,
        line: String,
        #[serde(default)]
        enabled: Option<bool>,
    },
    Vertical {
        #[serde(default)]
        id: Option<String>,
        line: String,
        #[serde(default)]
        enabled: Option<bool>,
    },
    Parallel {
        #[serde(default)]
        id: Option<String>,
        a: String,
        b: String,
        #[serde(default)]
        enabled: Option<bool>,
    },
    Perpendicular {
        #[serde(default)]
        id: Option<String>,
        a: String,
        b: String,
        #[serde(default)]
        enabled: Option<bool>,
    },
    Tangent {
        #[serde(default)]
        id: Option<String>,
        a: String,
        b: String,
        #[serde(default)]
        enabled: Option<bool>,
    },
    Equal {
        #[serde(default)]
        id: Option<String>,
        a: String,
        b: String,
        #[serde(default)]
        enabled: Option<bool>,
    },
    PointOnLine {
        #[serde(default)]
        id: Option<String>,
        point: PointRefSpec,
        line: String,
        #[serde(default)]
        enabled: Option<bool>,
    },
    Distance {
        #[serde(default)]
        id: Option<String>,
        a: PointRefSpec,
        b: PointRefSpec,
        value: f64,
        #[serde(default)]
        enabled: Option<bool>,
        /// 參考尺寸（只顯示、不驅動），省略＝驅動尺寸。
        #[serde(default)]
        reference: Option<bool>,
        /// aligned（直線距，預設）／horizontal（水平距）／vertical（垂直距）。
        #[serde(default)]
        axis: Option<DimAxis>,
    },
    Angle {
        #[serde(default)]
        id: Option<String>,
        a: String,
        b: String,
        value_deg: f64,
        #[serde(default)]
        enabled: Option<bool>,
        #[serde(default)]
        reference: Option<bool>,
    },
    Radius {
        #[serde(default)]
        id: Option<String>,
        circle: String,
        value: f64,
        #[serde(default)]
        enabled: Option<bool>,
        #[serde(default)]
        reference: Option<bool>,
    },
}

impl ConstraintSpec {
    fn given_id(&self) -> Option<&str> {
        match self {
            Self::Coincident { id, .. }
            | Self::Horizontal { id, .. }
            | Self::Vertical { id, .. }
            | Self::Parallel { id, .. }
            | Self::Perpendicular { id, .. }
            | Self::Tangent { id, .. }
            | Self::Equal { id, .. }
            | Self::PointOnLine { id, .. }
            | Self::Distance { id, .. }
            | Self::Angle { id, .. }
            | Self::Radius { id, .. } => id.as_deref(),
        }
    }

    /// 這條約束參照到的圖元 id（用來先檢查圖元存在，給清楚的錯誤）。
    fn referenced_entities(&self) -> Vec<&str> {
        match self {
            Self::Coincident { a, b, .. } | Self::Distance { a, b, .. } => {
                vec![a.entity.as_str(), b.entity.as_str()]
            }
            Self::Horizontal { line, .. } | Self::Vertical { line, .. } => vec![line.as_str()],
            Self::Parallel { a, b, .. }
            | Self::Perpendicular { a, b, .. }
            | Self::Tangent { a, b, .. }
            | Self::Equal { a, b, .. }
            | Self::Angle { a, b, .. } => vec![a.as_str(), b.as_str()],
            Self::PointOnLine { point, line, .. } => vec![point.entity.as_str(), line.as_str()],
            Self::Radius { circle, .. } => vec![circle.as_str()],
        }
    }

    /// 尺寸值範圍先擋（session 與求解器也會擋，這裡先給明確的 Schema 錯誤）。
    fn check_values(&self) -> Result<(), ApiError> {
        match self {
            Self::Distance { value, .. } | Self::Radius { value, .. } => check_mm(*value),
            Self::Angle { value_deg, .. } => check_deg(*value_deg),
            _ => Ok(()),
        }
    }

    fn to_constraint(&self, id: String) -> SketchConstraint {
        match self {
            Self::Coincident { a, b, enabled, .. } => SketchConstraint::Coincident {
                id,
                a: a.to_point_ref(),
                b: b.to_point_ref(),
                enabled: enabled.unwrap_or(true),
            },
            Self::Horizontal { line, enabled, .. } => {
                SketchConstraint::Horizontal { id, line: line.clone(), enabled: enabled.unwrap_or(true) }
            }
            Self::Vertical { line, enabled, .. } => {
                SketchConstraint::Vertical { id, line: line.clone(), enabled: enabled.unwrap_or(true) }
            }
            Self::Parallel { a, b, enabled, .. } => SketchConstraint::Parallel {
                id,
                a: a.clone(),
                b: b.clone(),
                enabled: enabled.unwrap_or(true),
            },
            Self::Perpendicular { a, b, enabled, .. } => SketchConstraint::Perpendicular {
                id,
                a: a.clone(),
                b: b.clone(),
                enabled: enabled.unwrap_or(true),
            },
            Self::Tangent { a, b, enabled, .. } => SketchConstraint::Tangent {
                id,
                a: a.clone(),
                b: b.clone(),
                enabled: enabled.unwrap_or(true),
            },
            Self::Equal { a, b, enabled, .. } => SketchConstraint::Equal {
                id,
                a: a.clone(),
                b: b.clone(),
                enabled: enabled.unwrap_or(true),
            },
            Self::PointOnLine { point, line, enabled, .. } => SketchConstraint::PointOnLine {
                id,
                point: point.to_point_ref(),
                line: line.clone(),
                enabled: enabled.unwrap_or(true),
            },
            Self::Distance { a, b, value, enabled, reference, axis, .. } => SketchConstraint::Distance {
                reference: reference.unwrap_or(false),
                axis: axis.unwrap_or_default(),
                id,
                a: a.to_point_ref(),
                b: b.to_point_ref(),
                value: *value,
                enabled: enabled.unwrap_or(true),
            },
            Self::Angle { a, b, value_deg, enabled, reference, .. } => SketchConstraint::Angle {
                reference: reference.unwrap_or(false),
                id,
                a: a.clone(),
                b: b.clone(),
                value: value_deg.to_radians(),
                enabled: enabled.unwrap_or(true),
            },
            Self::Radius { circle, value, enabled, reference, .. } => SketchConstraint::Radius {
                reference: reference.unwrap_or(false),
                id,
                circle: circle.clone(),
                value: *value,
                enabled: enabled.unwrap_or(true),
            },
        }
    }
}

fn check_mm(value: f64) -> Result<(), ApiError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(ApiError::new(Code::Schema, "尺寸 value 必須是大於 0 的 mm 數值"));
    }
    Ok(())
}

fn check_deg(value_deg: f64) -> Result<(), ApiError> {
    if !value_deg.is_finite() || !(0.0..=180.0).contains(&value_deg) {
        return Err(ApiError::new(Code::Schema, "角度 value_deg 必須在 0 到 180 度之間"));
    }
    Ok(())
}

/// 草圖必須是最上層物件且真的是草圖。群組內／找不到沿用 `require_top` 的訊息。
fn top_sketch<'a>(doc: &'a Doc, sketch_id: &str) -> Result<&'a SketchNode, ApiError> {
    require_top(doc, std::slice::from_ref(&sketch_id.to_owned()))?;
    match doc.get(sketch_id) {
        Some(SceneNode::Sketch(sk)) => Ok(sk),
        _ => Err(ApiError::new(Code::Op, format!("物件 {sketch_id} 不是草圖，不能操作約束"))
            .with_hint("先用 info 查目前的 id")),
    }
}

fn entity_id(e: &SketchEntity) -> &str {
    match e {
        SketchEntity::Line { id, .. }
        | SketchEntity::Circle { id, .. }
        | SketchEntity::Arc { id, .. }
        | SketchEntity::Ellipse { id, .. }
        | SketchEntity::Spline { id, .. } => id,
    }
}

/// 文件內已占用的 id：節點（任何深度）、零件庫、孔規格、孔。
/// 約束 id 不可撞這些，否則 `run` 的 created／別名會分不清指哪個。
/// 其他草圖的約束 id 不算占用（約束 id 本來就是每張草圖各自的命名空間）。
fn reserved_ids(doc: &Doc) -> HashSet<String> {
    fn walk(n: &SceneNode, out: &mut HashSet<String>) {
        out.insert(n.id().to_owned());
        match n {
            SceneNode::Group(g) => {
                for c in &g.children {
                    walk(c, out);
                }
            }
            SceneNode::Assembly(a) => {
                for inst in &a.instances {
                    out.insert(inst.id.clone());
                    for h in &inst.holes {
                        out.insert(h.id.clone());
                    }
                }
            }
            SceneNode::Instance(i) => {
                for h in &i.holes {
                    out.insert(h.id.clone());
                }
            }
            SceneNode::Solid(_) | SceneNode::Sketch(_) => {}
        }
    }
    let mut out = HashSet::new();
    for n in &doc.nodes {
        walk(n, &mut out);
    }
    for p in &doc.part_library.parts {
        out.insert(p.part_id.clone());
    }
    for s in &doc.hole_specs {
        out.insert(s.id.clone());
    }
    out
}

/// 檢查約束引用的圖元都存在，並決定新約束的 id（給了就檢查有沒有撞，沒給就自動產生）。
fn new_constraint_id(session: &Session, sketch_id: &str, spec: &ConstraintSpec) -> Result<String, ApiError> {
    spec.check_values()?;
    let id = {
        let sk = top_sketch(&session.doc, sketch_id)?;
        let entity_ids: HashSet<&str> = sk.entities.iter().map(entity_id).collect();
        for entity in spec.referenced_entities() {
            if !entity_ids.contains(entity) {
                return Err(ApiError::new(
                    Code::NotFound,
                    format!("草圖 {sketch_id} 裡找不到圖元 {entity}"),
                )
                .with_hint("先用 info 查草圖的 entities id"));
            }
        }
        let mut taken = reserved_ids(&session.doc);
        for c in &sk.constraints {
            taken.insert(c.id().to_owned());
        }
        match spec.given_id() {
            Some(given) => {
                let given = given.trim();
                if given.is_empty() {
                    return Err(ApiError::new(Code::Schema, "約束 id 不能是空白"));
                }
                if taken.contains(given) {
                    return Err(ApiError::new(
                        Code::Conflict,
                        format!("約束 id {given} 已被使用，請換一個或省略 id 自動產生"),
                    ));
                }
                given.to_owned()
            }
            None => {
                let mut n = 1u64;
                while taken.contains(&format!("c_{n}")) {
                    n += 1;
                }
                format!("c_{n}")
            }
        }
    };
    Ok(id)
}

pub fn add_constraint(
    session: &mut Session,
    kernel: &mut Kernel,
    sketch_id: &str,
    spec: &ConstraintSpec,
) -> Result<String, ApiError> {
    let id = new_constraint_id(session, sketch_id, spec)?;
    // 加約束會求解並可能移動圖元：走 run_checked（preview 對草圖沒有實體可驗，
    // 幾何核心那步是空轉，但 preview 本身會先在副本上執行一次，失敗不留殘留）。
    run_checked(
        session,
        kernel,
        Command::AddConstraint { sketch_id: sketch_id.to_owned(), constraint: spec.to_constraint(id) },
    )
}

/// 加上圖形看得出來的約束；`tolerance` 是端點相接的判斷距離（mm）。
pub fn auto_constrain(
    session: &mut Session,
    kernel: &mut Kernel,
    sketch_id: &str,
    tolerance: Option<f64>,
) -> Result<String, ApiError> {
    top_sketch(&session.doc, sketch_id)?;
    let tolerance = tolerance.unwrap_or(geom::sketch_auto::DEFAULT_AUTO_TOLERANCE);
    run_checked(session, kernel, Command::AutoConstrain { sketch_id: sketch_id.to_owned(), tolerance })
}

/// 過度約束時「改用新的」：先停用 `disable` 那幾條，再加新約束（單筆復原）。
pub fn add_constraint_replacing(
    session: &mut Session,
    kernel: &mut Kernel,
    sketch_id: &str,
    spec: &ConstraintSpec,
    disable: &[String],
) -> Result<String, ApiError> {
    let id = new_constraint_id(session, sketch_id, spec)?;
    run_checked(
        session,
        kernel,
        Command::AddConstraintReplacing {
            sketch_id: sketch_id.to_owned(),
            constraint: spec.to_constraint(id),
            disable: disable.to_vec(),
        },
    )
}

/// 尺寸約束在「驅動」與「參考（只顯示，不驅動）」之間切換。
pub fn set_constraint_reference(
    session: &mut Session,
    kernel: &mut Kernel,
    sketch_id: &str,
    constraint_id: &str,
    reference: bool,
) -> Result<String, ApiError> {
    top_sketch(&session.doc, sketch_id)?;
    run_checked(
        session,
        kernel,
        Command::SetConstraintReference {
            sketch_id: sketch_id.to_owned(),
            constraint_id: constraint_id.to_owned(),
            reference,
        },
    )
}

pub fn remove_constraint(
    session: &mut Session,
    sketch_id: &str,
    constraint_id: &str,
) -> Result<String, ApiError> {
    top_sketch(&session.doc, sketch_id)?;
    // 刪約束不動圖元、不重解，直接 execute；找不到約束由 session 報錯。
    session
        .execute(Command::RemoveConstraint {
            sketch_id: sketch_id.to_owned(),
            constraint_id: constraint_id.to_owned(),
        })
        .map_err(|e| ApiError::new(Code::Op, e))
}

pub fn update_dimension(
    session: &mut Session,
    kernel: &mut Kernel,
    sketch_id: &str,
    constraint_id: &str,
    value: Option<f64>,
    value_deg: Option<f64>,
) -> Result<String, ApiError> {
    let (value, value_deg) = match (value, value_deg) {
        (Some(v), None) => {
            check_mm(v)?;
            (Some(v), None)
        }
        (None, Some(d)) => {
            check_deg(d)?;
            (None, Some(d))
        }
        _ => {
            return Err(ApiError::new(
                Code::Schema,
                "value 與 value_deg 只能給一個：距離／半徑用 value（mm），角度用 value_deg（度）",
            ));
        }
    };
    // 先查約束種類決定用哪個欄位；查不到約束就把值透傳給 session 報錯，
    // 不是尺寸約束也讓 session 報錯（訊息與 GUI 路徑一致）。
    let session_value = {
        let sk = top_sketch(&session.doc, sketch_id)?;
        match sk.constraints.iter().find(|c| c.id() == constraint_id) {
            Some(SketchConstraint::Distance { .. } | SketchConstraint::Radius { .. }) => {
                value.ok_or_else(|| {
                    ApiError::new(Code::Schema, "這是距離／半徑約束，請用 value（mm），不要用 value_deg")
                })?
            }
            Some(SketchConstraint::Angle { .. }) => value_deg
                .map(f64::to_radians)
                .ok_or_else(|| ApiError::new(Code::Schema, "這是角度約束，請用 value_deg（度），不要用 value"))?,
            _ => value.unwrap_or_else(|| value_deg.unwrap_or_default().to_radians()),
        }
    };
    run_checked(
        session,
        kernel,
        Command::UpdateDimension {
            sketch_id: sketch_id.to_owned(),
            constraint_id: constraint_id.to_owned(),
            value: session_value,
        },
    )
}

pub fn stretch_sketch_edge(
    session: &mut Session,
    kernel: &mut Kernel,
    sketch_id: &str,
    edge_id: &str,
    length: f64,
    moving: Option<EndPointSpec>,
) -> Result<String, ApiError> {
    check_mm(length)?;
    let sk = top_sketch(&session.doc, sketch_id)?;
    if !sk.entities.iter().any(|e| entity_id(e) == edge_id) {
        return Err(ApiError::new(
            Code::NotFound,
            format!("草圖 {sketch_id} 裡找不到圖元 {edge_id}"),
        )
        .with_hint("先用 info 查草圖的 entities id"));
    }
    let moving = match moving {
        Some(EndPointSpec::Start) => EndPoint::Start,
        Some(EndPointSpec::Center) => {
            return Err(ApiError::new(
                Code::Schema,
                "moving 只能是 start 或 end（省略＝end，起點固定）",
            ));
        }
        _ => EndPoint::End,
    };
    run_checked(
        session,
        kernel,
        Command::StretchSketchEdge {
            sketch_id: sketch_id.to_owned(),
            entity_id: edge_id.to_owned(),
            length,
            moving,
        },
    )
}

pub fn move_sketch_point(
    session: &mut Session,
    kernel: &mut Kernel,
    sketch_id: &str,
    point: &PointRefSpec,
    to: [f64; 2],
) -> Result<String, ApiError> {
    if !to.iter().all(|v| v.is_finite()) {
        return Err(ApiError::new(Code::Schema, "to 必須是有限的 [x, y] 座標"));
    }
    let sk = top_sketch(&session.doc, sketch_id)?;
    if !sk.entities.iter().any(|e| entity_id(e) == point.entity) {
        return Err(ApiError::new(
            Code::NotFound,
            format!("草圖 {sketch_id} 裡找不到圖元 {}", point.entity),
        )
        .with_hint("先用 info 查草圖的 entities id"));
    }
    run_checked(
        session,
        kernel,
        Command::MoveSketchPoint {
            sketch_id: sketch_id.to_owned(),
            point: point.to_point_ref(),
            to,
        },
    )
}

pub fn set_constraint_enabled(
    session: &mut Session,
    kernel: &mut Kernel,
    sketch_id: &str,
    constraint_id: &str,
    enabled: bool,
) -> Result<String, ApiError> {
    top_sketch(&session.doc, sketch_id)?;
    // 重新啟用會求解並可能移動圖元，走 run_checked；找不到約束由 session 報錯。
    run_checked(
        session,
        kernel,
        Command::SetConstraintEnabled {
            sketch_id: sketch_id.to_owned(),
            constraint_id: constraint_id.to_owned(),
            enabled,
        },
    )
}

#[cfg(test)]
mod tests {
    use crate::args::{InfoArgs, RunArgs};
    use crate::{project, test_dir, Api, ApiResult, Code, Paths};
    use serde_json::{json, Value};
    use std::path::Path;

    fn new_project(dir: &Path) {
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
    }

    fn run_on(dir: &Path, ops: Vec<Value>, out: &str) -> ApiResult {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.run(&RunArgs { file: "p.d123".into(), ops, out: Some(out.into()), ..Default::default() })
    }

    fn info_of(dir: &Path, file: &str) -> Value {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.info(&InfoArgs { file: file.into() }).unwrap()
    }

    /// 一條斜線 e_1 與一個圓 e_2 的草圖，別名 s。
    fn sketch_op() -> Value {
        json!({
            "op": "add_sketch",
            "entities": [
                {"type": "line", "a": [0, 0], "b": [10, 2]},
                {"type": "circle", "c": [20, 0], "r": 3}
            ],
            "as": "s"
        })
    }

    #[test]
    fn 約束全流程_加水平_停用_啟用_改半徑_刪約束() {
        let dir = test_dir("sketch-constraint-flow");
        new_project(&dir);
        let ops = vec![
            sketch_op(),
            // 水平約束：自動 id 進 created、可用 as 綁定
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "horizontal", "line": "e_1"}, "as": "h"}),
            // 半徑約束（指定 id），把半徑驅動到 4
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "radius", "id": "rad", "circle": "e_2", "value": 4}}),
            // 用別名停用再啟用水平約束（*_id 欄位的別名替換）
            json!({"op": "set_constraint_enabled", "sketch_id": "$s", "constraint_id": "$h", "enabled": false}),
            json!({"op": "set_constraint_enabled", "sketch_id": "$s", "constraint_id": "$h", "enabled": true}),
            // 改半徑尺寸 4 -> 6
            json!({"op": "update_dimension", "sketch_id": "$s", "constraint_id": "rad", "value": 6}),
            // 刪水平約束
            json!({"op": "remove_constraint", "sketch_id": "$s", "constraint_id": "$h"}),
        ];
        let v = run_on(&dir, ops, "out.d123").unwrap();
        let results = v["results"].as_array().unwrap();
        let h_id = v["aliases"]["h"][0].as_str().unwrap().to_owned();
        assert_eq!(h_id, "c_1", "自動產生的約束 id");
        assert_eq!(results[1]["created"], json!(["c_1"]));
        assert_eq!(results[2]["created"], json!(["rad"]));
        // 刪約束不進 removed（節點語義），草圖節點進 modified
        assert_eq!(results[6]["removed"], json!([]));
        assert_eq!(results[6]["modified"].as_array().unwrap().len(), 1);

        // info 揭露：只剩半徑約束，圓半徑被驅動到 6，線已被水平約束拉平
        let info = info_of(&dir, "out.d123");
        let sketch = &info["objects"][0];
        assert_eq!(sketch["type"], "sketch");
        let entities = sketch["entities"].as_array().unwrap();
        assert_eq!(entities[0]["id"], "e_1");
        assert_eq!(entities[0]["type"], "line");
        assert_eq!(entities[0]["a"][1], entities[0]["b"][1], "水平約束後兩端同高");
        assert_eq!(entities[1]["type"], "circle");
        assert!((entities[1]["r"].as_f64().unwrap() - 6.0).abs() < 1e-9);
        let constraints = sketch["constraints"].as_array().unwrap();
        assert_eq!(constraints.len(), 1);
        assert_eq!(constraints[0]["id"], "rad");
        assert_eq!(constraints[0]["type"], "radius");
        assert_eq!(constraints[0]["circle"], "e_2");
        assert_eq!(constraints[0]["value"], 6.0);
        assert_eq!(constraints[0]["enabled"], true);

        // 重載檔案驗 doc 狀態
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        let sk = match &loaded.session.doc.nodes[0] {
            doc::SceneNode::Sketch(sk) => sk,
            other => panic!("應是草圖，實際 {other:?}"),
        };
        assert_eq!(sk.constraints.len(), 1);
        assert_eq!(sk.constraints[0].id(), "rad");
    }

    #[test]
    fn 角度約束用_value_deg_加與改() {
        let dir = test_dir("sketch-angle");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_sketch", "entities": [
                {"type": "line", "a": [0, 0], "b": [10, 0]},
                {"type": "line", "a": [0, 0], "b": [10, 10]}
            ], "as": "s"}),
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "angle", "id": "ang", "a": "e_1", "b": "e_2", "value_deg": 45},
                   "as": "ang_alias"}),
            json!({"op": "update_dimension", "sketch_id": "$s", "constraint_id": "$ang_alias", "value_deg": 90}),
        ];
        let v = run_on(&dir, ops, "out.d123").unwrap();
        assert_eq!(v["aliases"]["ang_alias"][0], "ang");
        let info = info_of(&dir, "out.d123");
        let c = &info["objects"][0]["constraints"][0];
        assert_eq!(c["type"], "angle");
        assert!((c["value_deg"].as_f64().unwrap() - 90.0).abs() < 1e-9, "info 角度用度：{c}");
    }

    #[test]
    fn update_dimension_value_與_value_deg_給錯回_schema() {
        let dir = test_dir("sketch-dim-schema");
        new_project(&dir);
        let base = vec![
            sketch_op(),
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "radius", "id": "rad", "circle": "e_2", "value": 4}}),
        ];
        // 兩個都給
        let mut ops = base.clone();
        ops.push(json!({"op": "update_dimension", "sketch_id": "$s", "constraint_id": "rad",
                        "value": 5, "value_deg": 30}));
        let err = run_on(&dir, ops, "a.d123").unwrap_err();
        assert_eq!(err.code, Code::Schema);
        assert_eq!(err.op_index, Some(2));
        // 都不給
        let mut ops = base.clone();
        ops.push(json!({"op": "update_dimension", "sketch_id": "$s", "constraint_id": "rad"}));
        assert_eq!(run_on(&dir, ops, "b.d123").unwrap_err().code, Code::Schema);
        // 半徑約束給 value_deg
        let mut ops = base.clone();
        ops.push(json!({"op": "update_dimension", "sketch_id": "$s", "constraint_id": "rad", "value_deg": 30}));
        assert_eq!(run_on(&dir, ops, "c.d123").unwrap_err().code, Code::Schema);
        // value 不大於 0
        let mut ops = base;
        ops.push(json!({"op": "update_dimension", "sketch_id": "$s", "constraint_id": "rad", "value": 0}));
        assert_eq!(run_on(&dir, ops, "d.d123").unwrap_err().code, Code::Schema);
        assert!(!dir.join("a.d123").exists());
    }

    #[test]
    fn 邊長拉伸與端點移動_op() {
        let dir = test_dir("sketch-stretch");
        new_project(&dir);
        let ops = vec![
            json!({
                "op": "add_sketch",
                "entities": [
                    {"type": "line", "a": [0, 0], "b": [10, 0]},
                    {"type": "line", "a": [10, 0], "b": [10, 5]}
                ],
                "as": "s"
            }),
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "coincident",
                                  "a": {"entity": "e_1", "point": "end"},
                                  "b": {"entity": "e_2", "point": "start"}}}),
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "distance", "id": "len",
                                  "a": {"entity": "e_1", "point": "start"},
                                  "b": {"entity": "e_1", "point": "end"},
                                  "value": 10}}),
            // 輸入邊長 16：尺寸約束同步改值、相鄰邊跟著
            json!({"op": "stretch_sketch_edge", "sketch_id": "$s",
                   "entity_id": "e_1", "length": 16}),
            // 拖端點到 (16,3)
            json!({"op": "move_sketch_point", "sketch_id": "$s",
                   "point": {"entity": "e_1", "point": "end"}, "to": [16, 3]}),
        ];
        run_on(&dir, ops, "out.d123").unwrap();
        let info = info_of(&dir, "out.d123");
        let sketch = &info["objects"][0];
        let entities = sketch["entities"].as_array().unwrap();
        assert_eq!(entities[0]["b"], json!([16.0, 3.0]));
        assert_eq!(entities[1]["a"], json!([16.0, 3.0]));
        assert!((entities[0]["length"].as_f64().unwrap() - 16.0).abs() < 1e-6);
        let constraints = sketch["constraints"].as_array().unwrap();
        let len_c = constraints.iter().find(|c| c["id"] == "len").unwrap();
        assert_eq!(len_c["value"], 16.0, "尺寸約束同步新邊長");
        // 無效邊長回 schema
        let err = run_on(
            &dir,
            vec![
                sketch_op(),
                json!({"op": "stretch_sketch_edge", "sketch_id": "$s",
                       "entity_id": "e_1", "length": 0}),
            ],
            "bad.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::Schema);
    }

    #[test]
    fn 加衝突約束整批不寫檔() {
        let dir = test_dir("sketch-conflict");
        new_project(&dir);
        let ops = vec![
            sketch_op(),
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "radius", "id": "r1", "circle": "e_2", "value": 4}}),
            // 同一圓第二條不同半徑：跟現有約束打架
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "radius", "id": "r2", "circle": "e_2", "value": 5}}),
        ];
        let err = run_on(&dir, ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::Op);
        assert_eq!(err.op_index, Some(2));
        assert!(!dir.join("out.d123").exists(), "失敗整批不寫檔");
    }

    #[test]
    fn 群組內草圖加約束失敗且訊息清楚() {
        let dir = test_dir("sketch-in-group");
        new_project(&dir);
        // 先建草圖與方塊、群組起來，存成 mid.d123；再對群組內的草圖加約束
        let setup = vec![
            sketch_op(),
            json!({"op": "add_prim", "kind": "box", "as": "b"}),
            json!({"op": "group", "ids": ["$s", "$b"]}),
        ];
        let v = run_on(&dir, setup, "mid.d123").unwrap();
        let sketch_id = v["aliases"]["s"][0].as_str().unwrap().to_owned();

        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let err = api
            .run(&RunArgs {
                file: "mid.d123".into(),
                ops: vec![json!({"op": "add_constraint", "sketch_id": sketch_id,
                                  "constraint": {"type": "horizontal", "line": "e_1"}})],
                out: Some("out.d123".into()),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        assert!(err.message.contains("在群組內"), "訊息應說明在群組內：{}", err.message);
        assert!(!dir.join("out.d123").exists());
    }

    #[test]
    fn 約束參照不存在圖元回_not_found_且不寫檔() {
        let dir = test_dir("sketch-missing-entity");
        new_project(&dir);
        let ops = vec![
            sketch_op(),
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "horizontal", "line": "e_99"}}),
        ];
        let err = run_on(&dir, ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        assert_eq!(err.op_index, Some(1));
        assert!(!dir.join("out.d123").exists());
    }

    #[test]
    fn point_on_line_與_coincident_的_snake_case_type_可解析() {
        let dir = test_dir("sketch-point-types");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_sketch", "entities": [
                {"type": "line", "a": [0, 0], "b": [10, 0]},
                {"type": "line", "a": [10, 0], "b": [10, 10]},
                {"type": "circle", "c": [5, 0], "r": 2}
            ], "as": "s"}),
            json!({"op": "add_constraint", "sketch_id": "$s", "constraint": {
                "type": "coincident",
                "a": {"entity": "e_1", "point": "end"},
                "b": {"entity": "e_2", "point": "start"}}}),
            json!({"op": "add_constraint", "sketch_id": "$s", "constraint": {
                "type": "point_on_line",
                "point": {"entity": "e_3", "point": "center"},
                "line": "e_1"}}),
        ];
        let v = run_on(&dir, ops, "out.d123").unwrap();
        let results = v["results"].as_array().unwrap();
        assert_eq!(results[1]["created"], json!(["c_1"]));
        assert_eq!(results[2]["created"], json!(["c_2"]));
        let info = info_of(&dir, "out.d123");
        let constraints = info["objects"][0]["constraints"].as_array().unwrap();
        assert_eq!(constraints[0]["type"], "coincident");
        assert_eq!(constraints[0]["a"], json!({"entity": "e_1", "point": "end"}));
        assert_eq!(constraints[1]["type"], "point_on_line");
        assert_eq!(constraints[1]["point"], json!({"entity": "e_3", "point": "center"}));
        assert_eq!(constraints[1]["line"], "e_1");
    }
}
