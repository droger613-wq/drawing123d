//! 操作的 JSON 形式與共用的檢查。每個操作最後都經 `Session`，先驗算幾何核心再提交。

pub mod anim;
pub mod assembly;
pub mod combine;
pub mod create;
pub mod extra;
pub mod feature;
pub mod freeform;
pub mod holes;
pub mod import;
pub mod manage;
pub mod modeling;
#[cfg(test)]
mod new_ops_tests;
pub mod shared_holes;
 pub mod sketch;

use crate::selector::{EdgePick, FaceOne, FacePick};
use crate::{ApiError, Code};
use doc::{AssemblyNode, Doc, HoleSpec, HoleTarget, PartLibraryEntry, SceneNode};
use geom::{Axis3D, PrimKind, SketchEntity};
use kernel_api::GeometryKernel;
use serde::Deserialize;
use session::{Command, Session};
use std::collections::BTreeMap;

fn default_subsurf_levels() -> u32 { 1 }

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    AddPrim {
        kind: PrimKind,
        #[serde(default)]
        params: BTreeMap<String, f64>,
        #[serde(default)]
        pos: [f64; 3],
        #[serde(default)]
        rot_deg: [f64; 3],
    },
    Translate { ids: Vec<String>, delta: [f64; 3] },
    Rotate { ids: Vec<String>, axis: AxisSpec, angle_deg: f64, #[serde(default)] pivot: [f64; 3] },
    Scale { ids: Vec<String>, factor: Factor, pivot: Option<[f64; 3]> },
    SetTransform { id: String, pos: Option<[f64; 3]>, rot_deg: Option<[f64; 3]>, scale: Option<[f64; 3]> },
    SetParams { id: String, params: BTreeMap<String, f64> },
    SetColor { ids: Vec<String>, color: String },
    SetHidden { ids: Vec<String>, hidden: bool },
    Rename { id: String, name: String },
    Delete { ids: Vec<String> },
    Group { ids: Vec<String> },
    Ungroup { id: String },
    Duplicate { ids: Vec<String> },
    AddFace {
        kind: FaceKind,
        #[serde(default)]
        params: BTreeMap<String, f64>,
        #[serde(default)]
        pos: [f64; 3],
        #[serde(default)]
        rot_deg: [f64; 3],
        host: Option<String>,
    },
    AddSketch {
        entities: Vec<EntitySpec>,
        #[serde(default)]
        pos: [f64; 3],
        #[serde(default)]
        rot_deg: [f64; 3],
        host: Option<String>,
        name: Option<String>,
    },
    Extrude {
        sketch: String,
        dist: f64,
        #[serde(default)]
        draft_deg: f64,
        #[serde(default)]
        mode: Mode,
        point: Option<[f64; 2]>,
    },
    Revolve {
        sketch: String,
        axis: RevolveAxis,
        angle_deg: Option<f64>,
        #[serde(default)]
        mode: Mode,
        point: Option<[f64; 2]>,
    },
    Boolean { kind: geom::BoolOp, ids: Vec<String> },
    Pattern { ids: Vec<String>, pattern: combine::PatternSpec },
    Align { ids: Vec<String>, axis: AxisName, mode: combine::AlignTo },
    Import { path: String, #[serde(default)] unit: Option<String> },
    ConvertMesh { #[serde(default)] ids: Vec<String>, #[serde(default)] mode: import::ConvertMode },
    Fillet { id: String, edges: EdgePick, r: f64 },
    Chamfer { id: String, edges: EdgePick, d: f64 },
    Shell {
        id: String,
        faces: FacePick,
        thickness: f64,
        #[serde(default)]
        dir: Dir,
    },
    MeshDecimate {
        id: String,
        #[serde(default)]
        target_faces: Option<usize>,
        #[serde(default)]
        ratio: Option<f64>,
    },
    MeshShell {
        id: String,
        thickness: f64,
        #[serde(default)]
        open_top: bool,
    },
    MeshBevel { id: String, width: f64 },
    MeshSubsurf {
        id: String,
        #[serde(default = "default_subsurf_levels")]
        levels: u32,
    },
    FaceExtrude {
        id: String,
        face: FaceOne,
        dist: f64,
        #[serde(default)]
        draft_deg: f64,
        #[serde(default)]
        mode: Mode,
    },
    AddConstraint { sketch_id: String, constraint: sketch::ConstraintSpec },
    RemoveConstraint { sketch_id: String, constraint_id: String },
    UpdateDimension {
        sketch_id: String,
        constraint_id: String,
        value: Option<f64>,
        value_deg: Option<f64>,
    },
    SetConstraintEnabled { sketch_id: String, constraint_id: String, enabled: bool },
    /// 草圖邊長拉伸：沿邊方向改邊長，`moving` 省略＝終點移動、起點固定；
    /// 邊上有啟用的距離尺寸約束時同步改值。
    StretchSketchEdge {
        sketch_id: String,
        entity_id: String,
        length: f64,
        #[serde(default)]
        moving: Option<sketch::EndPointSpec>,
    },
    /// 草圖端點移動：把端點移到 `to`（草圖局部座標）並即時求解。
    MoveSketchPoint { sketch_id: String, point: sketch::PointRefSpec, to: [f64; 2] },
    /// 草圖智慧縮放（v0.21.1）：factor 一個數等比或 [fx, fy] 非等比，
    /// offset 是草圖局部座標位移（省略 = 繞草圖原點縮放）。
    SketchSmartScale {
        sketch_id: String,
        factor: SketchFactor,
        #[serde(default)]
        offset: [f64; 2],
    },
    ImportAssembly { path: String },
    ReimportAssembly { id: String, path: String },
    SetInstanceHidden { assembly_id: String, instance_id: String, hidden: bool },
    AddPartToLibrary { assembly_id: String, proto_id: u32, name: String },
    AddSolidToLibrary { id: String, name: String },
    RenamePart { part_id: String, name: String },
    SetPartColor { part_id: String, color: Option<String> },
    DeletePart { part_id: String },
    AddInstance {
        part_id: String,
        pos: Option<[f64; 3]>,
        rot_deg: Option<[f64; 3]>,
        scale: Option<[f64; 3]>,
    },
    ReimportPart { part_id: String, path: String, proto_id: u32 },
    SetExplode { percent: f64 },
    SetExplodeOverride {
        assembly_id: Option<String>,
        instance_id: String,
        dir: Option<[f64; 3]>,
        dist: Option<f64>,
    },
    AddHoleSpec {
        name: Option<String>,
        preset: Option<String>,
        diameter: Option<f64>,
        thread: Option<String>,
        pitch: Option<f64>,
        depth: Option<f64>,
        countersink: Option<holes::CountersinkSpec>,
        /// 牙型圈數上限；省略＝自動（依需要牙長÷螺距算建議圈數）
        #[serde(default)]
        max_turns: Option<f64>,
        /// 牙型 `"triangle"`／`"trapezoid"`（與實體螺紋對齊）；
        /// 省略用 preset 牙型（客製省略依標示推導）
        #[serde(default)]
        profile: Option<String>,
        /// 左旋；省略＝右旋
        #[serde(default)]
        left_hand: Option<bool>,
    },
    UpdateHoleSpec {
        spec_id: String,
        name: String,
        preset: Option<String>,
        diameter: Option<f64>,
        thread: Option<String>,
        pitch: Option<f64>,
        depth: Option<f64>,
        countersink: Option<holes::CountersinkSpec>,
        /// 牙型圈數上限；省略＝自動（整份取代，省略即清除自訂值）
        #[serde(default)]
        max_turns: Option<f64>,
        /// 牙型 `"triangle"`／`"trapezoid"`；省略用 preset 牙型
        /// （整份取代，客製省略依標示推導）
        #[serde(default)]
        profile: Option<String>,
        /// 左旋；省略＝右旋（整份取代）
        #[serde(default)]
        left_hand: Option<bool>,
    },
    DeleteHoleSpec { spec_id: String },
    AddHole {
        #[serde(default)]
        solid_id: Option<String>,
        assembly_id: Option<String>,
        #[serde(default)]
        instance_id: Option<String>,
        position: [f64; 3],
        direction: [f64; 3],
        spec_id: String,
        /// 這顆孔的深度選擇：`through: true` 貫穿、`depth` 盲孔深；
        /// 兩者都省略用規格深度（舊腳本行為）。
        #[serde(default)]
        through: Option<bool>,
        #[serde(default)]
        depth: Option<f64>,
    },
    DeleteHole {
        #[serde(default)]
        solid_id: Option<String>,
        assembly_id: Option<String>,
        #[serde(default)]
        instance_id: Option<String>,
        hole_id: String,
    },
    SetHoleSpec {
        #[serde(default)]
        solid_id: Option<String>,
        assembly_id: Option<String>,
        #[serde(default)]
        instance_id: Option<String>,
        hole_id: String,
        spec_id: String,
    },
    ReplaceHoleSpec {
        from_spec_id: String,
        to_spec_id: String,
        scope: Option<holes::ScopeSpec>,
    },
    CaptureSharedHole { node_id: String, name: String },
    RenameSharedHole { shared_id: String, name: String },
    DeleteSharedHole { shared_id: String },
    ApplySharedHole {
        solid_id: Option<String>,
        assembly_id: Option<String>,
        instance_id: Option<String>,
        shared_id: String,
        position: [f64; 3],
        direction: [f64; 3],
        x_dir: Option<[f64; 3]>,
        depth: Option<f64>,
    },
    DeleteSharedHoleUse {
        solid_id: Option<String>,
        assembly_id: Option<String>,
        instance_id: Option<String>,
        hole_id: String,
    },
    UpdateSharedHole { shared_id: String, entities: Vec<EntitySpec> },
    /// 自由曲面：放樣、旋轉成形、掃掠（v0.25.1）。
    Nurbs {
        kind: freeform::NurbsKind,
        sketch_ids: Vec<String>,
        angle_deg: Option<f64>,
        #[serde(default)]
        axis: freeform::SketchAxis,
        capped: Option<bool>,
    },
    SetNurbsPoints { id: String, points: Vec<freeform::PointEdit> },
    SnapFace {
        id: String,
        from_point: [f64; 3],
        from_normal: [f64; 3],
        to_point: [f64; 3],
        to_normal: [f64; 3],
    },
    SmartScale {
        id: String,
        factor: Factor,
        #[serde(default)]
        offset: [f64; 3],
    },
    TextExtrude {
        text: String,
        size: Option<f64>,
        dist: f64,
        #[serde(default)]
        angle_deg: f64,
        #[serde(default)]
        pos: [f64; 3],
        #[serde(default)]
        rot_deg: [f64; 3],
        host: Option<String>,
        #[serde(default)]
        mode: Mode,
    },
    FaceToSketch { id: String },
    EdgeTweak {
        id: String,
        #[serde(default)]
        edges: EdgePick,
        #[serde(default)]
        points: Vec<[f64; 3]>,
        delta: [f64; 3],
    },
    SetMaterial {
        ids: Vec<String>,
        preset: String,
        #[serde(default)]
        overlay: bool,
        color: Option<String>,
    },
    ShowAll {},
    SetSketchEntities { id: String, entities: Vec<EntitySpec> },
    SetExplodeObjects { ids: Vec<String>, percent: f64 },
    AddAnnotation { annotation: doc::annot::AnnotationKind },
    RemoveAnnotation { id: String },
    ClearAnnotations {},
    SetConstraintReference { sketch_id: String, constraint_id: String, reference: bool },
    AddConstraintReplacing {
        sketch_id: String,
        constraint: sketch::ConstraintSpec,
        #[serde(default)]
        disable_ids: Vec<String>,
    },
    /// 動畫段落（0.32.0）：建立空段落，`created` 帶段落 id。
    AnimClipAdd {
        name: String,
        loop_mode: Option<geom::anim::LoopMode>,
        export_repeats: Option<u32>,
    },
    /// 在段落最後加入一筆動作（move、rotate、scale、pose、dwell）。
    AnimActionAdd {
        clip_id: String,
        motion: geom::anim::ActionKind,
        #[serde(default)]
        targets: Vec<anim::TargetSpec>,
        name: Option<String>,
        frame: Option<geom::anim::RefFrame>,
        duration: Option<f64>,
        start: Option<geom::anim::StartRule>,
        delay: Option<f64>,
        easing: Option<geom::anim::Easing>,
        #[serde(default)]
        reversed: bool,
    },
    /// 修改一筆動作（含合併動作裡的子動作）；沒給的欄位不變。
    AnimActionEdit {
        clip_id: String,
        action_id: String,
        name: Option<String>,
        targets: Option<Vec<anim::TargetSpec>>,
        motion: Option<geom::anim::ActionKind>,
        frame: Option<geom::anim::RefFrame>,
        duration: Option<f64>,
        start: Option<geom::anim::StartRule>,
        delay: Option<f64>,
        easing: Option<geom::anim::Easing>,
        reversed: Option<bool>,
        disabled: Option<bool>,
    },
    AnimActionDelete { clip_id: String, action_ids: Vec<String> },
    /// 調序：移到同一層的 `index`（0 起算）。
    AnimActionMove { clip_id: String, action_id: String, index: usize },
    /// 一筆：翻轉反向；同層連續多筆：整串倒過來。
    AnimActionReverse { clip_id: String, action_ids: Vec<String> },
    /// 複製後貼到段落最後，可換段落與目標。
    AnimActionCopy {
        clip_id: String,
        action_ids: Vec<String>,
        to_clip_id: Option<String>,
        targets: Option<Vec<anim::TargetSpec>>,
    },
    AnimGroup { clip_id: String, action_ids: Vec<String>, name: Option<String> },
    AnimUngroup { clip_id: String, action_id: String },
    AnimClipRename { clip_id: String, name: String },
    AnimClipCopy { clip_id: String, name: Option<String> },
    AnimClipDelete { clip_id: String },
    AnimClipReorder { clip_id: String, index: usize },
    /// 建立反向段落（開門→關門）。
    AnimClipReverse { clip_id: String, name: Option<String> },
    /// 改循環方式、匯出重複次數。
    AnimClipPlay {
        clip_id: String,
        loop_mode: Option<geom::anim::LoopMode>,
        export_repeats: Option<u32>,
    },
    /// 更新動畫起始姿態為目前模型位置。
    AnimClipUpdateStart { clip_id: String },
    /// 爆炸圖轉動畫（或重新產生由爆炸圖產生的動作）。
    AnimFromExplode {
        percent: Option<f64>,
        duration: Option<f64>,
        clip_id: Option<String>,
        name: Option<String>,
        action_id: Option<String>,
    },
    /// 沿路徑移動（M1c）：依序選草圖圖元串成路徑，可跨草圖、跨平面。
    AnimPathAdd {
        clip_id: String,
        targets: Vec<anim::TargetSpec>,
        segments: Vec<anim::PathSegSpec>,
        #[serde(default)]
        auto_extend: bool,
        auto_orient: Option<bool>,
        join_tol: Option<f64>,
        closed_start: Option<f64>,
        base: Option<[f64; 3]>,
        #[serde(default)]
        align_start: bool,
        orient: Option<geom::anim::PathOrient>,
        name: Option<String>,
        duration: Option<f64>,
        start: Option<geom::anim::StartRule>,
        delay: Option<f64>,
        easing: Option<geom::anim::Easing>,
        #[serde(default)]
        reversed: bool,
    },
    /// 把段落在 `t` 秒的姿態寫回模型位置。
    ApplyAnimPose { clip_id: String, t: f64 },
    Undo {},
    Redo {},
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FaceKind {
    Rect,
    Circle,
    Ellipse,
    Polygon,
}

impl FaceKind {
    pub fn to_prim(self) -> geom::face_prim::FacePrimKind {
        use geom::face_prim::FacePrimKind as F;
        match self {
            Self::Rect => F::Rect,
            Self::Circle => F::Circle,
            Self::Ellipse => F::Ellipse,
            Self::Polygon => F::Polygon,
        }
    }
}

/// 布林模式。預設 `auto`：有宿主時依距離正負決定聯集或差集。
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    New,
    Union,
    Cut,
    Common,
}

impl Mode {
    pub fn to_session(self) -> session::FeatureBoolMode {
        use session::FeatureBoolMode as M;
        match self {
            Self::Auto => M::Auto,
            Self::New => M::New,
            Self::Union => M::Union,
            Self::Cut => M::Cut,
            Self::Common => M::Common,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    #[default]
    In,
    Out,
    Both,
}

impl Dir {
    pub fn to_session(self) -> session::ShellDir {
        use session::ShellDir as D;
        match self {
            Self::In => D::In,
            Self::Out => D::Out,
            Self::Both => D::Both,
        }
    }
}

/// 旋轉軸：草圖局部座標只有 x、y 有意義；`"z"` 不接受，請用 `line`。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum RevolveAxis {
    Name(AxisName),
    Line { p: [f64; 3], d: [f64; 3] },
}

impl RevolveAxis {
    pub fn to_axis(self) -> Result<Axis3D, ApiError> {
        match self {
            Self::Name(AxisName::X) => Ok(Axis3D { p: [0.0; 3], d: [1.0, 0.0, 0.0] }),
            Self::Name(AxisName::Y) => Ok(Axis3D { p: [0.0; 3], d: [0.0, 1.0, 0.0] }),
            Self::Name(AxisName::Z) => Err(ApiError::new(Code::Schema, "草圖只有 x、y 有意義，z 軸請用 line 指定")),
            Self::Line { p, d } => {
                if d.iter().all(|c| *c == 0.0) {
                    return Err(ApiError::new(Code::Schema, "旋轉軸的方向不能是零向量"));
                }
                Ok(Axis3D { p, d })
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum EntitySpec {
    Line { a: [f64; 2], b: [f64; 2] },
    Circle { c: [f64; 2], r: f64 },
    Arc { c: [f64; 2], r: f64, a0_deg: f64, a1_deg: f64 },
    Ellipse {
        c: [f64; 2],
        rx: f64,
        ry: f64,
        #[serde(default)]
        rot_deg: f64,
    },
    Spline {
        pts: Vec<[f64; 2]>,
        #[serde(default)]
        closed: bool,
    },
}

/// 草圖的圖元：id 依序產生，角度轉成弧度。
pub fn to_entities(specs: &[EntitySpec]) -> Vec<SketchEntity> {
    let mut seq = 0u64;
    specs
        .iter()
        .map(|s| {
            let id = geom::sketch::new_entity_id(&mut seq);
            match *s {
                EntitySpec::Line { a, b } => SketchEntity::Line { id, a, b },
                EntitySpec::Circle { c, r } => SketchEntity::Circle { id, c, r },
                EntitySpec::Arc { c, r, a0_deg, a1_deg } => SketchEntity::Arc {
                    id,
                    c,
                    r,
                    a0: a0_deg.to_radians(),
                    a1: a1_deg.to_radians(),
                },
                EntitySpec::Ellipse { c, rx, ry, rot_deg } => SketchEntity::Ellipse {
                    id,
                    c,
                    rx,
                    ry,
                    rot: rot_deg.to_radians(),
                },
                EntitySpec::Spline { ref pts, closed } => SketchEntity::Spline { id, pts: pts.clone(), closed },
            }
        })
        .collect()
}

/// 參數鍵名必須在允許的清單內（給 2D 面用）。
pub fn check_keys(allowed: &[&str], params: &BTreeMap<String, f64>, what: &str) -> Result<(), ApiError> {
    for k in params.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(ApiError::new(Code::Schema, format!("參數 {k} 不屬於 {what}"))
                .with_hint(format!("可用的參數：{}", allowed.join("、"))));
        }
    }
    Ok(())
}

/// 實體的網格與世界矩陣（群組累積變換含在內）：選擇器以世界座標
/// 解析，編號對應實體自身幾何的拓撲（與特徵指令套用的編號一致）。
pub fn solid_mesh_world<K: GeometryKernel>(
    session: &Session,
    kernel: &mut K,
    id: &str,
) -> Result<(geom::DisplayMesh, glam::DMat4), ApiError> {
    require_node(&session.doc, id)?;
    let geom = match session.doc.find(id) {
        Some(SceneNode::Solid(s)) => s.geom.clone(),
        _ => return Err(ApiError::new(Code::Op, format!("物件 {id} 不是實體"))),
    };
    let mesh = kernel.mesh(&geom).map_err(|e| ApiError::new(Code::Kernel, e))?.mesh;
    let world = session.doc.world_of(id).unwrap_or(glam::DMat4::IDENTITY);
    Ok((mesh, world))
}

/// 物件存在即可（任何深度）。
pub fn require_node<'a>(doc: &'a doc::Doc, id: &str) -> Result<&'a SceneNode, ApiError> {
    doc.find(id).ok_or_else(|| not_found(id))
}

pub fn not_found_pub(id: &str) -> ApiError {
    not_found(id)
}


#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AxisName {
    X,
    Y,
    Z,
}

/// 旋轉軸：`"x"`、`"y"`、`"z"` 或一個向量。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum AxisSpec {
    Name(AxisName),
    Vector([f64; 3]),
}

impl AxisSpec {
    pub fn vec(self) -> [f64; 3] {
        match self {
            Self::Name(AxisName::X) => [1.0, 0.0, 0.0],
            Self::Name(AxisName::Y) => [0.0, 1.0, 0.0],
            Self::Name(AxisName::Z) => [0.0, 0.0, 1.0],
            Self::Vector(v) => v,
        }
    }
}

/// 倍率：一個數代表三軸等比，或逐軸倍率。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum Factor {
    Uniform(f64),
    Axis([f64; 3]),
}

