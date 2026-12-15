//! 語意選擇器：用幾何語意（頂面、垂直邊、最長邊…）指涉面與邊，
//! 取代容易在特徵操作後失效的裸編號。與既有編號／`"all"` 並存、
//! 向後相容；解析在操作執行當下對當下網格做（世界座標，與 `query`
//! 回傳的面／邊資訊同一座標系），每次重跑重新解析。
//!
//! 語法：字串簡寫（`"top_face"`）或帶參數的物件
//! （`{"select":"faces_by_normal","normal":[0,0,1],"angle_deg":5}`）。
//! 單數選擇器（top_face、largest_face、face_near、longest_edge 等）
//! 必須恰好一筆：平局回 `E_AMBIGUOUS` 列候選、不自動挑；複數選擇器
//! 選到 0 筆回 `E_NOT_FOUND`（不提供 allow_empty，避免靜默建錯）。

use crate::topology::{EdgeInfo, FaceInfo};
use crate::{ApiError, Code};
use serde::Deserialize;

/// 面選擇器名稱（複數回全部符合、單數須唯一）。
pub const FACE_SELECTORS: &[&str] = &[
    "top_face",
    "bottom_face",
    "largest_face",
    "smallest_face",
    "vertical_faces",
    "horizontal_faces",
    "faces_by_normal",
    "planar_faces",
    "curved_faces",
    "face_near",
];

/// 邊選擇器名稱（複數回全部符合、單數須唯一）。
pub const EDGE_SELECTORS: &[&str] = &[
    "longest_edge",
    "shortest_edge",
    "vertical_edges",
    "horizontal_edges",
    "edges_by_dir",
    "closed_edges",
    "open_edges",
    "top_edges",
    "bottom_edges",
    "edge_near",
];

/// 角度容差預設值（度）。
const DEFAULT_ANGLE_DEG: f64 = 5.0;
/// `top_edges`／`bottom_edges` 的高度容差預設值（mm）。
const DEFAULT_TOL: f64 = 0.01;
/// 單數選擇器平局判定容差（量測值差在此之內視為平局）。
/// 量測值來自 f32 網格座標（面積、邊長、中心），浮點誤差隨量測值
/// 大小放大（面積 100 的誤差量級約 1e-4），且各平台 OCCT 網格化
/// 結果略有差異，所以用相對容差：`TIE_EPS * max(1, |最佳值|)`，
/// 不要用絕對 1e-6，否則正方體六面面積平局在部分平台會被誤判唯一。
const TIE_EPS: f64 = 1e-6;

