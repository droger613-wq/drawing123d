//! `lint`：幾何檢查（只報告、不阻擋存檔或匯出）。
//!
//! 第一期規則用現有查詢（kernel 網格、topology、doc 特徵樹）；
//! 第二期加真壁厚量測（面中心沿法向反向射線打對面）與干涉確認
//! （bbox 預篩後做布林交集）。量測值來自網格，都是近似值，
//! 報告的 `note` 會明寫。`message`／`hint` 是英文（給 AI 代理讀，
//! 與 ApiError 訊息一致）；面板顯示時以 `lint.<rule>.label`
//! i18n key 在地化（見 assets/locales）。

use crate::analysis::{classify_contact, mesh_distance, ContactPair};
use crate::args::LintArgs;
use crate::project;
use crate::topology::{self, round6, FaceInfo};
use crate::{Api, ApiError, ApiResult, Code};
use doc::{Doc, SceneNode};
use geom::{BoolOp, DisplayMesh, Geom};
use glam::{DMat4, DVec3};
use kernel_api::GeometryKernel;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// 全部 lint 規則 id（locale 的 `lint.<rule>.label` 須逐一對應，
/// 有測試守門）。
pub const LINT_RULES: &[&str] = &[
    "empty_document",
    "sketch_no_region",
    "sketch_under_defined",
    "mesh_failed",
    "not_single_solid",
    "bad_faces",
    "not_watertight",
    "tiny_volume",
    "flat_bbox",
    "tiny_face",
    "short_edge",
    "small_fillet",
    "small_chamfer",
    "thin_shell",
    "small_hole",
    "hidden_objects",
    "duplicate_name",
    "unnamed",
    "no_material",
    "bbox_overlap",
    "thin_wall",
    "interference",
];

/// 自動跑干涉布林的實體數上限（兩兩布林是 N² 成本）；
/// 超過時只做 bbox 重疊提示，並在 `skipped` 說明。
pub const INTERFERENCE_AUTO_MAX: usize = 16;

/// lint 門檻（mm）。預設以 FDM 列印為假設；設 0 表示停用該檢查。
#[derive(Clone, Copy, Debug)]
pub struct LintOptions {
    /// 最小壁厚（thin_wall 量測與 thin_shell 參數共用）。
    pub min_wall: f64,
    /// 最小孔徑（攻牙底孔徑）。
    pub min_hole_d: f64,
    /// 最小圓角半徑。
    pub min_fillet_r: f64,
    /// 最小倒角距離。
    pub min_chamfer_d: f64,
    /// 碎面面積門檻（mm²）。
    pub tiny_face_area: f64,
    /// 短邊長度門檻。
    pub short_edge: f64,
    /// 干涉布林：`None` 自動（實體數 ≤ INTERFERENCE_AUTO_MAX 才跑）、
    /// `Some(true)` 一律跑、`Some(false)` 不跑（只做 bbox 提示）。
    pub interference: Option<bool>,
    /// 接觸圖 NEAR_GAP 門檻（mm）。
    pub near_gap: f64,
    /// 接觸圖 CONTACT 距離容差（mm）。
    pub contact_tol: f64,
}

impl Default for LintOptions {
    fn default() -> Self {
        Self {
            min_wall: 1.2,
            min_hole_d: 1.0,
            min_fillet_r: 0.2,
            min_chamfer_d: 0.2,
            tiny_face_area: 0.01,
            short_edge: 0.05,
            interference: None,
            near_gap: 1.0,
            contact_tol: 0.01,
        }
    }
}

impl LintOptions {
    fn from_args(a: &LintArgs) -> Result<Self, ApiError> {
        let d = Self::default();
        let opts = Self {
            min_wall: a.min_wall.unwrap_or(d.min_wall),
            min_hole_d: a.min_hole_d.unwrap_or(d.min_hole_d),
            min_fillet_r: a.min_fillet_r.unwrap_or(d.min_fillet_r),
            min_chamfer_d: a.min_chamfer_d.unwrap_or(d.min_chamfer_d),
            tiny_face_area: a.tiny_face_area.unwrap_or(d.tiny_face_area),
            short_edge: a.short_edge.unwrap_or(d.short_edge),
            interference: a.interference,
            near_gap: a.near_gap.unwrap_or(d.near_gap),
            contact_tol: a.contact_tol.unwrap_or(d.contact_tol),
        };
        for (field, v) in [
            ("min_wall", opts.min_wall),
            ("min_hole_d", opts.min_hole_d),
            ("min_fillet_r", opts.min_fillet_r),
            ("min_chamfer_d", opts.min_chamfer_d),
            ("tiny_face_area", opts.tiny_face_area),
            ("short_edge", opts.short_edge),
            ("near_gap", opts.near_gap),
            ("contact_tol", opts.contact_tol),
        ] {
            if !v.is_finite() || v < 0.0 {
                return Err(ApiError::new(
                    Code::Usage,
                    format!("{field} must be a finite number >= 0 (0 disables the check)"),
                )
                .with_field(field));
            }
        }
        Ok(opts)
    }