impl Factor {
    pub fn vec(self) -> [f64; 3] {
        match self {
            Self::Uniform(f) => [f, f, f],
            Self::Axis(v) => v,
        }
    }
}

/// 草圖縮放倍率：一個數代表等比，或 [fx, fy] 非等比。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum SketchFactor {
    Uniform(f64),
    Axis([f64; 2]),
}

impl SketchFactor {
    pub fn vec(self) -> [f64; 2] {
        match self {
            Self::Uniform(f) => [f, f],
            Self::Axis(v) => v,
        }
    }
}

/// 物件必須是最上層物件（`Doc::get` 找得到）。找得到但在群組內，給專門的訊息。
pub fn require_top(doc: &Doc, ids: &[String]) -> Result<(), ApiError> {
    if ids.is_empty() {
        return Err(ApiError::new(Code::Schema, "ids 不能是空的"));
    }
    for id in ids {
        if doc.get(id).is_some() {
            continue;
        }
        if doc.find(id).is_some() {
            return Err(ApiError::new(
                Code::NotFound,
                format!("物件 {id} 在群組內，這個操作只能用在最上層物件"),
            ));
        }
        return Err(not_found(id));
    }
    Ok(())
}

/// 任何深度的物件都可以，找不到就是 `NotFound`。
pub fn require_any(doc: &Doc, id: &str) -> Result<(), ApiError> {
    if doc.find(id).is_some() { Ok(()) } else { Err(not_found(id)) }
}

