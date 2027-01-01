//! `nurbs`、`set_nurbs_points`：自由曲面（放樣、旋轉、掃掠）與控制點微調。
//!
//! 做法照桌面程式 `nurbs_ctrl.rs`：草圖先換成世界座標下的曲線，再交給 `nurbs` 套件算曲面。
//! 差別是沒有預覽與點選，斷面用草圖 id 直接指定。

use super::{require_node, run_checked};
use crate::{ApiError, Code, Kernel};
use doc::SceneNode;
use geom::nurbs::{NurbsCurveData, NurbsSurfaceData};
use geom::Geom;
use glam::{DMat4, DVec3};
use serde::Deserialize;
use session::{Command, Session};

/// 掃掠時，路徑的一端離斷面所在平面不超過這個距離（mm）就算接觸（與桌面程式相同）。
const SWEEP_TOUCH_TOL: f64 = 1.0;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NurbsKind {
    Loft,
    Revolve,
    Sweep,
    Pull,
}

pub struct NurbsSpec<'a> {
    pub kind: NurbsKind,
    pub sketch_ids: &'a [String],
    pub angle_deg: Option<f64>,
    pub axis: SketchAxis,
    pub capped: Option<bool>,
    /// 拉伸成面的距離（mm），負的往反方向。
    pub dist: Option<f64>,
}

/// 旋轉用的軸：取草圖局部座標的 x 或 y 軸（過草圖原點）。
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SketchAxis {
    X,
    #[default]
    Y,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct PointEdit {
    pub i: u32,
    pub j: u32,
    pub to: [f64; 3],
}

fn sketch_world(session: &Session, id: &str) -> Result<DMat4, ApiError> {
    Ok(session.doc.world_of(id).unwrap_or(DMat4::IDENTITY))
}

/// 把草圖換成世界座標下的曲線；順序與 `ids` 相同。
fn sections(session: &Session, kind: NurbsKind, ids: &[String]) -> Result<Vec<NurbsCurveData>, ApiError> {
    ids.iter()
        .map(|id| {
            let SceneNode::Sketch(sk) = require_node(&session.doc, id)? else {
                return Err(ApiError::new(Code::Op, format!("物件 {id} 不是草圖")));
            };
            let curve = if matches!(kind, NurbsKind::Sweep | NurbsKind::Loft) {
                // 掃掠與放樣的草圖可以是多個圖元首尾相接的封閉輪廓；旋轉只接受一個圖元
                NurbsCurveData::from_profile_entities(&sk.entities).map_err(|e| ApiError::new(Code::Op, e))?
            } else {
                let [entity] = sk.entities.as_slice() else {
                    return Err(ApiError::new(Code::Op, format!("草圖 {id} 必須恰好一個圖元才能旋轉成形")));
                };
                NurbsCurveData::from_entity(entity).map_err(|e| ApiError::new(Code::Op, e))?
            };
            Ok(curve.transformed(&sketch_world(session, id)?.to_cols_array()))
        })
        .collect()
}

/// 草圖的圖元與世界位置。
fn placed<'a>(session: &'a Session, id: &str) -> Result<(&'a [geom::SketchEntity], DMat4), ApiError> {
    match require_node(&session.doc, id)? {
        SceneNode::Sketch(sk) => Ok((&sk.entities, sketch_world(session, id)?)),
        _ => Err(ApiError::new(Code::Op, format!("物件 {id} 不是草圖"))),
    }
}

/// 草圖的線（開放或封閉）往草圖法向拉出去的面。
fn pull(session: &Session, id: &str, dist: Option<f64>) -> Result<NurbsSurfaceData, ApiError> {
    let dist = dist.ok_or_else(|| ApiError::new(Code::Schema, "pull 要給 dist（mm）"))?;
    let (entities, world) = placed(session, id)?;
    let by = (world.transform_vector3(DVec3::Z).normalize_or_zero() * dist).to_array();
    geom::nurbs::joined(entities)
        .and_then(|c| geom::nurbs::pulled(&c.transformed(&world.to_cols_array()), by))
        .map_err(|e| ApiError::new(Code::Op, e))
}

