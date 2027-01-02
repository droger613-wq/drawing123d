//! `Op` 列舉：操作的 JSON 形式（CLI／MCP 共用 schema）。
//! 每個變體最後都經 `Session`，先驗算幾何核心再提交。

use super::spec::{AxisName, AxisSpec, Dir, EntitySpec, FaceKind, Factor, Mode, RevolveAxis, SketchFactor};
use super::{anim, combine, freeform, holes, import, sketch};
use crate::selector::{EdgePick, FaceOne, FacePick};
use geom::PrimKind;
use serde::Deserialize;
use std::collections::BTreeMap;

// 邊界：本檔只定義 JSON schema（變體與欄位），不含執行邏輯；
// 分派在 `manage::apply`，各領域執行在同層子模組。
// `deny_unknown_fields` 讓打錯欄位名直接報錯而非默默忽略，
// 是 CLI／MCP 腳本相容性的守門；catalog 測試解析本檔原始碼
// 核對說明表與變體／欄位一致，改名或加欄位要同步說明表。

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
    SetTag { ids: Vec<String>, #[serde(default)] tag: String },
    EditTag { tag: String, #[serde(default)] name: Option<String>, #[serde(default)] hidden: Option<bool>, #[serde(default)] delete: bool },
    AddStorey { #[serde(default)] name: Option<String>, #[serde(default)] height: Option<f64>, #[serde(default)] below: bool, #[serde(default)] copy_of: Option<String> },
    EditStorey { storey: String, #[serde(default)] name: Option<String>, #[serde(default)] height: Option<f64>, #[serde(default)] hidden: Option<bool>, #[serde(default)] delete: bool },
    SetStorey { #[serde(default)] storey: Option<String>, #[serde(default)] ids: Vec<String> },
    AddSection { #[serde(default)] name: Option<String>, #[serde(default)] axis: Option<String>, #[serde(default)] offset: Option<f64> },
    EditSection { section: String, #[serde(default)] name: Option<String>, #[serde(default)] axis: Option<String>, #[serde(default)] offset: Option<f64>, #[serde(default)] delete: bool },
    /// 圖紙排版：紙張、方向、比例（分母）與平面／立面／剖面視圖。
    AddSheet {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        paper: Option<String>,
        #[serde(default)]
        landscape: Option<bool>,
        #[serde(default)]
        scale: Option<f64>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        subtitle: Option<String>,
        #[serde(default)]
        views: Vec<super::sheets::SheetViewSpec>,
    },
    EditSheet {
        sheet: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        paper: Option<String>,
        #[serde(default)]
        landscape: Option<bool>,
        #[serde(default)]
        scale: Option<f64>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        subtitle: Option<String>,
        #[serde(default)]
        add_view: Option<super::sheets::SheetViewSpec>,
        #[serde(default)]
        remove_view: Option<String>,
        #[serde(default)]
        move_view: Option<super::sheets::SheetMoveSpec>,
        #[serde(default)]
        add_dim: Option<super::sheets::SheetDimSpec>,
        #[serde(default)]
        remove_dim: Option<String>,
        #[serde(default)]
        delete: bool,
    },
    ExportSheet {
        sheet: String,
        #[serde(default)]
        format: Option<String>,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        force: bool,
    },
    SetLocked { ids: Vec<String>, locked: bool },
    SetProps { id: String, #[serde(default)] props: Vec<super::props::PropSpec> },
    Delete { ids: Vec<String> },
    Group { ids: Vec<String> },
    Ungroup { id: String },
    OpenGroup { id: String },
    CloseGroup { #[serde(default)] all: bool },
    Duplicate { ids: Vec<String> },
    /// 牆：給折線的點，或用一張草圖的線。
    AddWall {
        #[serde(default)]
        points: Vec<[f64; 2]>,
        #[serde(default)]
        closed: bool,
        sketch: Option<String>,
        #[serde(default)]
        lines: Vec<String>,
        thickness: Option<f64>,
        height: Option<f64>,
        #[serde(default)]
        align: geom::build::WallAlign,
        #[serde(default)]
        pos: [f64; 3],
    },
    AddSlab {
        #[serde(default)]
        points: Vec<[f64; 2]>,
        sketch: Option<String>,
        point: Option<[f64; 2]>,
        thickness: Option<f64>,
        #[serde(default)]
        below: bool,
        #[serde(default)]
        pos: [f64; 3],
    },
    AddOpening {
        wall: String,
        kind: geom::build::OpeningKind,
        segment: Option<usize>,
        along: Option<f64>,
        sill: Option<f64>,
        width: Option<f64>,
        height: Option<f64>,
        flip: Option<bool>,
        turn: Option<bool>,
    },
    EditWall {
        id: String,
        thickness: Option<f64>,
        height: Option<f64>,
        align: Option<geom::build::WallAlign>,
        points: Option<Vec<[f64; 2]>>,
        segment: Option<usize>,
        length: Option<f64>,
    },
    EditSlab { id: String, thickness: f64 },
    EditOpening {
        id: String,
        segment: Option<usize>,
        along: Option<f64>,
        sill: Option<f64>,
        width: Option<f64>,
        height: Option<f64>,
        flip: Option<bool>,
        turn: Option<bool>,
    },
    AddStairs {
        height: Option<f64>,
        width: Option<f64>,
        steps: Option<usize>,
        going: Option<f64>,
        thickness: Option<f64>,
        shape: Option<geom::build::StairShape>,
        rail: Option<geom::build::RailSide>,
        rail_height: Option<f64>,
        #[serde(default)]
        pos: [f64; 3],
        #[serde(default)]
        turn: f64,
    },
    EditStairs {
        id: String,
        height: Option<f64>,
        width: Option<f64>,
        steps: Option<usize>,
        going: Option<f64>,
        thickness: Option<f64>,
        shape: Option<geom::build::StairShape>,
        rail: Option<geom::build::RailSide>,
        rail_height: Option<f64>,
    },
    AddRoof {
        wall: Option<String>,
        width: Option<f64>,
        depth: Option<f64>,
        kind: Option<geom::build::RoofKind>,
        angle: Option<f64>,
        overhang: Option<f64>,
        thickness: Option<f64>,
        gable: Option<f64>,
        #[serde(default)]
        pos: [f64; 3],
        #[serde(default)]
        turn: f64,
    },
    EditRoof {
        id: String,
        width: Option<f64>,
        depth: Option<f64>,
        kind: Option<geom::build::RoofKind>,
        angle: Option<f64>,
        overhang: Option<f64>,
        thickness: Option<f64>,
        gable: Option<f64>,
    },
    /// 放置內建元件庫的門窗或家具（門窗要給 wall，家具給 pos／turn）。
    AddComponent {
        component: String,
        wall: Option<String>,
        segment: Option<usize>,
        along: Option<f64>,
        sill: Option<f64>,
        flip: Option<bool>,
        #[serde(default)]
        turn: f64,
        #[serde(default)]
        pos: [f64; 3],
        name: Option<String>,
    },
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
        lines: Option<Vec<String>>,
        #[serde(default)]
        connected: bool,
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
    MeshSection {
        id: String,
        plane: Option<String>,
        normal: Option<[f64; 3]>,
        point: Option<[f64; 3]>,
        at: Option<f64>,
        to: Option<f64>,
        count: Option<u32>,
        tolerance: Option<f64>,
        #[serde(default)]
        spline: bool,
        #[serde(default)]
        constrain: bool,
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
    AutoConstrain { sketch_id: String, tolerance: Option<f64> },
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
    PaintFace {
        id: String,
        face: FaceOne,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        preset: Option<String>,
        #[serde(default)]
        custom: Option<String>,
        #[serde(default)]
        offset: [f64; 2],
        #[serde(default)]
        angle_deg: f64,
        scale: Option<f64>,
        #[serde(default)]
        clear: bool,
    },
    DivideFace { id: String, face: FaceOne, lines: Vec<Vec<[f64; 3]>> },
    FillRegion {
        id: String,
        point: [f64; 2],
        #[serde(default)]
        color: Option<String>,
    },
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
    /// 建立或修改物件的互動節點，`created` 帶節點 id。
    InteractNodeSet {
        target: anim::TargetSpec,
        pos: Option<[f64; 3]>,
        rot_deg: Option<[f64; 3]>,
        #[serde(default)]
        dofs: std::collections::BTreeMap<String, super::interact::DofSpec>,
        attach: Option<anim::TargetSpec>,
    },
    /// 讓物件沿著草圖線、實體的邊或面移動，`created` 帶節點 id。
    InteractTrackSet {
        target: anim::TargetSpec,
        /// 路徑所在的草圖或實體。
        source_id: String,
        edge: Option<u32>,
        face: Option<u32>,
        /// 草圖裡的線；省略時取第一條。
        entity_id: Option<String>,
        contact: Option<[f64; 3]>,
        follow: Option<bool>,
        range: Option<[f64; 2]>,
    },
    InteractNodeDelete { id: String },
    /// 取代整份互動積木：Blockly 的 JSON，物件或文字都可以。
    InteractLogicSet { workspace: serde_json::Value },
    /// 取代整份鏡頭設定；都不給就是清空。
    InteractCameraSet {
        #[serde(default)]
        shots: Vec<super::camera::ShotSpec>,
        start: Option<String>,
        #[serde(default)]
        lock_turn: bool,
        #[serde(default)]
        lock_zoom: bool,
    },
    /// 取代目前場景的入口與觸發區；都不給就是清空。
    InteractPlacesSet {
        #[serde(default)]
        entries: Vec<super::places::EntrySpec>,
        #[serde(default)]
        zones: Vec<super::places::ZoneSpec>,
        /// 每次進場景都從 0 開始的變數。
        #[serde(default)]
        own_vars: Vec<String>,
    },
    /// 加上「走進觸發區（或被點一下）就換場景」的積木。
    InteractRouteAdd {
        object: anim::TargetSpec,
        zone: Option<String>,
        scene_id: String,
        entry: Option<String>,
    },
    /// 取代整份解說步驟；都不給就是清空。
    GuideSet {
        #[serde(default)]
        steps: Vec<super::guide::StepSpec>,
        music: Option<super::guide_sound::MusicSpec>,
    },
    /// 裝上人形骨架，或調整裝好的。
    FigureBuild {
        ids: Vec<String>,
        name: Option<String>,
        /// 關節名稱 → 位置；其他的照外框自動擺，或沿用原來的。
        #[serde(default)]
        joints: std::collections::BTreeMap<String, [f64; 3]>,
        /// 實體 id → 骨頭名稱；其他的自動判斷。
        #[serde(default)]
        parts: std::collections::BTreeMap<String, String>,
    },
    /// 替人形骨架加一段動作：內建的，或自己寫每個時間點的角度。
    FigureMotionAdd { id: String, name: Option<String>, preset: Option<String>, keys: Option<Vec<super::figure::KeySpec>> },
    /// 只留下列出的人物動作，依這個順序。
    FigureMotionsSet { id: String, motions: Vec<super::figure::MotionSpec> },
    /// 把物件移到節點自由度的指定值。
    InteractPoseApply { id: String, values: std::collections::BTreeMap<String, f64> },
    /// 新增場景並切過去，`created` 帶場景 id；給 `copy_id` 就複製那個場景。
    SceneAdd {
        name: Option<String>,
        copy_id: Option<String>,
        /// 複製時和來源共用模型。
        #[serde(default)]
        share: bool,
    },
    /// 目前場景的物件也放進另一個場景；`remove` 為真時從那個場景移出。
    ScenePlace {
        ids: Vec<String>,
        scene_id: String,
        #[serde(default)]
        remove: bool,
    },
    /// 目前場景的物件改成獨立。
    SceneUnshare { ids: Vec<String> },
    SceneDelete { id: String },
    SceneRename { id: String, name: String },
    /// `index` 從 0 起算。
    SceneMove { id: String, index: usize },
    /// 設成開場場景。
    SceneStart { id: String },
    /// 之後的操作都作用在這個場景。
    SceneSwitch { id: String },
    Undo {},
    Redo {},
}