fn not_found(id: &str) -> ApiError {
    ApiError::new(Code::NotFound, format!("找不到物件：{id}")).with_hint("先用 info 查目前的 id")
}

/// 參數名稱必須是該基本形體認得的；打錯的名字直接報錯，不要默默忽略。
pub fn check_param_keys(kind: PrimKind, params: &BTreeMap<String, f64>) -> Result<(), ApiError> {
    let names = kind.param_names();
    for k in params.keys() {
        if !names.contains(&k.as_str()) {
            return Err(ApiError::new(Code::Schema, format!("參數 {k} 不屬於 {kind:?}"))
                .with_hint(format!("可用的參數：{}", names.join("、"))));
        }
    }
    Ok(())
}

/// 經幾何核心驗算後才提交；核心做不出來時文件完全不變。
/// 預演失敗歸為 `Op`，核心失敗歸為 `Kernel`。
pub fn run_checked<K: GeometryKernel>(session: &mut Session, kernel: &mut K, cmd: Command) -> Result<String, ApiError> {
    let geoms = session.preview_geoms_for(&cmd).map_err(|e| ApiError::new(Code::Op, e))?;
    for g in &geoms {
        kernel.mesh(g).map_err(|e| ApiError::new(Code::Kernel, e))?;
    }
    session.execute(cmd).map_err(|e| ApiError::new(Code::Op, e))
}

