//! 補齊桌面程式有、指令列原本沒有的操作：貼齊、智慧縮放、3D 文字、面轉草圖、邊微調、
//! 材質、顯示全部、取代草圖圖元、爆炸對象、尺寸標註。每個都直接對應一個 `session::Command`。

use super::{require_any, require_top, run_checked, solid_mesh_world, to_entities, EntitySpec, Factor, Mode};
use crate::selector::{resolve_edge_pick, EdgePick};
use crate::{ApiError, Code, Kernel};
use doc::annot::AnnotationKind;
use doc::{euler_deg_to_quat, SceneNode};
use geom::{MaterialSpec, Transform};
use session::{Command, Session};

/// 內建字型（與桌面程式同一份），含中英文；指令列不開放自訂字型檔。
pub(crate) const FONT: &[u8] = include_bytes!("../../../ui-kit/assets/fonts/SourceHanSansTC-Regular-subset.otf");

fn finite3(v: [f64; 3], what: &str) -> Result<(), ApiError> {
    if v.iter().any(|c| !c.is_finite()) {
        return Err(ApiError::new(Code::Schema, format!("{what}必須是有限數值")));
    }
    Ok(())
}

/// 面貼齊：移動最上層物件，讓來源面貼到目標面上（點與外法向都是世界座標）。
pub fn snap_face(
    session: &mut Session,
    kernel: &mut Kernel,
    id: &str,
    from_point: [f64; 3],
    from_normal: [f64; 3],
    to_point: [f64; 3],
    to_normal: [f64; 3],
) -> Result<String, ApiError> {
    require_top(&session.doc, &[id.to_owned()])?;
    for (v, w) in [(from_point, "from_point"), (from_normal, "from_normal"), (to_point, "to_point"), (to_normal, "to_normal")] {
        finite3(v, w)?;
    }
    if from_normal == [0.0; 3] || to_normal == [0.0; 3] {
        return Err(ApiError::new(Code::Schema, "法向量不能是零向量"));
    }
    run_checked(
        session,
        kernel,
        Command::SnapFace { id: id.to_owned(), from_point, from_normal, to_point, to_normal },
    )
}

/// 智慧縮放：在物件自身座標（不含縮放）套用逐軸倍率與位移。
pub fn smart_scale(session: &mut Session, kernel: &mut Kernel, id: &str, factor: Factor, offset: [f64; 3]) -> Result<String, ApiError> {
    require_top(&session.doc, &[id.to_owned()])?;
    let f = factor.vec();
    if f.iter().any(|c| !c.is_finite() || *c <= 0.0) {
        return Err(ApiError::new(Code::Schema, "倍率必須大於 0"));
    }
    finite3(offset, "offset")?;
    run_checked(session, kernel, Command::SmartScale { id: id.to_owned(), factor: f, offset })
}

/// 3D 文字：字串轉成輪廓後沿文字平面的 +Z 拉伸。文字平面由 `pos`、`rot_deg` 決定
/// （文字在局部 XY 平面、以原點為中心）；有 `host` 時依 `mode` 與主體做布林。
#[allow(clippy::too_many_arguments)]
pub fn text_extrude(
    session: &mut Session,
    kernel: &mut Kernel,
    text: &str,
    size: f64,
    dist: f64,
    angle_deg: f64,
    pos: [f64; 3],
    rot_deg: [f64; 3],
    host: Option<&str>,
    mode: Mode,
) -> Result<String, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::new(Code::Schema, "文字不能是空的"));
    }
    if !(size > 0.5) || !size.is_finite() {
        return Err(ApiError::new(Code::Schema, "文字高度必須大於 0.5 mm"));
    }
    if let Some(h) = host {
        require_top(&session.doc, &[h.to_owned()])?;
    }
    let contours = geom::text::text_contours(&[FONT], text, size, angle_deg).map_err(|e| ApiError::new(Code::Op, e))?;
    let mode = mode.to_session();
    // 與主體聯集／差集時讓文字微幅嵌入主體，避免共面布林（與桌面程式相同）
    let joins = matches!(mode.resolve(dist, host.is_some()), Some(geom::BoolOp::Union | geom::BoolOp::Cut));
    let embed = joins.then(|| (dist.abs() * 0.1).clamp(0.05, 0.25));
    let t = Transform { p: pos, q: euler_deg_to_quat(rot_deg), s: [1.0; 3] };
    run_checked(
        session,
        kernel,
        Command::TextExtrude { contours, t, dist, embed, host_id: host.map(str::to_owned), mode },
    )
}

/// 「2D 面」轉成一般可編輯草圖。
pub fn face_to_sketch(session: &mut Session, kernel: &mut Kernel, id: &str) -> Result<String, ApiError> {
    require_any(&session.doc, id)?;
    run_checked(session, kernel, Command::FaceToSketch { id: id.to_owned() })
}

