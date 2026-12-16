//! 沿路徑移動：草圖圖元依曲率細分、跨草圖串接、弧長取樣與連續朝向。
//!
//! 文件層把每張草圖的每個圖元以完整父層變換轉到世界座標後放進
//! [`AnimScene::sketches`]；這裡只處理世界座標的點列。
//! - 端點接合容差（`join_tol`）與曲線近似誤差（`chord_tol`）分開。
//! - 超過容差時回報段號與間距，不自動補線；只有使用者插入的
//!   [`PathSeg::Bridge`] 才會連成直線。
//! - 朝向表沿弧長預先建好（平行移動框架），直接跳到任何位置都得到同一個朝向。

use super::math::{self, M4};
use super::{AnimDiag, AnimScene, DiagCode, PathMotion, PathOrient, PathSeg};
use crate::Quat;
use crate::sketch::{eval_bezier, polar2, spline_beziers};
use crate::{SketchEntity, Vec2, Vec3};
use std::f64::consts::TAU;

/// 單一圖元細分點數上限（避免容差極小時爆量）。
const MAX_SAMPLES: usize = 20_000;
/// 相鄰兩段切線夾角超過此值視為尖角（瞬時轉向）。
pub const CORNER_DEG: f64 = 15.0;

/// 依曲率細分草圖圖元（草圖平面 2D 座標），弦高誤差不超過 `chord_tol`。
/// 回傳點列依圖元自然方向；封閉圖元首尾重合。
pub fn sample_entity_adaptive(e: &SketchEntity, chord_tol: f64) -> Vec<Vec2> {
    let tol = if chord_tol.is_finite() && chord_tol > 0.0 {
        chord_tol
    } else {
        0.01
    };
    let arc_steps = |r: f64, span: f64| -> usize {
        let r = r.abs().max(1e-9);
        let c = (1.0 - (tol / r).min(1.0)).clamp(-1.0, 1.0);
        let step = (2.0 * c.acos()).max(1e-6);
        ((span.abs() / step).ceil() as usize).clamp(4, MAX_SAMPLES)
    };
    match e {
        SketchEntity::Line { a, b, .. } => vec![*a, *b],
        SketchEntity::Circle { c, r, .. } => {
            let n = arc_steps(*r, TAU).max(16);
            (0..=n)
                .map(|i| polar2(*c, *r, TAU * i as f64 / n as f64))
                .collect()
        }
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            let span = a1 - a0;
            let n = arc_steps(*r, span);
            (0..=n)
                .map(|i| polar2(*c, *r, a0 + span * i as f64 / n as f64))
                .collect()
        }
        SketchEntity::Ellipse { c, rx, ry, rot, .. } => {
            // 以較大半徑估步長（保守）。
            let n = arc_steps(rx.abs().max(ry.abs()), TAU).max(16);
            let (sn, cs) = rot.sin_cos();
            (0..=n)
                .map(|i| {
                    let t = TAU * i as f64 / n as f64;
                    let x = rx * t.cos();
                    let y = ry * t.sin();
                    [c[0] + x * cs - y * sn, c[1] + x * sn + y * cs]
                })
                .collect()
        }
        SketchEntity::Spline { pts, closed, .. } => {
            let mut out: Vec<Vec2> = Vec::new();
            for b in spline_beziers(pts, *closed) {
                if out.is_empty() {
                    out.push(b[0]);
                }
                flatten_bezier(&b, tol, 0, &mut out);
                if out.len() > MAX_SAMPLES {
                    break;
                }
            }
            out
        }
    }
}

fn flatten_bezier(b: &[Vec2; 4], tol: f64, depth: u32, out: &mut Vec<Vec2>) {
    // 控制點到弦的距離作為平坦度上界。
    let d = |p: Vec2| -> f64 {
        let (ax, ay) = (b[3][0] - b[0][0], b[3][1] - b[0][1]);
        let l = ax.hypot(ay);
        if l < 1e-12 {
            (p[0] - b[0][0]).hypot(p[1] - b[0][1])
        } else {
            ((p[0] - b[0][0]) * ay - (p[1] - b[0][1]) * ax).abs() / l
        }
    };
    let flat = d(b[1]).max(d(b[2])) * 0.75;
    if flat <= tol || depth >= 16 {
        out.push(b[3]);
        return;
    }
    let m = |p: Vec2, q: Vec2| [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5];
    let p01 = m(b[0], b[1]);
    let p12 = m(b[1], b[2]);
    let p23 = m(b[2], b[3]);
    let p012 = m(p01, p12);
    let p123 = m(p12, p23);
    let mid = eval_bezier(b, 0.5);
    flatten_bezier(&[b[0], p01, p012, mid], tol, depth + 1, out);
    flatten_bezier(&[mid, p123, p23, b[3]], tol, depth + 1, out);
}