fn tie_eps(best: f64) -> f64 {
    TIE_EPS * best.abs().max(1.0)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Selector {
    /// 字串簡寫，例如 `"top_face"`。
    Name(String),
    /// 帶參數的物件形式。
    Spec(SelectorSpec),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectorSpec {
    pub select: String,
    /// `faces_by_normal` 的目標法向（世界座標）。
    #[serde(default)]
    pub normal: Option<[f64; 3]>,
    /// `edges_by_dir` 的目標方向（世界座標，正反向皆算）。
    #[serde(default)]
    pub dir: Option<[f64; 3]>,
    /// `face_near`／`edge_near` 的目標點（世界座標）。
    #[serde(default)]
    pub point: Option<[f64; 3]>,
    /// 角度容差（度），預設 5。
    #[serde(default)]
    pub angle_deg: Option<f64>,
    /// `top_edges`／`bottom_edges` 的高度容差（mm），預設 0.01。
    #[serde(default)]
    pub tol: Option<f64>,
    /// `face_near`／`edge_near` 的最大距離（mm），超過視為找不到。
    #[serde(default)]
    pub max_dist: Option<f64>,
}

impl Selector {
    pub fn name(&self) -> &str {
        match self {
            Self::Name(n) => n,
            Self::Spec(s) => &s.select,
        }
    }

    fn spec(&self) -> SelectorSpec {
        match self {
            Self::Name(n) => SelectorSpec {
                select: n.clone(),
                normal: None,
                dir: None,
                point: None,
                angle_deg: None,
                tol: None,
                max_dist: None,
            },
            Self::Spec(s) => s.clone(),
        }
    }

    /// 這個選擇器選的是面還是邊；未知名稱回 `E_SCHEMA` 並列出可用名稱。
    pub fn kind(&self, field: &str) -> Result<SelectorKind, ApiError> {
        let name = self.name();
        if FACE_SELECTORS.contains(&name) {
            Ok(SelectorKind::Faces)
        } else if EDGE_SELECTORS.contains(&name) {
            Ok(SelectorKind::Edges)
        } else {
            Err(schema(
                field,
                format!("未知的選擇器：{name}"),
                format!(
                    "面選擇器：{}；邊選擇器：{}",
                    FACE_SELECTORS.join("、"),
                    EDGE_SELECTORS.join("、")
                ),
            ))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectorKind {
    Faces,
    Edges,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AllWord {
    All,
}

/// 面的選取：`"all"`、編號清單，或語意選擇器。
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum FacePick {
    All(AllWord),
    Indices(Vec<u32>),
    Select(Selector),
}

/// 邊的選取：`"all"`、編號清單，或語意選擇器。
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum EdgePick {
    All(AllWord),
    Indices(Vec<u32>),
    Select(Selector),
}

impl Default for EdgePick {
    fn default() -> Self {
        Self::Indices(Vec::new())
    }
}

impl EdgePick {
    /// 是否為空的編號清單（`edge_tweak` 省略 edges 時的預設）。
    pub fn is_empty_indices(&self) -> bool {
        matches!(self, Self::Indices(v) if v.is_empty())
    }
}

/// 單一面的選取：編號，或語意選擇器（解析須恰好一筆）。
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum FaceOne {
    Index(u32),
    Select(Selector),
}

fn schema(field: &str, message: String, hint: String) -> ApiError {
    ApiError::new(Code::Schema, message).with_hint(hint).with_field(field)
}

fn not_found(field: &str, message: String, hint: &str) -> ApiError {
    ApiError::new(Code::NotFound, message).with_hint(hint).with_field(field)
}

/// 編號清單檢查（空清單、超出範圍），訊息與既有 ops 一致。
fn check_indices(list: &[u32], count: usize, what: &str, field: &str) -> Result<(), ApiError> {
    if list.is_empty() {
        return Err(ApiError::new(Code::Schema, format!("{what}清單不可空")).with_field(field));
    }
    for &n in list {
        if n as usize >= count {
            return Err(ApiError::new(
                Code::NotFound,
                format!("{what}編號超出範圍：{n}，共 {count} 個"),
            )
            .with_hint("做過特徵後編號會改變，請重新 query，或改用語意選擇器")
            .with_field(field));
        }
    }
    Ok(())
}

/// 把面選取換成實際編號清單。`object_id` 只用於錯誤訊息。
pub fn resolve_face_pick(
    pick: &FacePick,
    faces: &[FaceInfo],
    object_id: &str,
    field: &str,
) -> Result<Vec<u32>, ApiError> {
    match pick {
        FacePick::All(_) => {
            let list: Vec<u32> = (0..faces.len() as u32).collect();
            check_indices(&list, faces.len(), "面", field)?;
            Ok(list)
        }
        FacePick::Indices(v) => {
            check_indices(v, faces.len(), "面", field)?;
            Ok(v.clone())
        }
        FacePick::Select(sel) => resolve_faces(sel, faces, object_id, field),
    }
}

/// 把邊選取換成實際編號清單。`allow_empty` 給 `edge_tweak` 用
/// （edges 省略時是空清單、改用 points）。
pub fn resolve_edge_pick(
    pick: &EdgePick,
    edges: &[EdgeInfo],
    object_id: &str,
    field: &str,
    allow_empty: bool,
) -> Result<Vec<u32>, ApiError> {
    match pick {
        EdgePick::All(_) => {
            let list: Vec<u32> = (0..edges.len() as u32).collect();
            check_indices(&list, edges.len(), "邊", field)?;
            Ok(list)
        }
        EdgePick::Indices(v) => {
            if v.is_empty() && allow_empty {
                return Ok(Vec::new());
            }
            check_indices(v, edges.len(), "邊", field)?;
            Ok(v.clone())
        }
        EdgePick::Select(sel) => resolve_edges(sel, edges, object_id, field),
    }
}

/// 把單一面選取換成編號；選擇器解析不是恰好一筆就報錯。
pub fn resolve_face_one(
    pick: &FaceOne,
    faces: &[FaceInfo],
    object_id: &str,
    field: &str,
) -> Result<u32, ApiError> {
    match pick {
        FaceOne::Index(n) => {
            check_indices(&[*n], faces.len(), "面", field)?;
            Ok(*n)
        }
        FaceOne::Select(sel) => {
            let list = resolve_faces(sel, faces, object_id, field)?;
            match list.len() {
                1 => Ok(list[0]),
                // 單數選擇器已在 resolve_faces 內處理平局；走到這裡的是
                // 複數選擇器選到多筆，列候選讓呼叫端改用單數選擇器消歧。
                _ => Err(ambiguous_faces(sel.name(), object_id, field, faces, &list)),
            }
        }
    }
}

// ---- 參數驗證 ----

struct Params {
    angle_deg: f64,
    tol: f64,
    max_dist: Option<f64>,
    normal: Option<[f64; 3]>,
    dir: Option<[f64; 3]>,
    point: Option<[f64; 3]>,
}

/// 驗證選擇器參數：不屬於該選擇器的參數、缺必填、非有限值都回
/// `E_SCHEMA`，不要默默忽略（與 ops 未知欄位同一原則）。
fn params(sel: &Selector, field: &str) -> Result<Params, ApiError> {
    let s = sel.spec();
    let name = s.select.as_str();
    // 每個選擇器允許的參數
    let allowed: &[&str] = match name {
        "top_face" | "bottom_face" | "vertical_faces" | "horizontal_faces" | "vertical_edges"
        | "horizontal_edges" => &["angle_deg"],
        "faces_by_normal" => &["normal", "angle_deg"],
        "edges_by_dir" => &["dir", "angle_deg"],
        "face_near" | "edge_near" => &["point", "max_dist"],
        "top_edges" | "bottom_edges" => &["tol"],
        _ => &[],
    };
    for (key, present) in [
        ("normal", s.normal.is_some()),
        ("dir", s.dir.is_some()),
        ("point", s.point.is_some()),
        ("angle_deg", s.angle_deg.is_some()),
        ("tol", s.tol.is_some()),
        ("max_dist", s.max_dist.is_some()),
    ] {
        if present && !allowed.contains(&key) {
            return Err(schema(
                field,
                format!("選擇器 {name} 不接受參數 {key}"),
                if allowed.is_empty() {
                    format!("{name} 不需要參數，寫成字串 \"{name}\" 即可")
                } else {
                    format!("{name} 可用的參數：{}", allowed.join("、"))
                },
            ));
        }
    }
    let angle_deg = s.angle_deg.unwrap_or(DEFAULT_ANGLE_DEG);
    if !angle_deg.is_finite() || !(0.0..=180.0).contains(&angle_deg) {
        return Err(schema(field, format!("angle_deg 必須在 0 到 180 之間（收到 {angle_deg}）"), "角度容差單位是度，預設 5".into()));
    }
    let tol = s.tol.unwrap_or(DEFAULT_TOL);
    if !tol.is_finite() || tol < 0.0 {
        return Err(schema(field, format!("tol 必須是非負有限數值（收到 {tol}）"), "tol 單位是 mm，預設 0.01".into()));
    }
    if let Some(m) = s.max_dist
        && (!m.is_finite() || m < 0.0)
    {
        return Err(schema(field, format!("max_dist 必須是非負有限數值（收到 {m}）"), "max_dist 單位是 mm".into()));
    }
    for (key, v) in [("normal", s.normal), ("dir", s.dir), ("point", s.point)] {
        if let Some(v) = v
            && v.iter().any(|c| !c.is_finite())
        {
            return Err(schema(field, format!("{key} 必須是有限數值"), format!("{key} 是世界座標 [x, y, z]（mm）")));
        }
    }
    // 必填參數
    let required = match name {
        "faces_by_normal" => Some(("normal", s.normal.is_some())),
        "edges_by_dir" => Some(("dir", s.dir.is_some())),
        "face_near" | "edge_near" => Some(("point", s.point.is_some())),
        _ => None,
    };
    if let Some((key, present)) = required
        && !present
    {
        return Err(schema(
            field,
            format!("選擇器 {name} 需要參數 {key}"),
            format!("寫法範例：{{\"select\":\"{name}\",\"{key}\":[0,0,1]}}"),
        ));
    }
    for (key, v) in [("normal", s.normal), ("dir", s.dir)] {
        if let Some(v) = v
            && v == [0.0; 3]
        {
            return Err(schema(field, format!("{key} 不能是零向量"), format!("{key} 是方向向量，例如 [0,0,1]")));
        }
    }
    Ok(Params { angle_deg, tol, max_dist: s.max_dist, normal: s.normal, dir: s.dir, point: s.point })
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 { [v[0] / l, v[1] / l, v[2] / l] } else { v }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    dot(d, d).sqrt()
}

// ---- 面選擇器 ----

fn face_line(f: &FaceInfo) -> String {
    format!(
        "面 {}（面積 {}、中心 [{}, {}, {}]、法向 [{}, {}, {}]）",
        f.index, f.area, f.center[0], f.center[1], f.center[2], f.normal[0], f.normal[1], f.normal[2]
    )
}

fn ambiguous_faces(
    name: &str,
    object_id: &str,
    field: &str,
    faces: &[FaceInfo],
    candidates: &[u32],
) -> ApiError {
    let list = candidates
        .iter()
        .take(10)
        .filter_map(|&i| faces.get(i as usize))
        .map(face_line)
        .collect::<Vec<_>>()
        .join("；");
    ApiError::new(
        Code::Ambiguous,
        format!("選擇器 {name} 在物件 {object_id} 上選到 {} 個面，無法決定用哪一個：{list}", candidates.len()),
    )
    .with_hint("改用 face_near 指定位置、faces_by_normal 指定法向，或先 query --faces 確認後給編號")
    .with_field(field)
}

fn no_faces(name: &str, object_id: &str, field: &str) -> ApiError {
    not_found(
        field,
        format!("選擇器 {name} 在物件 {object_id} 上沒有選到任何面"),
        "先用 query --faces 看法向與中心，或放寬 angle_deg",
    )
}

/// 單數面選擇器：從候選中以量測值挑極值，平局回 `E_AMBIGUOUS`。
fn pick_one_face(
    name: &str,
    object_id: &str,
    field: &str,
    faces: &[FaceInfo],
    candidates: Vec<usize>,
    measure: impl Fn(&FaceInfo) -> f64,
    maximize: bool,
) -> Result<Vec<u32>, ApiError> {
    if candidates.is_empty() {
        return Err(no_faces(name, object_id, field));
    }
    let values: Vec<f64> = candidates.iter().map(|&i| measure(&faces[i])).collect();
    let best = if maximize {
        values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
    } else {
        values.iter().copied().fold(f64::INFINITY, f64::min)
    };
    let tied: Vec<u32> = candidates
        .iter()
        .filter(|&&i| (measure(&faces[i]) - best).abs() <= tie_eps(best))
        .map(|&i| i as u32)
        .collect();
    if tied.len() > 1 {
        return Err(ambiguous_faces(name, object_id, field, faces, &tied));
    }
    Ok(tied)
}

pub fn resolve_faces(
    sel: &Selector,
    faces: &[FaceInfo],
    object_id: &str,
    field: &str,
) -> Result<Vec<u32>, ApiError> {
    let name = sel.name();
    if EDGE_SELECTORS.contains(&name) {
        return Err(schema(
            field,
            format!("{name} 是邊選擇器，不能用在面欄位"),
            format!("面選擇器：{}", FACE_SELECTORS.join("、")),
        ));
    }
    if !FACE_SELECTORS.contains(&name) {
        return Err(sel.kind(field).unwrap_err());
    }
    let p = params(sel, field)?;
    let cos_tol = p.angle_deg.to_radians().cos();
    let sin_tol = p.angle_deg.to_radians().sin();
    let all: Vec<usize> = (0..faces.len()).collect();
    let filter = |pred: &dyn Fn(&FaceInfo) -> bool| -> Vec<usize> {
        all.iter().copied().filter(|&i| pred(&faces[i])).collect()
    };
    let plural = |list: Vec<usize>| -> Result<Vec<u32>, ApiError> {
        if list.is_empty() {
            Err(no_faces(name, object_id, field))
        } else {
            Ok(list.into_iter().map(|i| i as u32).collect())
        }
    };
    match name {
        "top_face" => {
            let c = filter(&|f| f.planar && f.normal[2] >= cos_tol);
            pick_one_face(name, object_id, field, faces, c, |f| f.center[2], true)
        }
        "bottom_face" => {
            let c = filter(&|f| f.planar && f.normal[2] <= -cos_tol);
            pick_one_face(name, object_id, field, faces, c, |f| f.center[2], false)
        }
        "largest_face" => pick_one_face(name, object_id, field, faces, all, |f| f.area, true),
        "smallest_face" => pick_one_face(name, object_id, field, faces, all, |f| f.area, false),
        "vertical_faces" => plural(filter(&|f| f.planar && f.normal[2].abs() <= sin_tol)),
        "horizontal_faces" => plural(filter(&|f| f.planar && f.normal[2].abs() >= cos_tol)),
        "faces_by_normal" => {
            let n = unit(p.normal.expect("params 已驗必填"));
            // 零法向（曲面平均法向互相抵消）夾角無定義，任何容差都不含入；
            // 否則 dot=0 在容差 >90 度時會被誤選。
            plural(filter(&|f| {
                dot(f.normal, f.normal) > 0.0 && dot(unit(f.normal), n) >= cos_tol
            }))
        }
        "planar_faces" => plural(filter(&|f| f.planar)),
        "curved_faces" => plural(filter(&|f| !f.planar)),
        "face_near" => {
            let point = p.point.expect("params 已驗必填");
            let list = pick_one_face(name, object_id, field, faces, all, |f| dist(f.center, point), false)?;
            if let Some(max) = p.max_dist {
                let d = dist(faces[list[0] as usize].center, point);
                if d > max {
                    return Err(not_found(
                        field,
                        format!(
                            "選擇器 face_near 在物件 {object_id} 上最近的面 {} 距離 {d:.3} mm，超過 max_dist {max}",
                            list[0]
                        ),
                        "放寬 max_dist，或先 query --faces 確認面中心",
                    ));
                }
            }
            Ok(list)
        }
        _ => unreachable!("FACE_SELECTORS 已驗證"),
    }
}

// ---- 邊選擇器 ----

fn edge_line(e: &EdgeInfo) -> String {
    format!(
        "邊 {}（長度 {}、中點 [{}, {}, {}]{}）",
        e.index,
        e.length,
        e.mid[0],
        e.mid[1],
        e.mid[2],
        if e.closed { "、封閉" } else { "" }
    )
}

fn ambiguous_edges(
    name: &str,
    object_id: &str,
    field: &str,
    edges: &[EdgeInfo],
    candidates: &[u32],
) -> ApiError {
    let list = candidates
        .iter()
        .take(10)
        .filter_map(|&i| edges.get(i as usize))
        .map(edge_line)
        .collect::<Vec<_>>()
        .join("；");
    ApiError::new(
        Code::Ambiguous,
        format!("選擇器 {name} 在物件 {object_id} 上選到 {} 條邊，無法決定用哪一條：{list}", candidates.len()),
    )
    .with_hint("改用 edge_near 指定位置、edges_by_dir 指定方向，或先 query --edges 確認後給編號")
    .with_field(field)
}

fn no_edges(name: &str, object_id: &str, field: &str) -> ApiError {
    not_found(
        field,
        format!("選擇器 {name} 在物件 {object_id} 上沒有選到任何邊"),
        "先用 query --edges 看方向與中點，或放寬 angle_deg",
    )
}

fn pick_one_edge(
    name: &str,
    object_id: &str,
    field: &str,
    edges: &[EdgeInfo],
    candidates: Vec<usize>,
    measure: impl Fn(&EdgeInfo) -> f64,
    maximize: bool,
) -> Result<Vec<u32>, ApiError> {
    if candidates.is_empty() {
        return Err(no_edges(name, object_id, field));
    }
    let values: Vec<f64> = candidates.iter().map(|&i| measure(&edges[i])).collect();
    let best = if maximize {
        values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
    } else {
        values.iter().copied().fold(f64::INFINITY, f64::min)
    };
    let tied: Vec<u32> = candidates
        .iter()
        .filter(|&&i| (measure(&edges[i]) - best).abs() <= tie_eps(best))
        .map(|&i| i as u32)
        .collect();
    if tied.len() > 1 {
        return Err(ambiguous_edges(name, object_id, field, edges, &tied));
    }
    Ok(tied)
}

pub fn resolve_edges(
    sel: &Selector,
    edges: &[EdgeInfo],
    object_id: &str,
    field: &str,
) -> Result<Vec<u32>, ApiError> {
    let name = sel.name();
    if FACE_SELECTORS.contains(&name) {
        return Err(schema(
            field,
            format!("{name} 是面選擇器，不能用在邊欄位"),
            format!("邊選擇器：{}", EDGE_SELECTORS.join("、")),
        ));
    }
    if !EDGE_SELECTORS.contains(&name) {
        return Err(sel.kind(field).unwrap_err());
    }
    let p = params(sel, field)?;
    let cos_tol = p.angle_deg.to_radians().cos();
    let sin_tol = p.angle_deg.to_radians().sin();
    let all: Vec<usize> = (0..edges.len()).collect();
    let filter = |pred: &dyn Fn(&EdgeInfo) -> bool| -> Vec<usize> {
        all.iter().copied().filter(|&i| pred(&edges[i])).collect()
    };
    let plural = |list: Vec<usize>| -> Result<Vec<u32>, ApiError> {
        if list.is_empty() {
            Err(no_edges(name, object_id, field))
        } else {
            Ok(list.into_iter().map(|i| i as u32).collect())
        }
    };
    match name {
        "longest_edge" => pick_one_edge(name, object_id, field, edges, all, |e| e.length, true),
        "shortest_edge" => pick_one_edge(name, object_id, field, edges, all, |e| e.length, false),
        "vertical_edges" => {
            plural(filter(&|e| e.dir.is_some_and(|d| d[2].abs() >= cos_tol)))
        }
        "horizontal_edges" => {
            plural(filter(&|e| e.dir.is_some_and(|d| d[2].abs() <= sin_tol)))
        }
        "edges_by_dir" => {
            let d = unit(p.dir.expect("params 已驗必填"));
            plural(filter(&|e| e.dir.is_some_and(|ed| dot(ed, d).abs() >= cos_tol)))
        }
        "closed_edges" => plural(filter(&|e| e.closed)),
        "open_edges" => plural(filter(&|e| !e.closed)),
        "top_edges" | "bottom_edges" => {
            if edges.is_empty() {
                return Err(no_edges(name, object_id, field));
            }
            let extreme = if name == "top_edges" {
                edges.iter().map(|e| e.mid[2]).fold(f64::NEG_INFINITY, f64::max)
            } else {
                edges.iter().map(|e| e.mid[2]).fold(f64::INFINITY, f64::min)
            };
            plural(filter(&|e| (e.mid[2] - extreme).abs() <= p.tol))
        }
        "edge_near" => {
            let point = p.point.expect("params 已驗必填");
            let list = pick_one_edge(name, object_id, field, edges, all, |e| dist(e.mid, point), false)?;
            if let Some(max) = p.max_dist {
                let d = dist(edges[list[0] as usize].mid, point);
                if d > max {
                    return Err(not_found(
                        field,
                        format!(
                            "選擇器 edge_near 在物件 {object_id} 上最近的邊 {} 距離 {d:.3} mm，超過 max_dist {max}",
                            list[0]
                        ),
                        "放寬 max_dist，或先 query --edges 確認邊中點",
                    ));
                }
            }
            Ok(list)
        }
        _ => unreachable!("EDGE_SELECTORS 已驗證"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(index: usize, area: f64, center: [f64; 3], normal: [f64; 3], planar: bool) -> FaceInfo {
        FaceInfo { index, area, center, normal, planar }
    }

    /// 20×10×5 方塊的六個面（底面 z=0、頂面 z=5）＋一個曲面。
    fn box_faces() -> Vec<FaceInfo> {
        vec![
            face(0, 200.0, [0.0, 0.0, 0.0], [0.0, 0.0, -1.0], true), // 底
            face(1, 200.0, [0.0, 0.0, 5.0], [0.0, 0.0, 1.0], true),  // 頂
            face(2, 100.0, [0.0, -5.0, 2.5], [0.0, -1.0, 0.0], true),
            face(3, 100.0, [0.0, 5.0, 2.5], [0.0, 1.0, 0.0], true),
            face(4, 50.0, [-10.0, 0.0, 2.5], [-1.0, 0.0, 0.0], true),
            face(5, 50.0, [10.0, 0.0, 2.5], [1.0, 0.0, 0.0], true),
            face(6, 80.0, [0.0, 0.0, 2.5], [0.0, 0.0, 0.0], false), // 曲面
        ]
    }

    fn edge(index: usize, length: f64, mid: [f64; 3], closed: bool, dir: Option<[f64; 3]>) -> EdgeInfo {
        EdgeInfo { index, length, start: mid, end: mid, mid, closed, dir }
    }

    /// 方塊的邊（頂面四邊、底面四邊、四條垂直邊）＋一條封閉圓邊。
    fn box_edges() -> Vec<EdgeInfo> {
        vec![
            edge(0, 20.0, [0.0, -5.0, 5.0], false, Some([1.0, 0.0, 0.0])),
            edge(1, 20.0, [0.0, 5.0, 5.0], false, Some([1.0, 0.0, 0.0])),
            edge(2, 10.0, [-10.0, 0.0, 5.0], false, Some([0.0, 1.0, 0.0])),
            edge(3, 10.0, [10.0, 0.0, 5.0], false, Some([0.0, 1.0, 0.0])),
            edge(4, 20.0, [0.0, -5.0, 0.0], false, Some([1.0, 0.0, 0.0])),
            edge(5, 5.0, [10.0, 5.0, 2.5], false, Some([0.0, 0.0, 1.0])),
            edge(6, 5.0, [-10.0, -5.0, 2.5], false, Some([0.0, 0.0, 1.0])),
            edge(7, 31.4, [0.0, 0.0, 5.0], true, None),
        ]
    }

    fn sel(json: serde_json::Value) -> Selector {
        serde_json::from_value(json).unwrap()
    }

    fn faces_of(json: serde_json::Value) -> Result<Vec<u32>, ApiError> {
        resolve_faces(&sel(json), &box_faces(), "obj", "faces")
    }

    fn edges_of(json: serde_json::Value) -> Result<Vec<u32>, ApiError> {
        resolve_edges(&sel(json), &box_edges(), "obj", "edges")
    }

    #[test]
    fn 面選擇器_頂底垂直水平平面曲面() {
        assert_eq!(faces_of(serde_json::json!("top_face")).unwrap(), vec![1]);
        assert_eq!(faces_of(serde_json::json!("bottom_face")).unwrap(), vec![0]);
        assert_eq!(faces_of(serde_json::json!("vertical_faces")).unwrap(), vec![2, 3, 4, 5]);
        assert_eq!(faces_of(serde_json::json!("horizontal_faces")).unwrap(), vec![0, 1]);
        assert_eq!(faces_of(serde_json::json!("planar_faces")).unwrap(), vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(faces_of(serde_json::json!("curved_faces")).unwrap(), vec![6]);
    }

    #[test]
    fn 面選擇器_最大最小平局歧義() {
        // 最大面積 200 有底、頂兩面平局
        let err = faces_of(serde_json::json!("largest_face")).unwrap_err();
        assert_eq!(err.code, Code::Ambiguous);
        assert_eq!(err.field.as_deref(), Some("faces"));
        // 最小面積 50 有左右兩面平局
        assert_eq!(faces_of(serde_json::json!("smallest_face")).unwrap_err().code, Code::Ambiguous);
        // 面積差在相對容差內（200 × 1e-6 = 2e-4）仍算平局：
        // 網格量測的浮點誤差隨面積放大，各平台結果略有差異
        let mut faces = box_faces();
        faces[0].area = 200.0001;
        assert_eq!(
            resolve_faces(&sel(serde_json::json!("largest_face")), &faces, "o", "faces").unwrap_err().code,
            Code::Ambiguous
        );
        // 拿掉平局對手就唯一
        faces[0].area = 199.0;
        assert_eq!(resolve_faces(&sel(serde_json::json!("largest_face")), &faces, "o", "faces").unwrap(), vec![1]);
    }

    #[test]
    fn 面選擇器_依_法向與角度容差() {
        let v = faces_of(serde_json::json!({"select": "faces_by_normal", "normal": [0, 0, 1]})).unwrap();
        assert_eq!(v, vec![1]);
        // 法向不需單位向量
        let v = faces_of(serde_json::json!({"select": "faces_by_normal", "normal": [0, 0, 7]})).unwrap();
        assert_eq!(v, vec![1]);
        // 容差放大到 100 度會含垂直面
        let v = faces_of(serde_json::json!({"select": "faces_by_normal", "normal": [0, 0, 1], "angle_deg": 100})).unwrap();
        assert_eq!(v, vec![1, 2, 3, 4, 5]);
        // 沒有朝 (1,1,0) 的面
        let err = faces_of(serde_json::json!({"select": "faces_by_normal", "normal": [1, 1, 0]})).unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }

    #[test]
    fn 面選擇器_face_near_與_max_dist() {
        let v = faces_of(serde_json::json!({"select": "face_near", "point": [9, 0, 2]})).unwrap();
        assert_eq!(v, vec![5]);
        let err = faces_of(serde_json::json!({"select": "face_near", "point": [100, 0, 0], "max_dist": 10})).unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }

    #[test]
    fn 面選擇器_零筆與未知與錯參數() {
        // 全部平面時 curved_faces 零筆
        let faces: Vec<FaceInfo> = box_faces().into_iter().filter(|f| f.planar).collect();
        let err = resolve_faces(&sel(serde_json::json!("curved_faces")), &faces, "o", "faces").unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        // 未知名稱
        assert_eq!(faces_of(serde_json::json!("top_fce")).unwrap_err().code, Code::Schema);
        // 邊選擇器用在面欄位
        assert_eq!(faces_of(serde_json::json!("vertical_edges")).unwrap_err().code, Code::Schema);
        // 缺必填 normal
        assert_eq!(faces_of(serde_json::json!({"select": "faces_by_normal"})).unwrap_err().code, Code::Schema);
        // 不接受的參數
        assert_eq!(
            faces_of(serde_json::json!({"select": "top_face", "tol": 1})).unwrap_err().code,
            Code::Schema
        );
        // 零向量法向
        assert_eq!(
            faces_of(serde_json::json!({"select": "faces_by_normal", "normal": [0, 0, 0]})).unwrap_err().code,
            Code::Schema
        );
    }

    #[test]
    fn 頂面平局歧義列候選() {
        let mut faces = box_faces();
        faces.push(face(7, 50.0, [20.0, 0.0, 5.0], [0.0, 0.0, 1.0], true));
        let err = resolve_faces(&sel(serde_json::json!("top_face")), &faces, "o", "faces").unwrap_err();
        assert_eq!(err.code, Code::Ambiguous);
        assert!(err.message.contains("面 1") && err.message.contains("面 7"), "{}", err.message);
    }

    #[test]
    fn 邊選擇器_垂直水平封閉開放頂底() {
        assert_eq!(edges_of(serde_json::json!("vertical_edges")).unwrap(), vec![5, 6]);
        assert_eq!(edges_of(serde_json::json!("horizontal_edges")).unwrap(), vec![0, 1, 2, 3, 4]);
        assert_eq!(edges_of(serde_json::json!("closed_edges")).unwrap(), vec![7]);
        assert_eq!(edges_of(serde_json::json!("open_edges")).unwrap(), vec![0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(edges_of(serde_json::json!("top_edges")).unwrap(), vec![0, 1, 2, 3, 7]);
        assert_eq!(edges_of(serde_json::json!("bottom_edges")).unwrap(), vec![4]);
        // tol 放大含垂直邊中點（z=2.5，距頂 2.5）
        let v = edges_of(serde_json::json!({"select": "top_edges", "tol": 3})).unwrap();
        assert_eq!(v, vec![0, 1, 2, 3, 5, 6, 7]);
    }

    #[test]
    fn 邊選擇器_最長最短與平局() {
        assert_eq!(edges_of(serde_json::json!("longest_edge")).unwrap(), vec![7]);
        // 最短 5 有兩條垂直邊平局
        assert_eq!(edges_of(serde_json::json!("shortest_edge")).unwrap_err().code, Code::Ambiguous);
    }

    #[test]
    fn 邊選擇器_依方向正反皆算() {
        let v = edges_of(serde_json::json!({"select": "edges_by_dir", "dir": [1, 0, 0]})).unwrap();
        assert_eq!(v, vec![0, 1, 4]);
        let v = edges_of(serde_json::json!({"select": "edges_by_dir", "dir": [-1, 0, 0]})).unwrap();
        assert_eq!(v, vec![0, 1, 4]);
        let err = edges_of(serde_json::json!({"select": "edges_by_dir", "dir": [1, 1, 0]})).unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }

    #[test]
    fn 邊選擇器_edge_near_與錯誤() {
        let v = edges_of(serde_json::json!({"select": "edge_near", "point": [10, 5, 0]})).unwrap();
        assert_eq!(v, vec![5]);
        assert_eq!(edges_of(serde_json::json!("top_face")).unwrap_err().code, Code::Schema);
        assert_eq!(edges_of(serde_json::json!({"select": "edge_near"})).unwrap_err().code, Code::Schema);
        // 沒有封閉邊時零筆
        let edges: Vec<EdgeInfo> = box_edges().into_iter().filter(|e| !e.closed).collect();
        let err = resolve_edges(&sel(serde_json::json!("closed_edges")), &edges, "o", "edges").unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }

    #[test]
    fn pick_反序列化_舊格式與選擇器並存() {
        let all: EdgePick = serde_json::from_value(serde_json::json!("all")).unwrap();
        assert!(matches!(all, EdgePick::All(_)));
        let list: EdgePick = serde_json::from_value(serde_json::json!([1, 2])).unwrap();
        assert!(matches!(list, EdgePick::Indices(v) if v == vec![1, 2]));
        let name: FacePick = serde_json::from_value(serde_json::json!("top_face")).unwrap();
        assert!(matches!(name, FacePick::Select(_)));
        let spec: FacePick =
            serde_json::from_value(serde_json::json!({"select": "face_near", "point": [0, 0, 5]})).unwrap();
        assert!(matches!(spec, FacePick::Select(_)));
        let one: FaceOne = serde_json::from_value(serde_json::json!(5)).unwrap();
        assert!(matches!(one, FaceOne::Index(5)));
        let one: FaceOne = serde_json::from_value(serde_json::json!("top_face")).unwrap();
        assert!(matches!(one, FaceOne::Select(_)));
    }

    #[test]
    fn pick_解析_all_編號_超界_空清單() {
        let faces = box_faces();
        let pick: FacePick = serde_json::from_value(serde_json::json!("all")).unwrap();
        assert_eq!(resolve_face_pick(&pick, &faces, "o", "faces").unwrap().len(), 7);
        let pick: FacePick = serde_json::from_value(serde_json::json!([99])).unwrap();
        assert_eq!(resolve_face_pick(&pick, &faces, "o", "faces").unwrap_err().code, Code::NotFound);
        let pick: FacePick = serde_json::from_value(serde_json::json!([])).unwrap();
        assert_eq!(resolve_face_pick(&pick, &faces, "o", "faces").unwrap_err().code, Code::Schema);
        // edge_tweak 的空清單允許
        let pick = EdgePick::default();
        assert!(resolve_edge_pick(&pick, &box_edges(), "o", "edges", true).unwrap().is_empty());
        assert_eq!(
            resolve_edge_pick(&pick, &box_edges(), "o", "edges", false).unwrap_err().code,
            Code::Schema
        );
    }

    #[test]
    fn face_one_複數選擇器多筆歧義() {
        let pick: FaceOne = serde_json::from_value(serde_json::json!("vertical_faces")).unwrap();
        let err = resolve_face_one(&pick, &box_faces(), "o", "face").unwrap_err();
        assert_eq!(err.code, Code::Ambiguous);
        let pick: FaceOne = serde_json::from_value(serde_json::json!("top_face")).unwrap();
        assert_eq!(resolve_face_one(&pick, &box_faces(), "o", "face").unwrap(), 1);
    }
}