/// 邊微調：`edges` 是實體拓撲邊（編號、`"all"` 或語意選擇器，選擇器
/// 以世界座標解析），`points` 是要移動的頂點（實體局部座標），
/// `delta` 是實體局部座標位移。
pub fn edge_tweak(
    session: &mut Session,
    kernel: &mut Kernel,
    id: &str,
    edges: &EdgePick,
    points: &[[f64; 3]],
    delta: [f64; 3],
) -> Result<String, ApiError> {
    require_top(&session.doc, &[id.to_owned()])?;
    if edges.is_empty_indices() && points.is_empty() {
        return Err(ApiError::new(Code::Schema, "edges 與 points 至少要給一個"));
    }
    finite3(delta, "delta")?;
    for p in points {
        finite3(*p, "points")?;
    }
    // 有給 edges 就解析並驗編號範圍（舊版不驗，超界會交給指令層）
    let edges = if edges.is_empty_indices() {
        Vec::new()
    } else {
        let (mesh, world) = solid_mesh_world(session, kernel, id)?;
        resolve_edge_pick(edges, &crate::topology::edges(&mesh, &world), id, "edges", true)?
    };
    run_checked(
        session,
        kernel,
        Command::EdgeTweak { id: id.to_owned(), edges, points: points.to_vec(), delta },
    )
}

/// 材質：`preset` 是材質預設 id，`overlay` 為真時仍用物件顏色（疊加）。
pub fn set_material(
    session: &mut Session,
    kernel: &mut Kernel,
    ids: &[String],
    preset: &str,
    overlay: bool,
    color: Option<&str>,
) -> Result<String, ApiError> {
    require_top(&session.doc, ids)?;
    let known = geom::material::MATERIAL_CATEGORIES.iter().flat_map(|c| c.items.iter()).any(|m| m.id == preset);
    if !known {
        let all: Vec<&str> = geom::material::MATERIAL_CATEGORIES.iter().flat_map(|c| c.items.iter().map(|m| m.id)).collect();
        return Err(ApiError::new(Code::Schema, format!("沒有這個材質：{preset}")).with_hint(format!("可用的材質：{}", all.join("、"))));
    }
    if let Some(c) = color
        && !super::is_hex_color(c)
    {
        return Err(ApiError::new(Code::Schema, format!("顏色格式不正確：{c}")).with_hint("請用 #rrggbb"));
    }
    run_checked(
        session,
        kernel,
        Command::SetMaterial {
            ids: ids.to_vec(),
            mat: MaterialSpec { preset: preset.to_owned(), overlay, custom: None },
            color: color.map(str::to_owned),
        },
    )
}

pub fn show_all(session: &mut Session, kernel: &mut Kernel) -> Result<String, ApiError> {
    run_checked(session, kernel, Command::ShowAll)
}

/// 整批取代草圖的圖元（約束不動；圖元 id 重新編號）。
pub fn set_sketch_entities(
    session: &mut Session,
    kernel: &mut Kernel,
    id: &str,
    entities: &[EntitySpec],
) -> Result<String, ApiError> {
    if !matches!(super::require_node(&session.doc, id)?, SceneNode::Sketch(_)) {
        return Err(ApiError::new(Code::Op, format!("物件 {id} 不是草圖")));
    }
    if entities.is_empty() {
        return Err(ApiError::new(Code::Schema, "草圖的圖元不能是空的"));
    }
    run_checked(session, kernel, Command::SetSketchEntities { id: id.to_owned(), entities: to_entities(entities) })
}

/// 爆炸對象：選兩個以上一般物件（實體、草圖、群組）也能爆炸；`percent` 0..=100。
pub fn set_explode_objects(session: &mut Session, kernel: &mut Kernel, ids: &[String], percent: f64) -> Result<String, ApiError> {
    require_top(&session.doc, ids)?;
    if !percent.is_finite() || !(0.0..=100.0).contains(&percent) {
        return Err(ApiError::new(Code::Schema, "百分比必須在 0 到 100 之間"));
    }
    run_checked(session, kernel, Command::SetExplodeObjects { ids: ids.to_vec(), percent })
}

pub fn add_annotation(session: &mut Session, kernel: &mut Kernel, kind: &AnnotationKind) -> Result<String, ApiError> {
    if matches!(kind, AnnotationKind::Other(_)) {
        return Err(ApiError::new(Code::Schema, "不認得的標註種類")
            .with_hint("kind 可用 dim、radius、angle、note、construct，欄位見 ops add_annotation"));
    }
    run_checked(session, kernel, Command::AddAnnotation { kind: kind.clone() })
}

pub fn remove_annotation(session: &mut Session, kernel: &mut Kernel, id: &str) -> Result<String, ApiError> {
    if !session.doc.annotations.iter().any(|a| a.id == id) {
        return Err(ApiError::new(Code::NotFound, format!("找不到標註：{id}")).with_hint("先用 info 查 annotations 的 id"));
    }
    run_checked(session, kernel, Command::RemoveAnnotation { id: id.to_owned() })
}

pub fn clear_annotations(session: &mut Session, kernel: &mut Kernel) -> Result<String, ApiError> {
    run_checked(session, kernel, Command::ClearAnnotations)
}