    fn to_json(&self) -> Value {
        json!({
            "min_wall": self.min_wall,
            "min_hole_d": self.min_hole_d,
            "min_fillet_r": self.min_fillet_r,
            "min_chamfer_d": self.min_chamfer_d,
            "tiny_face_area": self.tiny_face_area,
            "short_edge": self.short_edge,
            "interference": self.interference,
            "near_gap": self.near_gap,
            "contact_tol": self.contact_tol,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    fn rank(self) -> u8 {
        match self {
            Self::Error => 0,
            Self::Warning => 1,
            Self::Info => 2,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct LintIssue {
    pub rule: &'static str,
    pub severity: Severity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_name: Option<String>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    pub hint: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct LintSummary {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct LintSkipped {
    pub check: &'static str,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct LintReport {
    pub summary: LintSummary,
    pub issues: Vec<LintIssue>,
    /// 實際檢查的物件數（攤平實體＋草圖）。
    pub checked_objects: usize,
    /// 沒跑的檢查與原因，讓呼叫端知道檢查範圍。
    pub skipped: Vec<LintSkipped>,
    pub options: Value,
    /// 接觸圖（0.37.0）：可見實體兩兩分類。
    pub contacts: Vec<ContactPair>,
    pub note: &'static str,
}

impl LintReport {
    pub fn has_errors(&self) -> bool {
        self.summary.errors > 0
    }

    pub fn has_warnings(&self) -> bool {
        self.summary.warnings > 0
    }
}

impl Api {
    /// 檔案導向 lint（比照其他 Api 方法）：讀專案檔、跑 `lint_doc`。
    pub fn lint(&mut self, a: &LintArgs) -> ApiResult {
        let opts = LintOptions::from_args(a)?;
        let loaded = project::load(&self.paths, &a.file)?;
        let report = lint_doc(&loaded.session.doc, &mut self.kernel, &opts);
        let mut value = serde_json::to_value(&report)
            .map_err(|e| ApiError::new(Code::Internal, format!("lint report serialization failed: {e}")))?;
        value["file"] = json!(loaded.path.display().to_string());
        Ok(value)
    }
}

struct IssueSink {
    issues: Vec<LintIssue>,
}

impl IssueSink {
    fn push(
        &mut self,
        rule: &'static str,
        severity: Severity,
        object: Option<(&str, &str)>,
        message: String,
        measured: Option<f64>,
        threshold: Option<f64>,
        hint: &str,
    ) {
        self.issues.push(LintIssue {
            rule,
            severity,
            object_id: object.map(|(id, _)| id.to_owned()),
            object_name: object.map(|(_, name)| name.to_owned()),
            message,
            measured: measured.map(round6),
            threshold,
            hint: hint.to_owned(),
        });
    }
}

/// 已量測的實體（干涉配對用）。
struct CheckedSolid {
    id: String,
    name: String,
    hidden: bool,
    geom: Geom,
    world: DMat4,
    bbox: Option<geom::BBox>,
    tris: Vec<[DVec3; 3]>,
}

/// 核心檢查（純函式式：只讀 doc、借 kernel 量測）。
/// CLI／MCP 走 `Api::lint`，面板 in-memory 直接呼叫這裡。
pub fn lint_doc<K: GeometryKernel>(doc: &Doc, kernel: &mut K, opts: &LintOptions) -> LintReport {
    let mut sink = IssueSink { issues: Vec::new() };
    let mut skipped: Vec<LintSkipped> = Vec::new();

    // ---- 文件層：名稱、隱藏、一般實體集合 ----
    let mut name_map: HashMap<String, String> = HashMap::new();
    let mut solid_node_ids: HashSet<String> = HashSet::new();
    let mut scene_names: Vec<(String, String)> = Vec::new(); // (id, name)
    collect_nodes(&doc.nodes, false, &mut name_map, &mut solid_node_ids, &mut scene_names, &mut sink);
    check_names(&scene_names, &mut sink);

    let flats = doc.flatten(true);
    let sketches = doc.sketches(true);
    let checked_objects = flats.len() + sketches.len();

    if flats.is_empty() {
        sink.push(
            "empty_document",
            Severity::Error,
            None,
            "Document has no solids".into(),
            Some(0.0),
            None,
            "Add a solid before exporting or printing; sketches alone produce no geometry.",
        );
    }

    check_sketches(kernel, &sketches, &name_map, &mut sink);

    // ---- 實體逐一量測 ----
    let solids: Vec<CheckedSolid> = flats
        .iter()
        .map(|flat| {
            check_one_solid(
                kernel,
                flat,
                &name_map,
                &solid_node_ids,
                opts,
                &mut sink,
                &mut skipped,
            )
        })
        .collect();

    check_hole_specs(doc, opts, &mut sink);

    // ---- bbox 重疊＋干涉（第二期）----
    let contacts = check_pairs(&solids, kernel, opts, &mut sink, &mut skipped);

    sink.issues.sort_by_key(|i| i.severity.rank());
    let summary = LintSummary {
        errors: sink.issues.iter().filter(|i| i.severity == Severity::Error).count(),
        warnings: sink.issues.iter().filter(|i| i.severity == Severity::Warning).count(),
        infos: sink.issues.iter().filter(|i| i.severity == Severity::Info).count(),
    };
    LintReport {
        summary,
        issues: sink.issues,
        checked_objects,
        skipped,
        options: opts.to_json(),
        contacts,
        note: "Measurements are approximate (mesh-based). Lint only reports; it never blocks saving or exporting.",
    }
}

fn check_sketches<K: GeometryKernel>(
    kernel: &mut K,
    sketches: &[doc::FlatSketch<'_>],
    name_map: &HashMap<String, String>,
    sink: &mut IssueSink,
) {
    // ---- 草圖 ----
    for flat in sketches {
        let node = flat.node;
        let name = name_map.get(&node.id).cloned().unwrap_or_else(|| node.name.clone());
        let obj = Some((node.id.as_str(), name.as_str()));
        if node.face_contours.is_some() {
            continue; // 匯入的 2D 面：輪廓本身就是區域
        }
        match kernel.sketch_regions(&node.region_entities()) {
            Ok(regions) if regions.is_empty() => sink.push(
                "sketch_no_region",
                Severity::Warning,
                obj,
                format!("Sketch '{}' has no closed region", node.name),
                Some(0.0),
                None,
                "Close the profile (endpoints must meet) so it can be extruded or revolved.",
            ),
            Err(msg) => sink.push(
                "sketch_no_region",
                Severity::Warning,
                obj,
                format!("Sketch '{}' regions could not be computed: {msg}", node.name),
                None,
                None,
                "Check the sketch entities for self-intersection or degenerate geometry.",
            ),
            _ => {}
        }
        let diag = geom::sketch_diagnosis::analyze(&node.entities, &node.constraints);
        if !diag.conflicting.is_empty() || !diag.invalid.is_empty() {
            sink.push(
                "sketch_under_defined",
                Severity::Warning,
                obj,
                format!(
                    "Sketch '{}' has {} conflicting and {} invalid constraints",
                    node.name,
                    diag.conflicting.len(),
                    diag.invalid.len()
                ),
                Some(diag.dof as f64),
                None,
                "Remove or fix the conflicting constraints; the sketch cannot solve as-is.",
            );
        } else if diag.dof > 0 && !node.entities.is_empty() {
            sink.push(
                "sketch_under_defined",
                Severity::Info,
                obj,
                format!("Sketch '{}' is not fully defined ({} DOF left)", node.name, diag.dof),
                Some(diag.dof as f64),
                Some(0.0),
                "Add dimensions/constraints if the profile must not drift when edited.",
            );
        }
    }
}

fn mesh_basic_checks(
    out: &kernel_api::MeshOutput,
    size: [f64; 3],
    volume: f64,
    obj: Option<(&str, &str)>,
    name: &str,
    sink: &mut IssueSink,
) {
    if out.solids != 1 {
        sink.push(
            "not_single_solid",
            Severity::Warning,
            obj,
            format!("Solid '{name}' meshes as {} solids (expected 1)", out.solids),
            Some(out.solids as f64),
            Some(1.0),
            "0 usually means an open surface; more than 1 means disjoint bodies in one object.",
        );
    }
    if out.bad_faces > 0 {
        sink.push(
            "bad_faces",
            Severity::Warning,
            obj,
            format!("Solid '{name}' has {} bad faces", out.bad_faces),
            Some(out.bad_faces as f64),
            Some(0.0),
            "Bad faces often come from a fillet/shell that barely succeeded; consider simplifying.",
        );
    }
    if volume.abs() < 1e-3 {
        sink.push(
            "tiny_volume",
            Severity::Warning,
            obj,
            format!("Solid '{name}' volume is approximately {volume} mm^3"),
            Some(volume),
            Some(1e-3),
            "Near-zero volume usually means a degenerate or open shape.",
        );
    }
    let min_axis = size.iter().copied().fold(f64::INFINITY, f64::min);
    if min_axis < 0.05 {
        sink.push(
            "flat_bbox",
            Severity::Warning,
            obj,
            format!("Solid '{name}' is only {min_axis:.4} mm thick on its thinnest bbox axis"),
            Some(min_axis),
            Some(0.05),
            "Near-flat solids print and machine poorly; check for an accidental thin feature.",
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn face_edge_wall_checks(
    mesh: &DisplayMesh,
    flat: &doc::FlatSolid<'_>,
    tris: &[[DVec3; 3]],
    solids: u32,
    volume: f64,
    opts: &LintOptions,
    obj: Option<(&str, &str)>,
    name: &str,
    sink: &mut IssueSink,
    skipped: &mut Vec<LintSkipped>,
) {
    let faces = topology::faces(mesh, &flat.world);
    if opts.tiny_face_area > 0.0 {
        let tiny: Vec<f64> =
            faces.iter().map(|f| f.area).filter(|a| *a < opts.tiny_face_area).collect();
        if !tiny.is_empty() {
            let min_area = tiny.iter().copied().fold(f64::INFINITY, f64::min);
            sink.push(
                "tiny_face",
                Severity::Info,
                obj,
                format!("Solid '{name}' has {} faces smaller than {} mm^2", tiny.len(), opts.tiny_face_area),
                Some(min_area),
                Some(opts.tiny_face_area),
                "Sliver faces can cause meshing and machining trouble; check nearby features.",
            );
        }
    }
    if opts.short_edge > 0.0 {
        let edges = topology::edges(mesh, &flat.world);
        let short: Vec<f64> =
            edges.iter().map(|e| e.length).filter(|l| *l > 0.0 && *l < opts.short_edge).collect();
        if !short.is_empty() {
            let min_len = short.iter().copied().fold(f64::INFINITY, f64::min);
            sink.push(
                "short_edge",
                Severity::Info,
                obj,
                format!("Solid '{name}' has {} edges shorter than {} mm", short.len(), opts.short_edge),
                Some(min_len),
                Some(opts.short_edge),
                "Very short edges often mark a feature that almost, but not quite, merged.",
            );
        }
    }

    // 真壁厚（第二期）：面中心反向射線
    if opts.min_wall > 0.0 && solids >= 1 && volume > 0.0 {
        match min_wall_thickness(&tris, &faces) {
            WallMeasure::Measured(min_t) if min_t < opts.min_wall - 1e-3 => {
                sink.push(
                    "thin_wall",
                    Severity::Warning,
                    obj,
                    format!(
                        "Solid '{name}' thinnest measured wall is approximately {min_t:.3} mm"
                    ),
                    Some(min_t),
                    Some(opts.min_wall),
                    "Measured by raycasting from face centres; thicken the wall or lower min_wall if intentional.",
                );
            }
            WallMeasure::Skipped(reason) => skipped.push(LintSkipped {
                check: "thin_wall",
                reason: format!("{name}: {reason}"),
            }),
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_solid_mesh(
    out: &kernel_api::MeshOutput,
    flat: &doc::FlatSolid<'_>,
    opts: &LintOptions,
    obj: Option<(&str, &str)>,
    name: &str,
    sink: &mut IssueSink,
    skipped: &mut Vec<LintSkipped>,
) -> (Option<geom::BBox>, Vec<[DVec3; 3]>) {
    let mesh = &out.mesh;
    let bb = topology::world_bbox(mesh, &flat.world);
    let bbox = Some(bb);
    let size = [bb.max[0] - bb.min[0], bb.max[1] - bb.min[1], bb.max[2] - bb.min[2]];
    let volume = topology::world_volume(mesh, &flat.world);

    mesh_basic_checks(out, size, volume, obj, name, sink);

    let tris = world_triangles(mesh, &flat.world);
    let solid_tris = tris.clone();
    if out.solids >= 1 && volume > 0.0 && !tris.is_empty() {
        let report = geom::stl::check_watertight(&tris_f32(&tris), watertight_tol(&tris));
        if !report.watertight {
            sink.push(
                "not_watertight",
                Severity::Warning,
                obj,
                format!(
                    "Solid '{name}' mesh is not watertight ({} boundary, {} non-manifold, {} bad-orientation edges)",
                    report.boundary_edges, report.non_manifold_edges, report.bad_orientation
                ),
                Some((report.boundary_edges + report.non_manifold_edges) as f64),
                Some(0.0),
                "Non-watertight meshes break slicing and boolean operations downstream.",
            );
        }
    }

    face_edge_wall_checks(
        mesh, flat, &tris, out.solids, volume, opts, obj, name, sink, skipped,
    );
    (bbox, solid_tris)
}

/// 逐實體檢查的執行順序就是 issue 的產生順序（報告最後只依 severity
/// 穩定排序）；新增規則時注意插入位置會影響同級 issue 的先後。
fn check_one_solid<K: GeometryKernel>(
    kernel: &mut K,
    flat: &doc::FlatSolid<'_>,
    name_map: &HashMap<String, String>,
    solid_node_ids: &HashSet<String>,
    opts: &LintOptions,
    sink: &mut IssueSink,
    skipped: &mut Vec<LintSkipped>,
) -> CheckedSolid {
    let name = name_map.get(flat.id).cloned().unwrap_or_else(|| flat.id.to_owned());
    let obj = Some((flat.id, name.as_str()));
    let geom_owned = flat.geom.clone().into_owned();

    // 材質：只查一般實體節點（組裝實例／Instance 的材質在零件庫定義處）
    if solid_node_ids.contains(flat.id) && flat.mat.is_none() {
        sink.push(
            "no_material",
            Severity::Info,
            obj,
            format!("Solid '{name}' has no material assigned"),
            None,
            None,
            "Assign a material preset if appearance or downstream material data matters.",
        );
    }

    // 特徵參數（fillet/chamfer/shell）
    check_geom_params(&geom_owned, opts, obj, &name, sink);


    let (bbox, solid_tris) = match kernel.mesh(&flat.geom) {
        Err(msg) => {
            sink.push(
                "mesh_failed",
                Severity::Error,
                obj,
                format!("Solid '{name}' failed to mesh: {msg}"),
                None,
                None,
                "The geometry kernel could not build this solid; check the feature tree for invalid parameters.",
            );
            (None, Vec::new())
        }
        Ok(out) => check_solid_mesh(&out, flat, opts, obj, &name, sink, skipped),
    };

    CheckedSolid {
        id: flat.id.to_owned(),
        name,
        hidden: flat.hidden,
        geom: geom_owned,
        world: flat.world,
        bbox,
        tris: solid_tris,
    }
}

fn check_hole_specs(doc: &Doc, opts: &LintOptions, sink: &mut IssueSink) {
    // ---- 小孔（被引用的規格才查）----
    if opts.min_hole_d > 0.0 {
        for spec in &doc.hole_specs {
            if doc.hole_spec_ref_count(&spec.id) > 0 && spec.diameter < opts.min_hole_d - 1e-9 {
                sink.push(
                    "small_hole",
                    Severity::Warning,
                    Some((spec.id.as_str(), spec.name.as_str())),
                    format!(
                        "Hole spec '{}' tap-drill diameter is {} mm",
                        spec.name, spec.diameter
                    ),
                    Some(spec.diameter),
                    Some(opts.min_hole_d),
                    "Holes below the threshold may not print or drill reliably; raise min_hole_d override if intentional.",
                );
            }
        }
    }
}

/// 走訪場景樹：建 id→name、一般實體集合、場景節點名稱清單，
/// 並報告最上層的隱藏節點（祖先已隱藏的不重複報）。
fn collect_nodes(
    nodes: &[SceneNode],
    ancestor_hidden: bool,
    name_map: &mut HashMap<String, String>,
    solid_node_ids: &mut HashSet<String>,
    scene_names: &mut Vec<(String, String)>,
    sink: &mut IssueSink,
) {
    for node in nodes {
        name_map.insert(node.id().to_owned(), node.name().to_owned());
        scene_names.push((node.id().to_owned(), node.name().to_owned()));
        if node.hidden() && !ancestor_hidden {
            sink.push(
                "hidden_objects",
                Severity::Info,
                Some((node.id(), node.name())),
                format!("Object '{}' is hidden", node.name()),
                None,
                None,
                "Hidden objects are excluded from export and snapshot; unhide if it should be included.",
            );
        }
        let hidden_here = ancestor_hidden || node.hidden();
        match node {
            SceneNode::Solid(s) => {
                solid_node_ids.insert(s.id.clone());
            }
            SceneNode::Group(g) => {
                collect_nodes(&g.children, hidden_here, name_map, solid_node_ids, scene_names, sink)
            }
            SceneNode::Assembly(a) => {
                for inst in &a.instances {
                    let iname = inst.name.clone().unwrap_or_else(|| format!("instance {}", inst.id));
                    name_map.insert(inst.id.clone(), iname.clone());
                    if inst.hidden && !hidden_here {
                        sink.push(
                            "hidden_objects",
                            Severity::Info,
                            Some((inst.id.as_str(), iname.as_str())),
                            format!("Assembly instance '{iname}' is hidden"),
                            None,
                            None,
                            "Hidden objects are excluded from export and snapshot; unhide if it should be included.",
                        );
                    }
                }
            }
            SceneNode::Sketch(_) | SceneNode::Instance(_) => {}
        }
    }
}

fn check_names(scene_names: &[(String, String)], sink: &mut IssueSink) {
    let mut by_name: HashMap<&str, Vec<&str>> = HashMap::new();
    for (id, name) in scene_names {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            sink.push(
                "unnamed",
                Severity::Info,
                Some((id.as_str(), name.as_str())),
                "Object has an empty name".into(),
                None,
                None,
                "Name objects so info/query output and exports stay readable.",
            );
        } else {
            by_name.entry(trimmed).or_default().push(id.as_str());
        }
    }
    // 順序穩定：依第一次出現的順序報告重名
    let mut reported: HashSet<&str> = HashSet::new();
    for (_, name) in scene_names {
        let trimmed = name.trim();
        if trimmed.is_empty() || !reported.insert(trimmed) {
            continue;
        }
        let ids = &by_name[trimmed];
        if ids.len() > 1 {
            sink.push(
                "duplicate_name",
                Severity::Info,
                Some((ids[0], trimmed)),
                format!("Name '{trimmed}' is used by {} objects", ids.len()),
                Some(ids.len() as f64),
                Some(1.0),
                "Duplicate names make id references ambiguous for humans; rename to distinguish.",
            );
        }
    }
}

/// 特徵樹參數：fillet r／chamfer d／shell t 遞迴收集（同值去重）。
fn check_geom_params(
    geom: &Geom,
    opts: &LintOptions,
    obj: Option<(&str, &str)>,
    name: &str,
    sink: &mut IssueSink,
) {
    let mut params: Vec<(&'static str, f64)> = Vec::new();
    collect_geom_params(geom, &mut params);
    let mut seen: HashSet<(&'static str, u64)> = HashSet::new();
    for (kind, value) in params {
        if !seen.insert((kind, value.to_bits())) {
            continue;
        }
        let (rule, threshold, label) = match kind {
            "fillet" => ("small_fillet", opts.min_fillet_r, "fillet radius"),
            "chamfer" => ("small_chamfer", opts.min_chamfer_d, "chamfer distance"),
            _ => ("thin_shell", opts.min_wall, "shell thickness"),
        };
        if threshold > 0.0 && value < threshold - 1e-9 {
            sink.push(
                rule,
                Severity::Warning,
                obj,
                format!("Solid '{name}' {label} is {value} mm"),
                Some(value),
                Some(threshold),
                "Below the configured minimum; increase the feature size or override the threshold if intentional.",
            );
        }
    }
}

fn collect_geom_params(geom: &Geom, out: &mut Vec<(&'static str, f64)>) {
    match geom {
        Geom::Fillet { base, r, .. } => {
            out.push(("fillet", *r));
            collect_geom_params(base, out);
        }
        Geom::Chamfer { base, d, .. } => {
            out.push(("chamfer", *d));
            collect_geom_params(base, out);
        }
        Geom::Shell { base, t, .. } => {
            out.push(("shell", *t));
            collect_geom_params(base, out);
        }
        Geom::FaceExtrude { base, .. } | Geom::EdgeTweak { base, .. } => {
            collect_geom_params(base, out)
        }
        Geom::Bool { groups, .. } => {
            for operand in groups.iter().flatten() {
                collect_geom_params(&operand.geom, out);
            }
        }
        _ => {}
    }
}

/// bbox 重疊預篩＋干涉布林確認。隱藏實體不參與（常是備選方案）。
fn check_pairs<K: GeometryKernel>(
    solids: &[CheckedSolid],
    kernel: &mut K,
    opts: &LintOptions,
    sink: &mut IssueSink,
    skipped: &mut Vec<LintSkipped>,
) -> Vec<ContactPair> {
    let visible: Vec<&CheckedSolid> =
        solids.iter().filter(|s| !s.hidden && s.bbox.is_some()).collect();
    let enabled = opts.interference.unwrap_or(visible.len() <= INTERFERENCE_AUTO_MAX);
    let mut contacts = Vec::new();
    let mut any_overlap = false;
    for i in 0..visible.len() {
        for j in (i + 1)..visible.len() {
            let (a, b) = (visible[i], visible[j]);
            let (ba, bb) = (a.bbox.unwrap(), b.bbox.unwrap());
            let overlaps = (0..3).all(|k| ba.min[k].max(bb.min[k]) < ba.max[k].min(bb.max[k]) - 1e-6);
            let bbox_gap = (0..3)
                .map(|k| (ba.min[k] - bb.max[k]).max(bb.min[k] - ba.max[k]).max(0.0))
                .fold(0.0f64, |acc, g| acc + g * g)
                .sqrt();
            // 距離：bbox 間隙已超過 NEAR_GAP 時用它當下界（DISJOINT 夠用），
            // 其餘算網格最小距離。
            let distance = if bbox_gap > opts.near_gap {
                bbox_gap
            } else {
                mesh_distance(&a.tris, &b.tris, opts.near_gap.max(opts.contact_tol))
            };
            let mut volume: Option<f64> = None;
            if overlaps {
                any_overlap = true;
                let obj = Some((a.id.as_str(), a.name.as_str()));
                if !enabled {
                    sink.push(
                        "bbox_overlap",
                        Severity::Info,
                        obj,
                        format!("Bounding boxes of '{}' and '{}' overlap (possible interference)", a.name, b.name),
                        None,
                        None,
                        "Enable the interference check to confirm whether the solids actually intersect.",
                    );
                } else {
                    let groups = vec![
                        vec![(a.world.to_cols_array(), a.geom.clone())],
                        vec![(b.world.to_cols_array(), b.geom.clone())],
                    ];
                    match kernel.mesh_boolean(BoolOp::Common, &groups) {
                        Ok(res) => {
                            volume = Some(round6(res.volume));
                            if res.volume > 1e-6 {
                                sink.push(
                                    "interference",
                                    Severity::Warning,
                                    obj,
                                    format!(
                                        "Solids '{}' and '{}' interfere (intersection volume approximately {:.3} mm^3)",
                                        a.name, b.name, res.volume
                                    ),
                                    Some(res.volume),
                                    Some(0.0),
                                    "Move, resize, or boolean-merge the solids if the overlap is not intentional.",
                                );
                            }
                        }
                        Err(_) => sink.push(
                            "bbox_overlap",
                            Severity::Info,
                            obj,
                            format!(
                                "Bounding boxes of '{}' and '{}' overlap; interference could not be confirmed (boolean failed, e.g. touching or non-watertight)",
                                a.name, b.name
                            ),
                            None,
                            None,
                            "Inspect the pair visually or with query; touching faces and separated solids look the same to the boolean.",
                        ),
                    }
                }
            }
            contacts.push(ContactPair {
                a_id: a.id.clone(),
                a_name: a.name.clone(),
                b_id: b.id.clone(),
                b_name: b.name.clone(),
                class: classify_contact(volume, distance, opts.contact_tol, opts.near_gap),
                distance_mm: round6(distance),
                overlap_volume_mm3: volume,
            });
        }
    }
    if any_overlap && !enabled {
        skipped.push(LintSkipped {
            check: "interference",
            reason: match opts.interference {
                Some(false) => "disabled by option; bbox overlap only".into(),
                _ => format!(
                    "{} visible solids exceed the auto limit of {}; bbox overlap only (pass interference=true to force)",
                    visible.len(),
                    INTERFERENCE_AUTO_MAX
                ),
            },
        });
    }
    contacts
}

/// 世界座標三角形清單。
fn world_triangles(mesh: &DisplayMesh, world: &DMat4) -> Vec<[DVec3; 3]> {
    let mut tris = Vec::with_capacity(mesh.indices.len() / 3);
    for tri in mesh.indices.chunks_exact(3) {
        let mut pts = [DVec3::ZERO; 3];
        let mut ok = true;
        for (k, &vi) in tri.iter().enumerate() {
            let base = vi as usize * 3;
            match (
                mesh.positions.get(base),
                mesh.positions.get(base + 1),
                mesh.positions.get(base + 2),
            ) {
                (Some(&x), Some(&y), Some(&z)) => {
                    pts[k] = world.transform_point3(DVec3::new(x as f64, y as f64, z as f64));
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            tris.push(pts);
        }
    }
    tris
}

fn tris_f32(tris: &[[DVec3; 3]]) -> Vec<f32> {
    let mut out = Vec::with_capacity(tris.len() * 9);
    for tri in tris {
        for p in tri {
            out.extend_from_slice(&[p.x as f32, p.y as f32, p.z as f32]);
        }
    }
    out
}

/// 水密檢查的焊接容差：座標越大 f32 量化越粗，容差跟著放大，
/// 避免大座標模型被誤報 boundary edges。
fn watertight_tol(tris: &[[DVec3; 3]]) -> f32 {
    let max_abs = tris
        .iter()
        .flatten()
        .flat_map(|p| [p.x.abs(), p.y.abs(), p.z.abs()])
        .fold(0.0f64, f64::max);
    (max_abs * 1e-6).clamp(1e-4, 0.01) as f32
}

enum WallMeasure {
    Measured(f64),
    NoHit,
    Skipped(String),
}

/// 真壁厚近似量測：每個面中心沿法向反向（往材料內）射線，
/// 打到法向大致朝射線方向的對面（出口面）取距離，全體取最小。
/// 面中心取樣會漏掉不在中心的最薄處，是近似值。
fn min_wall_thickness(tris: &[[DVec3; 3]], faces: &[FaceInfo]) -> WallMeasure {
    if tris.is_empty() || faces.is_empty() {
        return WallMeasure::NoHit;
    }
    // 成本上限：面數 × 三角形數過大就跳過並在報告說明
    if faces.len().saturating_mul(tris.len()) > 8_000_000 {
        return WallMeasure::Skipped(format!(
            "mesh too large for raycast ({} faces x {} triangles)",
            faces.len(),
            tris.len()
        ));
    }
    let mut best = f64::INFINITY;
    for face in faces {
        let normal = DVec3::from_array(face.normal);
        if normal.length_squared() < 0.25 || face.area <= 0.0 {
            continue; // 零法向（完整曲面平均抵消）或碎面不取樣
        }
        let dir = -normal.normalize();
        let origin = DVec3::from_array(face.center) + dir * 1e-4;
        for tri in tris {
            if let Some((t, tri_normal)) = ray_triangle(origin, dir, tri) {
                // 出口面：三角形法向與射線同向（夾角 < 60°），
                // 避免斜打到側壁把距離量短
                if t > 1e-3 && tri_normal.dot(dir) > 0.5 {
                    best = best.min(t + 1e-4);
                }
            }
        }
    }
    if best.is_finite() {
        WallMeasure::Measured(best)
    } else {
        WallMeasure::NoHit
    }
}

/// Möller–Trumbore 射線—三角形相交，回傳距離與三角形單位法向。
fn ray_triangle(origin: DVec3, dir: DVec3, tri: &[DVec3; 3]) -> Option<(f64, DVec3)> {
    let e1 = tri[1] - tri[0];
    let e2 = tri[2] - tri[0];
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = origin - tri[0];
    let u = tvec.dot(pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(e1);
    let v = dir.dot(qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    if t <= 0.0 {
        return None;
    }
    let normal = e1.cross(e2).normalize_or_zero();
    Some((t, normal))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{LintArgs, NewArgs, RunArgs};
    use crate::{test_dir, Paths};
    use serde_json::json;

    /// 建專案、跑 ops（in-place）、回傳 lint 報告 JSON。
    fn lint_ops(name: &str, ops: Value, lint: LintArgs) -> Value {
        let dir = test_dir(name);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        api.create(&NewArgs { file: "p.d123".into(), force: false }).unwrap();
        if !ops.as_array().unwrap().is_empty() {
            api.run(&RunArgs {
                file: "p.d123".into(),
                ops: ops.as_array().unwrap().clone(),
                in_place: true,
                ..Default::default()
            })
            .unwrap();
        }
        api.lint(&LintArgs { file: "p.d123".into(), ..lint }).unwrap()
    }

    fn rules(report: &Value) -> Vec<String> {
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["rule"].as_str().unwrap().to_owned())
            .collect()
    }

    fn has(report: &Value, rule: &str) -> bool {
        rules(report).iter().any(|r| r == rule)
    }

    fn box_op(w: f64, d: f64, h: f64, pos: [f64; 3], alias: &str) -> Value {
        json!({"op":"add_prim","kind":"box","params":{"w":w,"d":d,"h":h},"pos":pos,"as":alias})
    }

    #[test]
    fn 空文件報_empty_document() {
        let report = lint_ops("lint-empty", json!([]), LintArgs::default());
        assert!(has(&report, "empty_document"));
        assert!(report["summary"]["errors"].as_u64().unwrap() >= 1);
        assert_eq!(report["checked_objects"], 0);
    }

    #[test]
    fn 乾淨方塊無錯誤與警告() {
        let report = lint_ops(
            "lint-clean",
            json!([
                box_op(20.0, 20.0, 20.0, [0.0, 0.0, 0.0], "box"),
                {"op":"set_material","ids":["$box"],"preset":"default"}
            ]),
            LintArgs::default(),
        );
        assert_eq!(report["summary"]["errors"], 0, "{report}");
        assert_eq!(report["summary"]["warnings"], 0, "{report}");
        assert!(!has(&report, "no_material"));
        assert!(!has(&report, "thin_wall"));
        assert!(!has(&report, "not_watertight"));
        assert!(!has(&report, "not_single_solid"));
    }

    #[test]
    fn 無材質報_no_material() {
        let report = lint_ops(
            "lint-no-material",
            json!([box_op(20.0, 20.0, 20.0, [0.0, 0.0, 0.0], "box")]),
            LintArgs::default(),
        );
        assert!(has(&report, "no_material"));
    }

    #[test]
    fn 薄殼報_thin_shell_與_thin_wall_厚殼不報() {
        let thin = lint_ops(
            "lint-thin-shell",
            json!([
                box_op(80.0, 50.0, 30.0, [0.0, 0.0, 0.0], "box"),
                {"op":"shell","id":"$box","faces":"top_face","thickness":0.8}
            ]),
            LintArgs::default(),
        );
        assert!(has(&thin, "thin_shell"), "{thin}");
        assert!(has(&thin, "thin_wall"), "{thin}");
        let measured = thin["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["rule"] == "thin_wall")
            .unwrap()["measured"]
            .as_f64()
            .unwrap();
        assert!((measured - 0.8).abs() < 0.05, "量測壁厚應約 0.8，實際 {measured}");

        let thick = lint_ops(
            "lint-thick-shell",
            json!([
                box_op(80.0, 50.0, 30.0, [0.0, 0.0, 0.0], "box"),
                {"op":"shell","id":"$box","faces":"top_face","thickness":2}
            ]),
            LintArgs::default(),
        );
        assert!(!has(&thick, "thin_shell"), "{thick}");
        assert!(!has(&thick, "thin_wall"), "{thick}");
    }

    #[test]
    fn 薄板報_thin_wall_門檻可覆寫與停用() {
        let plate = json!([box_op(60.0, 40.0, 0.8, [0.0, 0.0, 0.0], "plate")]);
        let report = lint_ops("lint-plate", plate.clone(), LintArgs::default());
        assert!(has(&report, "thin_wall"), "{report}");

        let relaxed = lint_ops(
            "lint-plate-relaxed",
            plate.clone(),
            LintArgs { min_wall: Some(0.5), ..Default::default() },
        );
        assert!(!has(&relaxed, "thin_wall"), "{relaxed}");

        let disabled = lint_ops(
            "lint-plate-off",
            plate,
            LintArgs { min_wall: Some(0.0), ..Default::default() },
        );
        assert!(!has(&disabled, "thin_wall"), "{disabled}");
    }

    #[test]
    fn 小圓角與小倒角() {
        let fillet = lint_ops(
            "lint-small-fillet",
            json!([
                box_op(20.0, 20.0, 20.0, [0.0, 0.0, 0.0], "box"),
                {"op":"fillet","id":"$box","edges":"vertical_edges","r":0.1}
            ]),
            LintArgs::default(),
        );
        assert!(has(&fillet, "small_fillet"), "{fillet}");

        let chamfer = lint_ops(
            "lint-small-chamfer",
            json!([
                box_op(20.0, 20.0, 20.0, [0.0, 0.0, 0.0], "box"),
                {"op":"chamfer","id":"$box","edges":"top_edges","d":0.1}
            ]),
            LintArgs::default(),
        );
        assert!(has(&chamfer, "small_chamfer"), "{chamfer}");
    }

    #[test]
    fn 干涉確認與分離不報() {
        let overlap = lint_ops(
            "lint-interference",
            json!([
                box_op(20.0, 20.0, 10.0, [0.0, 0.0, 0.0], "a"),
                box_op(20.0, 20.0, 10.0, [10.0, 0.0, 0.0], "b")
            ]),
            LintArgs::default(),
        );
        assert!(has(&overlap, "interference"), "{overlap}");
        assert!(!has(&overlap, "bbox_overlap"), "{overlap}");
        let volume = overlap["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["rule"] == "interference")
            .unwrap()["measured"]
            .as_f64()
            .unwrap();
        assert!((volume - 2000.0).abs() < 50.0, "交集體積應約 2000，實際 {volume}");

        let apart = lint_ops(
            "lint-apart",
            json!([
                box_op(20.0, 20.0, 10.0, [0.0, 0.0, 0.0], "a"),
                box_op(20.0, 20.0, 10.0, [30.0, 0.0, 0.0], "b")
            ]),
            LintArgs::default(),
        );
        assert!(!has(&apart, "interference"), "{apart}");
        assert!(!has(&apart, "bbox_overlap"), "{apart}");

        // 關閉干涉布林：只剩 bbox 重疊提示，且 skipped 有說明
        let bbox_only = lint_ops(
            "lint-bbox-only",
            json!([
                box_op(20.0, 20.0, 10.0, [0.0, 0.0, 0.0], "a"),
                box_op(20.0, 20.0, 10.0, [10.0, 0.0, 0.0], "b")
            ]),
            LintArgs { interference: Some(false), ..Default::default() },
        );
        assert!(has(&bbox_only, "bbox_overlap"), "{bbox_only}");
        assert!(!has(&bbox_only, "interference"), "{bbox_only}");
        assert!(
            bbox_only["skipped"].as_array().unwrap().iter().any(|s| s["check"] == "interference"),
            "{bbox_only}"
        );
    }

    #[test]
    fn 草圖無區域與未完全定義() {
        let report = lint_ops(
            "lint-sketch",
            json!([
                {"op":"add_sketch","entities":[{"type":"line","a":[0,0],"b":[10,0]}],"as":"sk"}
            ]),
            LintArgs::default(),
        );
        assert!(has(&report, "sketch_no_region"), "{report}");
        assert!(has(&report, "sketch_under_defined"), "{report}");
        assert!(has(&report, "empty_document"), "{report}");

        let circle = lint_ops(
            "lint-sketch-circle",
            json!([
                box_op(20.0, 20.0, 20.0, [0.0, 0.0, 0.0], "box"),
                {"op":"add_sketch","entities":[{"type":"circle","c":[0,0],"r":5}],"as":"sk"}
            ]),
            LintArgs::default(),
        );
        assert!(!has(&circle, "sketch_no_region"), "{circle}");
    }

    #[test]
    fn 隱藏重名與未命名() {
        let report = lint_ops(
            "lint-names",
            json!([
                box_op(20.0, 20.0, 20.0, [0.0, 0.0, 0.0], "a"),
                box_op(20.0, 20.0, 20.0, [40.0, 0.0, 0.0], "b"),
                {"op":"rename","id":"$a","name":"底座"},
                {"op":"rename","id":"$b","name":"底座"},
                {"op":"set_hidden","ids":["$b"],"hidden":true}
            ]),
            LintArgs::default(),
        );
        assert!(has(&report, "duplicate_name"), "{report}");
        assert!(has(&report, "hidden_objects"), "{report}");
        // 隱藏實體不參與干涉（此例本來就不重疊，順帶確認不誤報）
        assert!(!has(&report, "interference"), "{report}");

        // 未命名：直接改 doc（rename op 可能擋空白名）
        let mut session = session::Session::default();
        let params = std::collections::BTreeMap::from([
            ("w".to_owned(), 20.0),
            ("d".to_owned(), 20.0),
            ("h".to_owned(), 20.0),
        ]);
        session
            .execute(session::Command::AddPrim {
                kind: geom::PrimKind::Box,
                params,
                t: geom::Transform::default(),
            })
            .unwrap();
        session.doc.nodes[0].set_name(String::new());
        let mut api = Api::new(Paths::unrestricted());
        let report = lint_doc(&session.doc, &mut api.kernel, &LintOptions::default());
        assert!(report.issues.iter().any(|i| i.rule == "unnamed"), "{report:?}");
    }

    #[test]
    fn 小孔規格被引用才報() {
        let report = lint_ops(
            "lint-small-hole",
            json!([
                box_op(40.0, 30.0, 15.0, [0.0, 0.0, 0.0], "block"),
                {"op":"add_hole_spec","name":"tiny","diameter":0.8,"depth":5,"as":"spec"},
                {"op":"add_hole","solid_id":"$block","position":[0,0,15],"direction":[0,0,1],"spec_id":"$spec","as":"hole"}
            ]),
            LintArgs::default(),
        );
        assert!(has(&report, "small_hole"), "{report}");

        let unused = lint_ops(
            "lint-small-hole-unused",
            json!([
                box_op(40.0, 30.0, 15.0, [0.0, 0.0, 0.0], "block"),
                {"op":"add_hole_spec","name":"tiny","diameter":0.8,"depth":5,"as":"spec"}
            ]),
            LintArgs::default(),
        );
        assert!(!has(&unused, "small_hole"), "{unused}");
    }

    #[test]
    fn 扁平碎面短邊與極小體積() {
        let flat = lint_ops(
            "lint-flat",
            json!([box_op(20.0, 20.0, 0.01, [0.0, 0.0, 0.0], "sheet")]),
            LintArgs::default(),
        );
        assert!(has(&flat, "flat_bbox"), "{flat}");
        assert!(has(&flat, "short_edge"), "{flat}");

        let tiny = lint_ops(
            "lint-tiny-volume",
            json!([box_op(0.04, 0.04, 0.04, [0.0, 0.0, 0.0], "dot")]),
            LintArgs::default(),
        );
        assert!(has(&tiny, "tiny_volume"), "{tiny}");

        // 門檻覆寫：把碎面門檻拉高，乾淨方塊也會報 tiny_face
        let sliver = lint_ops(
            "lint-tiny-face",
            json!([box_op(20.0, 20.0, 20.0, [0.0, 0.0, 0.0], "box")]),
            LintArgs { tiny_face_area: Some(500.0), short_edge: Some(25.0), ..Default::default() },
        );
        assert!(has(&sliver, "tiny_face"), "{sliver}");
        assert!(has(&sliver, "short_edge"), "{sliver}");
    }

    #[test]
    fn 門檻不合法回_usage() {
        let dir = test_dir("lint-bad-threshold");
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        api.create(&NewArgs { file: "p.d123".into(), force: false }).unwrap();
        let err = api
            .lint(&LintArgs { file: "p.d123".into(), min_wall: Some(-1.0), ..Default::default() })
            .unwrap_err();
        assert_eq!(err.code, Code::Usage);
        assert_eq!(err.field.as_deref(), Some("min_wall"));
    }

    #[test]
    fn raycast_量到盒壁厚() {
        // 10×10×10 實心盒的三角形（世界座標）＋頂/底面中心取樣
        let c = [
            DVec3::new(-5.0, -5.0, 0.0),
            DVec3::new(5.0, -5.0, 0.0),
            DVec3::new(5.0, 5.0, 0.0),
            DVec3::new(-5.0, 5.0, 0.0),
            DVec3::new(-5.0, -5.0, 10.0),
            DVec3::new(5.0, -5.0, 10.0),
            DVec3::new(5.0, 5.0, 10.0),
            DVec3::new(-5.0, 5.0, 10.0),
        ];
        let quads = [
            [0, 3, 2, 1], // 底（法向 -Z）
            [4, 5, 6, 7], // 頂（+Z）
            [0, 1, 5, 4], // 前（-Y）
            [2, 3, 7, 6], // 後（+Y）
            [1, 2, 6, 5], // 右（+X）
            [3, 0, 4, 7], // 左（-X）
        ];
        let mut tris = Vec::new();
        for q in quads {
            tris.push([c[q[0]], c[q[1]], c[q[2]]]);
            tris.push([c[q[0]], c[q[2]], c[q[3]]]);
        }
        let faces = vec![
            FaceInfo { index: 0, area: 100.0, center: [0.0, 0.0, 10.0], normal: [0.0, 0.0, 1.0], planar: true },
            FaceInfo { index: 1, area: 100.0, center: [0.0, 0.0, 0.0], normal: [0.0, 0.0, -1.0], planar: true },
        ];
        match min_wall_thickness(&tris, &faces) {
            WallMeasure::Measured(t) => assert!((t - 10.0).abs() < 1e-6, "t={t}"),
            _ => panic!("應量到壁厚"),
        }
        // 水密檢查：完整盒水密、拿掉一面不水密
        let full = geom::stl::check_watertight(&tris_f32(&tris), 1e-4);
        assert!(full.watertight, "{full:?}");
        let open = geom::stl::check_watertight(&tris_f32(&tris[..10]), 1e-4);
        assert!(!open.watertight, "{open:?}");
    }

    #[test]
    fn locale_每個規則都有_label() {
        let zh = include_str!("../../../assets/locales/zh-TW.toml");
        let en = include_str!("../../../assets/locales/en.toml");
        for rule in LINT_RULES {
            let section = format!("[lint.{rule}]");
            assert!(zh.contains(&section), "zh-TW 缺 {section}");
            assert!(en.contains(&section), "en 缺 {section}");
        }
    }
}