/// 顏色格式 `#rrggbb`（與 `set_color` 相同）。
pub fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// 名稱不可空白；回傳去除頭尾空白的名稱。
pub fn check_name(name: &str, what: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::new(Code::Schema, format!("{what}名稱不能是空的")));
    }
    Ok(name.to_owned())
}

/// 組裝節點必須存在（任何深度，含群組內）。
pub fn require_assembly<'a>(doc: &'a Doc, id: &str) -> Result<&'a AssemblyNode, ApiError> {
    doc.assembly(id).ok_or_else(|| {
        ApiError::new(Code::NotFound, format!("找不到組裝：{id}"))
            .with_hint("先用 info 查組裝節點的 id（type 為 assembly）")
    })
}

/// 零件庫零件必須存在。
pub fn require_part<'a>(doc: &'a Doc, part_id: &str) -> Result<&'a PartLibraryEntry, ApiError> {
    doc.part(part_id).ok_or_else(|| {
        ApiError::new(Code::NotFound, format!("找不到零件庫零件：{part_id}"))
            .with_hint("先用 info 查 part_library 的 part_id")
    })
}

/// 孔規格必須存在。
pub fn require_spec<'a>(doc: &'a Doc, spec_id: &str) -> Result<&'a HoleSpec, ApiError> {
    doc.hole_spec(spec_id).ok_or_else(|| {
        ApiError::new(Code::NotFound, format!("找不到孔規格：{spec_id}"))
            .with_hint("先用 info 查 hole_specs 的 id")
    })
}

