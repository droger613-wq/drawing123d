//! 整張草圖的縮放，尺寸約束跟著換算。

use super::*;

/// 草圖圖元（含 2D 面輪廓點）縮放：回傳新圖元與新約束，輸入不動。
/// `factor` 兩軸都必須 > 0 且有限，`offset` 必須有限。
pub fn scale_sketch(
    entities: &[SketchEntity],
    constraints: &[SketchConstraint],
    factor: Vec2,
    offset: Vec2,
) -> Result<(Vec<SketchEntity>, Vec<SketchConstraint>), String> {
    if factor.iter().any(|v| !v.is_finite() || *v <= 0.0) || offset.iter().any(|v| !v.is_finite()) {
        return Err("尺寸必須大於 0".into());
    }
    let uniform = (factor[0] - factor[1]).abs() <= 1e-9 * factor[0].max(factor[1]);
    let at = |p: Vec2| [factor[0] * p[0] + offset[0], factor[1] * p[1] + offset[1]];

    let mut out: Vec<SketchEntity> = Vec::with_capacity(entities.len());
    for e in entities {
        out.push(match e {
            SketchEntity::Line { id, a, b } => SketchEntity::Line { id: id.clone(), a: at(*a), b: at(*b) },
            SketchEntity::Circle { id, c, r } => {
                if uniform {
                    SketchEntity::Circle { id: id.clone(), c: at(*c), r: r * factor[0] }
                } else {
                    SketchEntity::Ellipse { id: id.clone(), c: at(*c), rx: r * factor[0], ry: r * factor[1], rot: 0.0 }
                }
            }
            SketchEntity::Arc { id, c, r, a0, a1 } => {
                if !uniform {
                    return Err("非等比縮放不支援圓弧（會變成橢圓弧）：請等比縮放，或先刪除圓弧".into());
                }
                SketchEntity::Arc { id: id.clone(), c: at(*c), r: r * factor[0], a0: *a0, a1: *a1 }
            }
            SketchEntity::Ellipse { id, c, rx, ry, rot } => {
                let (rx2, ry2, rot2) = scale_ellipse_axes(*rx, *ry, *rot, factor);
                SketchEntity::Ellipse { id: id.clone(), c: at(*c), rx: rx2, ry: ry2, rot: rot2 }
            }
            SketchEntity::Spline { id, pts, closed } => SketchEntity::Spline {
                id: id.clone(),
                pts: pts.iter().map(|p| at(*p)).collect(),
                closed: *closed,
            },
        });
    }

    let mut cons: Vec<SketchConstraint> = Vec::with_capacity(constraints.len());
    for c in constraints {
        let mut c = c.clone();
        if uniform {
            match &mut c {
                SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. } => {
                    *value *= factor[0];
                }
                _ => {}
            }
            cons.push(c);
            continue;
        }
        if c.is_enabled() {
            match &c {
                SketchConstraint::Radius { .. } => {
                    return Err("非等比縮放不支援半徑約束（圓會變成橢圓）：請等比縮放，或先刪除半徑約束".into());
                }
                SketchConstraint::Tangent { .. } => {
                    return Err("非等比縮放會破壞相切約束：請等比縮放，或先停用／刪除該約束".into());
                }
                SketchConstraint::Perpendicular { a, b, .. } => {
                    let dir = |id: &str| {
                        find(&out, id).and_then(line_of).map(|(p, q)| sub2(q, p))
                    };
                    if let (Some(u), Some(v)) = (dir(a), dir(b)) {
                        let cos = dot2(u, v) / (len2(u) * len2(v)).max(1e-12);
                        if cos.abs() > 1e-6 {
                            return Err("非等比縮放會破壞垂直約束：請等比縮放，或先停用／刪除該約束".into());
                        }
                    }
                }
                SketchConstraint::Equal { a, b, .. } => {
                    let measure = |id: &str| match find(&out, id) {
                        Some(SketchEntity::Line { a: p, b: q, .. }) => Some(dist2(*p, *q)),
                        Some(SketchEntity::Circle { r, .. }) | Some(SketchEntity::Arc { r, .. }) => Some(*r),
                        _ => None,
                    };
                    match (measure(a), measure(b)) {
                        (Some(x), Some(y)) if (x - y).abs() <= 1e-6 * x.max(y).max(1.0) => {}
                        _ => {
                            return Err("非等比縮放會破壞相等約束：請等比縮放，或先停用／刪除該約束".into());
                        }
                    }
                }
                _ => {}
            }
        }
        match &mut c {
            SketchConstraint::Distance { a, b, value, axis, .. } => {
                // 依縮放後的兩點距離重算，尺寸約束跟著新形狀走（水平／垂直距只量那個軸）。
                // 參照不到的點（舊檔殘留約束）維持原值，求解時本來就會 failed。
                if let (Some(pa), Some(pb)) = (scale_point_of(&out, a), scale_point_of(&out, b)) {
                    *value = axis.measure(pa, pb);
                }
            }
            SketchConstraint::Angle { a, b, value, .. } => {
                let dir = |id: &str| find(&out, id).and_then(line_of).map(|(p, q)| sub2(q, p));
                if let (Some(u), Some(v)) = (dir(a), dir(b)) {
                    let cos = (dot2(u, v) / (len2(u) * len2(v)).max(1e-12)).clamp(-1.0, 1.0);
                    *value = cos.acos();
                }
            }
            _ => {}
        }
        cons.push(c);
    }
    Ok((out, cons))
}

/// `scale_sketch` 用的取點：比求解器的 `point_of` 多認 Ellipse 圓心
/// （圓非等比縮放後變橢圓，Distance 參照它的圓心仍要能重算）。
pub(super) fn scale_point_of(ents: &[SketchEntity], r: &PointRef) -> Option<Vec2> {
    let e = find(ents, &r.entity)?;
    match (e, r.point) {
        (SketchEntity::Ellipse { c, .. }, EndPoint::Center) => Some(*c),
        _ => point_of(e, r.point),
    }
}

/// 橢圓逐軸縮放：A = diag(f) * R(rot) * diag(rx, ry)，新橢圓由
/// M = A * A^T 的特徵分解給出（半軸 = 特徵值平方根、rot = 主軸方向）。
pub(super) fn scale_ellipse_axes(rx: f64, ry: f64, rot: f64, factor: Vec2) -> (f64, f64, f64) {
    let (sn, cs) = rot.sin_cos();
    // A 的兩欄：主軸與次軸縮放後的方向向量
    let u = [factor[0] * rx * cs, factor[1] * rx * sn];
    let v = [-factor[0] * ry * sn, factor[1] * ry * cs];
    let m00 = u[0] * u[0] + v[0] * v[0];
    let m01 = u[0] * u[1] + v[0] * v[1];
    let m11 = u[1] * u[1] + v[1] * v[1];
    let trace = m00 + m11;
    let disc = ((m00 - m11) * 0.5).hypot(m01);
    let l_max = (trace * 0.5 + disc).max(0.0);
    let l_min = (trace * 0.5 - disc).max(0.0);
    // 主軸方向角：對稱矩陣的標準公式
    let rot2 = 0.5 * (2.0 * m01).atan2(m00 - m11);
    (l_max.sqrt(), l_min.sqrt(), rot2)
}