/// 已解析的世界座標路徑。
#[derive(Clone, Debug)]
pub struct ResolvedPath {
    pub pts: Vec<Vec3>,
    /// 各點的累積弧長。
    pub cum: Vec<f64>,
    pub length: f64,
    pub closed: bool,
    /// 每段（pts[i]→pts[i+1]）起訖朝向；只有沿切線轉向時才有。
    pub frames: Option<Vec<(Quat, Quat)>>,
    /// 尖角位置（弧長）。
    pub corners: Vec<f64>,
}

impl ResolvedPath {
    fn locate(&self, s: f64) -> (usize, f64) {
        let s = s.clamp(0.0, self.length);
        let n = self.pts.len();
        // 二分搜尋 cum[i] <= s < cum[i+1]
        let i = match self
            .cum
            .binary_search_by(|v| v.partial_cmp(&s).unwrap_or(std::cmp::Ordering::Less))
        {
            Ok(i) => i.min(n - 2),
            Err(i) => i.saturating_sub(1).min(n - 2),
        };
        let seg = self.cum[i + 1] - self.cum[i];
        let u = if seg > 0.0 {
            ((s - self.cum[i]) / seg).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (i, u)
    }

    /// 弧長 `s` 處的位置。
    pub fn point_at(&self, s: f64) -> Vec3 {
        let (i, u) = self.locate(s);
        math::lerp3(self.pts[i], self.pts[i + 1], u)
    }

    /// 弧長 `s` 處的朝向（欄向量：x＝側向、y＝切線、z＝法向上）。
    pub fn frame_at(&self, s: f64) -> Quat {
        let Some(frames) = &self.frames else {
            return [0.0, 0.0, 0.0, 1.0];
        };
        let (i, u) = self.locate(s);
        let (a, b) = frames[i];
        math::quat_slerp(a, b, u)
    }
}

/// 建立切線框架：y＝切線、z＝向上提示對切線正交化、x＝y×z。
/// 向上提示與切線平行時依序改用世界 +Y、+X。
pub fn tangent_frame(t: Vec3, up: Vec3) -> Option<Quat> {
    let t = math::normalize(t)?;
    let cands = [up, [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
    for c in cands {
        let n = math::sub(c, math::scale3(t, math::dot(c, t)));
        if let Some(n) = math::normalize(n)
            && math::len(math::sub(c, math::scale3(t, math::dot(c, t)))) > 1e-6
        {
            let x = math::cross(t, n);
            return Some(math::mat_to_quat(&basis(x, t, n)));
        }
    }
    None
}

fn basis(x: Vec3, y: Vec3, z: Vec3) -> M4 {
    [
        x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

/// 把 `v` 用「把 `from` 轉到 `to` 的最小旋轉」轉過去。`from`、`to` 為單位向量。
fn min_rotate(v: Vec3, from: Vec3, to: Vec3, fallback_axis: Vec3) -> Vec3 {
    let c = math::dot(from, to).clamp(-1.0, 1.0);
    let axis = math::cross(from, to);
    let s = math::len(axis);
    if s < 1e-12 {
        if c > 0.0 {
            return v;
        }
        // 180° 反向：繞備用軸轉半圈。
        let m = math::rotation_about([0.0; 3], fallback_axis, std::f64::consts::PI);
        return math::transform_vector(&m, v);
    }
    let ang = s.atan2(c);
    let m = math::rotation_about([0.0; 3], axis, ang);
    math::transform_vector(&m, v)
}

/// 解析路徑規格：串接、檢查斷點、建立弧長表與朝向表。
pub fn resolve_path(
    spec: &PathMotion,
    scene: &AnimScene,
    action_id: &str,
) -> (Option<ResolvedPath>, Vec<AnimDiag>) {
    let mut diags = Vec::new();
    let diag = |code: DiagCode, detail: String| AnimDiag {
        action_id: Some(action_id.to_string()),
        target: None,
        code,
        detail,
    };
    let join_tol = if spec.join_tol.is_finite() && spec.join_tol >= 0.0 {
        spec.join_tol
    } else {
        0.01
    };
    if spec.segments.is_empty() {
        diags.push(diag(DiagCode::PathInvalid, "empty".into()));
        return (None, diags);
    }
    // 各段點列
    let mut parts: Vec<Option<Vec<Vec3>>> = Vec::new();
    for (i, seg) in spec.segments.iter().enumerate() {
        match seg {
            PathSeg::Bridge => {
                if i == 0
                    || i + 1 == spec.segments.len()
                    || matches!(spec.segments.get(i + 1), Some(PathSeg::Bridge))
                {
                    diags.push(diag(DiagCode::PathInvalid, format!("bridge {}", i + 1)));
                    return (None, diags);
                }
                parts.push(None);
            }
            PathSeg::Entity {
                sketch_id,
                entity_id,
                reversed,
            } => {
                let found = scene
                    .sketches
                    .get(sketch_id)
                    .and_then(|sk| sk.entities.iter().find(|(id, _, _)| id == entity_id));
                let Some((_, pts, _)) = found else {
                    diags.push(diag(
                        DiagCode::MissingPathEntity,
                        format!("{} {sketch_id}/{entity_id}", i + 1),
                    ));
                    return (None, diags);
                };
                let mut pts = pts.clone();
                if *reversed {
                    pts.reverse();
                }
                parts.push(Some(pts));
            }
        }
    }
    let mut pts: Vec<Vec3> = Vec::new();
    let mut pending_bridge = false;
    for (i, part) in parts.iter().enumerate() {
        match part {
            None => pending_bridge = true,
            Some(p) => {
                if p.is_empty() {
                    continue;
                }
                if pts.is_empty() {
                    pts.extend_from_slice(p);
                } else if pending_bridge {
                    pts.extend_from_slice(p);
                    pending_bridge = false;
                } else {
                    let last = *pts.last().unwrap_or(&p[0]);
                    let gap = math::dist(last, p[0]);
                    if gap > join_tol {
                        diags.push(diag(DiagCode::PathGap, format!("{}|{}|{gap:.4}", i, i + 1)));
                        return (None, diags);
                    }
                    pts.extend_from_slice(&p[1..]);
                }
            }
        }
    }
    // 去除零長段
    let mut clean: Vec<Vec3> = Vec::with_capacity(pts.len());
    for p in pts {
        if clean.last().is_none_or(|q| math::dist(*q, p) > 1e-9) {
            clean.push(p);
        }
    }
    if clean.len() < 2 {
        diags.push(diag(DiagCode::PathInvalid, "zero length".into()));
        return (None, diags);
    }
    let closed = math::dist(clean[0], *clean.last().unwrap_or(&clean[0])) <= join_tol.max(1e-9);
    if closed {
        let n = clean.len();
        clean[n - 1] = clean[0];
        if spec.closed_start > 0.0 && spec.closed_start < 1.0 {
            clean = rotate_closed(&clean, spec.closed_start);
        }
    }
    let mut cum = vec![0.0; clean.len()];
    for i in 1..clean.len() {
        cum[i] = cum[i - 1] + math::dist(clean[i - 1], clean[i]);
    }
    let length = *cum.last().unwrap_or(&0.0);
    if length <= 1e-9 {
        diags.push(diag(DiagCode::PathInvalid, "zero length".into()));
        return (None, diags);
    }
    let mut path = ResolvedPath {
        pts: clean,
        cum,
        length,
        closed,
        frames: None,
        corners: Vec::new(),
    };
    if let PathOrient::Tangent { up, .. } = &spec.orient {
        build_frames(&mut path, *up);
        if !path.corners.is_empty() {
            diags.push(diag(
                DiagCode::SharpCorner,
                path.corners
                    .iter()
                    .map(|s| format!("{s:.3}"))
                    .collect::<Vec<_>>()
                    .join(","),
            ));
        }
    }
    (Some(path), diags)
}

/// 閉環從弧長比例 `frac` 處開始。
fn rotate_closed(pts: &[Vec3], frac: f64) -> Vec<Vec3> {
    let n = pts.len();
    let mut cum = vec![0.0; n];
    for i in 1..n {
        cum[i] = cum[i - 1] + math::dist(pts[i - 1], pts[i]);
    }
    let s0 = cum[n - 1] * frac;
    let i = cum.iter().rposition(|c| *c <= s0).unwrap_or(0).min(n - 2);
    let seg = cum[i + 1] - cum[i];
    let u = if seg > 0.0 { (s0 - cum[i]) / seg } else { 0.0 };
    let start = math::lerp3(pts[i], pts[i + 1], u);
    let mut out = vec![start];
    out.extend_from_slice(&pts[i + 1..n - 1]);
    out.extend_from_slice(&pts[..=i]);
    out.push(start);
    out
}

fn build_frames(path: &mut ResolvedPath, up: Vec3) {
    let n = path.pts.len();
    let segs = n - 1;
    let tangents: Vec<Vec3> = (0..segs)
        .map(|i| {
            math::normalize(math::sub(path.pts[i + 1], path.pts[i])).unwrap_or([0.0, 1.0, 0.0])
        })
        .collect();
    // 每段一個平行移動框架。
    let mut seg_q: Vec<Quat> = Vec::with_capacity(segs);
    let first = tangent_frame(tangents[0], up).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    seg_q.push(first);
    let mut normal = math::column(&math::quat_to_mat(first), 2);
    for i in 1..segs {
        let (a, b) = (tangents[i - 1], tangents[i]);
        normal = min_rotate(normal, a, b, normal);
        // 重新正交化
        let n2 = math::normalize(math::sub(normal, math::scale3(b, math::dot(normal, b))))
            .unwrap_or(normal);
        normal = n2;
        let x = math::cross(b, n2);
        seg_q.push(math::mat_to_quat(&basis(x, b, n2)));
    }
    // 頂點：平滑處取兩側平均，尖角處保持兩側各自的框架（瞬時轉向）。
    let cos_corner = CORNER_DEG.to_radians().cos();
    let sharp = |i: usize| -> bool { math::dot(tangents[i - 1], tangents[i]) < cos_corner };
    let mut frames = Vec::with_capacity(segs);
    for i in 0..segs {
        let start = if i == 0 || sharp(i) {
            seg_q[i]
        } else {
            math::quat_slerp(seg_q[i - 1], seg_q[i], 0.5)
        };
        let end = if i + 1 == segs || sharp(i + 1) {
            seg_q[i]
        } else {
            math::quat_slerp(seg_q[i], seg_q[i + 1], 0.5)
        };
        frames.push((start, end));
    }
    path.corners = (1..segs)
        .filter(|&i| sharp(i))
        .map(|i| path.cum[i])
        .collect();
    path.frames = Some(frames);
}

/// 依序點選的圖元自動決定各段走向：第一段的走向由第二段決定
/// （取端點最接近的組合），其後每段的起點對上前一段的終點。
pub fn orient_segments(segs: &mut [PathSeg], scene: &AnimScene) {
    let ends = |seg: &PathSeg| -> Option<(Vec3, Vec3)> {
        let PathSeg::Entity {
            sketch_id,
            entity_id,
            ..
        } = seg
        else {
            return None;
        };
        let sk = scene.sketches.get(sketch_id)?;
        let (_, pts, _) = sk.entities.iter().find(|(id, _, _)| id == entity_id)?;
        Some((*pts.first()?, *pts.last()?))
    };
    let n = segs.len();
    if n == 0 {
        return;
    }
    // 第一段
    if n >= 2
        && let (Some((a0, a1)), Some((b0, b1))) = (ends(&segs[0]), ends(&segs[1]))
    {
        let fwd = math::dist(a1, b0).min(math::dist(a1, b1));
        let rev = math::dist(a0, b0).min(math::dist(a0, b1));
        if let PathSeg::Entity { reversed, .. } = &mut segs[0] {
            *reversed = rev < fwd;
        }
    }
    let mut cur_end = ends(&segs[0]).map(|(a, b)| {
        if matches!(segs[0], PathSeg::Entity { reversed: true, .. }) {
            a
        } else {
            b
        }
    });
    #[allow(clippy::needless_range_loop)]
    for i in 1..n {
        let Some((a, b)) = ends(&segs[i]) else {
            cur_end = None;
            continue;
        };
        if let Some(e) = cur_end {
            let rev = math::dist(e, b) < math::dist(e, a);
            if let PathSeg::Entity { reversed, .. } = &mut segs[i] {
                *reversed = rev;
            }
            cur_end = Some(if rev { a } else { b });
        } else {
            cur_end = Some(
                if matches!(segs[i], PathSeg::Entity { reversed: true, .. }) {
                    a
                } else {
                    b
                },
            );
        }
    }
}

/// 從已選的最後一段往前延伸：跨草圖找端點在容差內相接的圖元，
/// 遇分岔（兩條以上候選）、斷點或回到起點（閉環）即停。
pub fn auto_extend(segs: &mut Vec<PathSeg>, scene: &AnimScene, join_tol: f64) {
    let entity_pts = |sid: &str, eid: &str| -> Option<Vec<Vec3>> {
        let sk = scene.sketches.get(sid)?;
        sk.entities
            .iter()
            .find(|(id, _, _)| id == eid)
            .map(|(_, p, _)| p.clone())
    };
    let used = |segs: &[PathSeg], sid: &str, eid: &str| {
        segs.iter().any(|s| matches!(s, PathSeg::Entity { sketch_id, entity_id, .. } if sketch_id == sid && entity_id == eid))
    };
    let start_pt = segs.first().and_then(|s| match s {
        PathSeg::Entity {
            sketch_id,
            entity_id,
            reversed,
        } => {
            let p = entity_pts(sketch_id, entity_id)?;
            if *reversed {
                p.last().copied()
            } else {
                p.first().copied()
            }
        }
        _ => None,
    });
    for _ in 0..10_000 {
        let Some(PathSeg::Entity {
            sketch_id,
            entity_id,
            reversed,
        }) = segs.last().cloned()
        else {
            return;
        };
        let Some(p) = entity_pts(&sketch_id, &entity_id) else {
            return;
        };
        let Some(end) = (if reversed {
            p.first().copied()
        } else {
            p.last().copied()
        }) else {
            return;
        };
        if segs.len() > 1 && start_pt.is_some_and(|s| math::dist(s, end) <= join_tol) {
            return; // 閉環
        }
        let mut cands = Vec::new();
        let mut keys: Vec<&String> = scene.sketches.keys().collect();
        keys.sort();
        for sid in keys {
            let sk = &scene.sketches[sid];
            for (eid, pts, closed) in &sk.entities {
                if *closed || used(segs, sid, eid) {
                    continue;
                }
                let (Some(a), Some(b)) = (pts.first(), pts.last()) else {
                    continue;
                };
                if math::dist(*a, end) <= join_tol {
                    cands.push(PathSeg::Entity {
                        sketch_id: sid.clone(),
                        entity_id: eid.clone(),
                        reversed: false,
                    });
                } else if math::dist(*b, end) <= join_tol {
                    cands.push(PathSeg::Entity {
                        sketch_id: sid.clone(),
                        entity_id: eid.clone(),
                        reversed: true,
                    });
                }
            }
        }
        if cands.len() != 1 {
            return; // 斷點或分岔
        }
        segs.push(cands.remove(0));
    }
}

/// 反轉整條路徑：段序倒過來、每段方向也反轉。
pub fn reverse_segments(segs: &[PathSeg]) -> Vec<PathSeg> {
    segs.iter()
        .rev()
        .map(|s| match s {
            PathSeg::Entity {
                sketch_id,
                entity_id,
                reversed,
            } => PathSeg::Entity {
                sketch_id: sketch_id.clone(),
                entity_id: entity_id.clone(),
                reversed: !reversed,
            },
            PathSeg::Bridge => PathSeg::Bridge,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::SketchSource;

    #[test]
    fn arc_sampling_respects_chord_tolerance() {
        let e = SketchEntity::Arc {
            id: "a".into(),
            c: [0.0, 0.0],
            r: 100.0,
            a0: 0.0,
            a1: 1.5,
        };
        let pts = sample_entity_adaptive(&e, 0.01);
        for w in pts.windows(2) {
            let mid = [(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0];
            let sag = 100.0 - mid[0].hypot(mid[1]);
            assert!(sag <= 0.0101, "sagitta {sag}");
        }
    }

    fn scene_two_lines(gap: f64) -> AnimScene {
        let mut scene = AnimScene::default();
        scene.sketches.insert(
            "s1".into(),
            SketchSource {
                owner: None,
                entities: vec![("l1".into(), vec![[0.0, 0.0, 0.0], [100.0, 0.0, 0.0]], false)],
            },
        );
        scene.sketches.insert(
            "s2".into(),
            SketchSource {
                owner: None,
                entities: vec![(
                    "l2".into(),
                    vec![[100.0 + gap, 0.0, 50.0], [100.0 + gap, 0.0, 0.0]],
                    false,
                )],
            },
        );
        scene
    }

    fn spec(segs: Vec<PathSeg>) -> PathMotion {
        PathMotion {
            segments: segs,
            closed_start: 0.0,
            join_tol: 0.01,
            chord_tol: 0.01,
            base_local: [0.0; 3],
            align_start: false,
            orient: PathOrient::Fixed,
        }
    }

    #[test]
    fn orient_and_join_across_sketches() {
        let scene = scene_two_lines(0.0);
        let mut segs = vec![
            PathSeg::Entity {
                sketch_id: "s1".into(),
                entity_id: "l1".into(),
                reversed: false,
            },
            PathSeg::Entity {
                sketch_id: "s2".into(),
                entity_id: "l2".into(),
                reversed: false,
            },
        ];
        orient_segments(&mut segs, &scene);
        assert!(matches!(segs[1], PathSeg::Entity { reversed: true, .. }));
        let (p, d) = resolve_path(&spec(segs), &scene, "a");
        assert!(d.is_empty());
        let p = p.unwrap();
        assert!((p.length - 150.0).abs() < 1e-9);
        let q = p.point_at(125.0);
        assert!(math::dist(q, [100.0, 0.0, 25.0]) < 1e-9);
    }

    #[test]
    fn gap_reports_segment_and_distance() {
        let scene = scene_two_lines(0.5);
        let segs = vec![
            PathSeg::Entity {
                sketch_id: "s1".into(),
                entity_id: "l1".into(),
                reversed: false,
            },
            PathSeg::Entity {
                sketch_id: "s2".into(),
                entity_id: "l2".into(),
                reversed: true,
            },
        ];
        let (p, d) = resolve_path(&spec(segs.clone()), &scene, "a");
        assert!(p.is_none());
        assert_eq!(d[0].code, DiagCode::PathGap);
        assert!(d[0].detail.starts_with("1|2|0.5"));
        // 插入直線後可用
        let bridged = vec![segs[0].clone(), PathSeg::Bridge, segs[1].clone()];
        let (p, d) = resolve_path(&spec(bridged), &scene, "a");
        assert!(p.is_some() && d.is_empty());
    }

    #[test]
    fn auto_extend_stops_at_branch() {
        let mut scene = scene_two_lines(0.0);
        let mut segs = vec![PathSeg::Entity {
            sketch_id: "s1".into(),
            entity_id: "l1".into(),
            reversed: false,
        }];
        auto_extend(&mut segs, &scene, 0.01);
        assert_eq!(segs.len(), 2);
        // 加一條分岔
        scene.sketches.get_mut("s1").unwrap().entities.push((
            "l3".into(),
            vec![[100.0, 0.0, 0.0], [100.0, 50.0, 0.0]],
            false,
        ));
        let mut segs = vec![PathSeg::Entity {
            sketch_id: "s1".into(),
            entity_id: "l1".into(),
            reversed: false,
        }];
        auto_extend(&mut segs, &scene, 0.01);
        assert_eq!(segs.len(), 1);
    }

    #[test]
    fn tangent_frames_are_continuous_on_arc_and_flag_corner() {
        let mut scene = AnimScene::default();
        let arc = sample_entity_adaptive(
            &SketchEntity::Arc {
                id: "a".into(),
                c: [0.0, 0.0],
                r: 50.0,
                a0: -std::f64::consts::FRAC_PI_2,
                a1: 0.0,
            },
            0.01,
        );
        let mut pts: Vec<Vec3> = vec![[-100.0, -50.0, 0.0]];
        pts.extend(arc.iter().map(|p| [p[0], p[1], 0.0]));
        pts.push([50.0, 100.0, 0.0]);
        scene.sketches.insert(
            "s".into(),
            SketchSource {
                owner: None,
                entities: vec![("e".into(), pts, false)],
            },
        );
        let mut sp = spec(vec![PathSeg::Entity {
            sketch_id: "s".into(),
            entity_id: "e".into(),
            reversed: false,
        }]);
        sp.orient = PathOrient::Tangent {
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            relative: false,
        };
        let (p, d) = resolve_path(&sp, &scene, "a");
        let p = p.unwrap();
        assert!(d.is_empty(), "{d:?}");
        // 朝向沿弧長小步取樣不應突跳
        let mut prev = p.frame_at(0.0);
        let n = 2000;
        for i in 1..=n {
            let q = p.frame_at(p.length * i as f64 / n as f64);
            assert!(math::quat_angle_between(prev, q) < 0.02, "jump at {i}");
            prev = q;
        }
        // 終點的切線方向是 +Y
        let m = math::quat_to_mat(p.frame_at(p.length));
        assert!(math::dist(math::column(&m, 1), [0.0, 1.0, 0.0]) < 1e-6);
    }
}