/// 孔／爆炸覆寫的目標 Instance 必須存在：`assembly_id` 有值時指該組裝內的
/// 實例，沒給時 `instance_id` 是 Instance 節點（任何深度）。
pub fn require_instance_target(
    doc: &Doc,
    assembly_id: Option<&str>,
    instance_id: &str,
) -> Result<(), ApiError> {
    match assembly_id {
        Some(aid) => {
            let asm = require_assembly(doc, aid)?;
            if asm.instances.iter().any(|i| i.id == instance_id) {
                Ok(())
            } else {
                Err(ApiError::new(
                    Code::NotFound,
                    format!("組裝 {aid} 裡找不到實例：{instance_id}"),
                )
                .with_hint("先用 info 查組裝節點的 instances id"))
            }
        }
        None => match doc.find(instance_id) {
            Some(SceneNode::Instance(_)) => Ok(()),
            Some(_) => Err(ApiError::new(
                Code::NotFound,
                format!("物件 {instance_id} 不是 Instance 節點"),
            )
            .with_hint("組裝內的實例要同時給 assembly_id；Instance 節點的 id 用 info 查")),
            None => Err(not_found(instance_id)),
        },
    }
}

/// 解析螺孔宿主：`solid_id`（一般實體）與 `instance_id`（Instance
/// 節點，組裝實例再加 `assembly_id`）恰好給一個（比照共用孔）。
pub fn require_hole_target(
    doc: &Doc,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
) -> Result<HoleTarget, ApiError> {
    match (solid_id, instance_id) {
        (Some(id), None) => match doc.find(id) {
            Some(SceneNode::Solid(_)) => Ok(HoleTarget::Solid(id.to_owned())),
            Some(_) => Err(ApiError::new(
                Code::NotFound,
                format!("物件 {id} 不是一般實體，無法打螺孔"),
            )
            .with_hint("Instance 請改給 instance_id（組裝實例再加 assembly_id）")),
            None => Err(not_found(id)),
        },
        (None, Some(id)) => {
            require_instance_target(doc, assembly_id, id)?;
            Ok(HoleTarget::Instance {
                assembly_id: assembly_id.map(str::to_owned),
                instance_id: id.to_owned(),
            })
        }
        _ => Err(ApiError::new(
            Code::Schema,
            "宿主必須恰好給 solid_id（一般實體）或 instance_id（Instance）其中一個",
        )),
    }
}

/// 目標宿主上的這顆孔必須存在（先驗目標，再驗孔）。
pub fn require_hole(
    doc: &Doc,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
    hole_id: &str,
) -> Result<HoleTarget, ApiError> {
    let target = require_hole_target(doc, solid_id, assembly_id, instance_id)?;
    let holes = doc.holes_for_target(&target).unwrap_or_default();
    if holes.iter().any(|h| h.id == hole_id) {
        Ok(target)
    } else {
        Err(ApiError::new(Code::NotFound, format!("找不到這顆孔：{hole_id}"))
            .with_hint("先用 info 查該宿主的 holes id"))
    }
}