fn build(session: &Session, spec: &NurbsSpec<'_>) -> Result<NurbsSurfaceData, ApiError> {
    let (kind, ids, axis, angle_deg) = (spec.kind, spec.sketch_ids, spec.axis, spec.angle_deg.unwrap_or(360.0));
    let need = match kind {
        NurbsKind::Loft => ids.len() >= 2,
        NurbsKind::Revolve => ids.len() == 1,
        NurbsKind::Sweep => ids.len() == 2,
        NurbsKind::Pull => ids.len() == 1,
    };
    if !need {
        return Err(ApiError::new(
            Code::Schema,
            match kind {
                NurbsKind::Loft => "放樣需要至少兩張草圖（依序通過）",
                NurbsKind::Revolve => "旋轉成形需要恰好一張草圖",
                NurbsKind::Sweep => "掃掠需要恰好兩張草圖（斷面與路徑，順序不拘，封閉的當斷面）",
                NurbsKind::Pull => "拉伸成面需要恰好一張草圖",
            },
        )
        .with_hint("sketch_ids 是草圖 id 的清單，可用 $別名"));
    }
    if matches!(kind, NurbsKind::Pull) {
        return pull(session, &ids[0], spec.dist);
    }
    if matches!(kind, NurbsKind::Sweep) {
        let ((a, wa), (b, wb)) = (placed(session, &ids[0])?, placed(session, &ids[1])?);
        let around = geom::nurbs::sweep_around((a, &wa), (b, &wb), SWEEP_TOUCH_TOL).map_err(|e| ApiError::new(Code::Op, e))?;
        if let Some(surface) = around {
            return Ok(surface);
        }
    }
    let secs = sections(session, kind, ids)?;
    let err = |e: String| ApiError::new(Code::Op, e);
    match kind {
        NurbsKind::Loft => nurbs::loft(&secs).map_err(err),
        NurbsKind::Revolve => {
            if !(angle_deg > 0.0 && angle_deg <= 360.0) {
                return Err(ApiError::new(Code::Schema, "旋轉角度必須大於 0 且不超過 360 度"));
            }
            // 中心與軸都取草圖的世界座標，和曲線的座標系一致
            let world = sketch_world(session, &ids[0])?;
            let center = world.transform_point3(DVec3::ZERO).to_array();
            let dir = if matches!(axis, SketchAxis::X) { DVec3::X } else { DVec3::Y };
            let axis = world.transform_vector3(dir).normalize_or_zero().to_array();
            nurbs::revolve(&secs[0], center, axis, angle_deg).map_err(err)
        }
        NurbsKind::Sweep => {
            // 封閉的當斷面、開放的當路徑；同開同閉時照給的順序（第一張是斷面）
            let (p, q) = if !secs[0].is_closed() && secs[1].is_closed() { (1, 0) } else { (0, 1) };
            let world = sketch_world(session, &ids[p])?;
            let origin = world.transform_point3(DVec3::ZERO).to_array();
            let normal = world.transform_vector3(DVec3::Z).to_array();
            let (profile, path) = geom::nurbs::attach_sweep(&secs[p], &secs[q], origin, normal, SWEEP_TOUCH_TOL)
                .map_err(|_| ApiError::new(Code::Op, "路徑沒有接觸到斷面所在的面").with_hint("路徑的一端要落在斷面草圖的平面上（容差 1 mm）"))?;
            nurbs::sweep(&profile, &path).map_err(err)
        }
        NurbsKind::Pull => unreachable!("前面已經處理"),
    }
}

pub fn add_nurbs(
    session: &mut Session,
    kernel: &mut Kernel,
    spec: &NurbsSpec<'_>,
) -> Result<String, ApiError> {
    let surface = build(session, spec)?;
    // 沒指定時，能封口就封口成實體；明確要求封口卻封不起來才報錯
    let capped = match spec.capped {
        Some(true) if !surface.can_cap() => {
            return Err(ApiError::new(Code::Op, "這個曲面無法封口成實體").with_hint("斷面要封閉；或設 capped:false 只建曲面"));
        }
        Some(c) => c,
        None => surface.can_cap(),
    };
    run_checked(session, kernel, Command::AddNurbs { surface, capped })
}

/// 控制點能不能動、一起動的有哪些：封口曲面的端面要維持平面所以不動，接縫的首尾是同一點要一起動。
fn movable_group(s: &NurbsSurfaceData, capped: bool, i: usize, j: usize) -> Option<Vec<(usize, usize)>> {
    let (nu, nv) = (s.count_u as usize, s.count_v as usize);
    if capped && (j == 0 || j + 1 == nv) {
        return None;
    }
    if s.is_closed_u() && (i == 0 || i + 1 == nu) {
        return Some(vec![(0, j), (nu - 1, j)]);
    }
    Some(vec![(i, j)])
}

pub fn set_nurbs_points(
    session: &mut Session,
    kernel: &mut Kernel,
    id: &str,
    points: &[PointEdit],
) -> Result<String, ApiError> {
    if points.is_empty() {
        return Err(ApiError::new(Code::Schema, "points 不能是空的"));
    }
    let (mut surface, capped) = match require_node(&session.doc, id)? {
        SceneNode::Solid(s) => match &s.geom {
            Geom::Nurbs { surface, capped, .. } => (surface.clone(), *capped),
            _ => return Err(ApiError::new(Code::Op, format!("物件 {id} 不是自由曲面"))),
        },
        _ => return Err(ApiError::new(Code::Op, format!("物件 {id} 不是自由曲面"))),
    };
    for e in points {
        let (i, j) = (e.i as usize, e.j as usize);
        if i >= surface.count_u as usize || j >= surface.count_v as usize {
            return Err(ApiError::new(
                Code::NotFound,
                format!("控制點 ({i}, {j}) 超出範圍：共 {} × {}", surface.count_u, surface.count_v),
            )
            .with_hint("i 沿斷面（0..count_u），j 沿前進方向（0..count_v）"));
        }
        if e.to.iter().any(|c| !c.is_finite()) {
            return Err(ApiError::new(Code::Schema, "控制點座標必須是有限數值"));
        }
        let Some(group) = movable_group(&surface, capped, i, j) else {
            return Err(ApiError::new(Code::Op, format!("控制點 ({i}, {j}) 在封口的端面上，不可移動")));
        };
        for (a, b) in group {
            surface.set_point(a, b, e.to);
        }
    }
    run_checked(session, kernel, Command::SetNurbs { id: id.to_owned(), surface })
}
