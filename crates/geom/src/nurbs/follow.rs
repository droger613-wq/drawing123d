//! 斷面沿著由直線與圓弧接成的路徑走：直線的尖角照角平分面斜接，相切的圓弧照實轉彎。
//!
//! 斷面留在草圖畫的位置，離路徑多遠就一路保持多遠。結果是 `split` 曲面，
//! 每個轉折各自成一個面。

use super::{LOOP_JOIN_TOL, NurbsCurveData, NurbsSurfaceData};
use crate::SketchEntity;
use crate::sketch::{entity_ends, is_closed_entity};
use glam::{DMat4, DVec2, DVec3};
use std::f64::consts::{FRAC_PI_2, TAU};

/// 轉角小於這個弧度（約 0.6°）當作平滑相接。
const SMOOTH: f64 = 0.01;
/// 折返到這個程度（夾角小於約 20°）斜接會伸得太長。
const SHARPEST: f64 = -0.94;

#[derive(Clone, Copy, Debug)]
enum Piece {
    Line(DVec2, DVec2),
    /// 圓心、半徑、起角、掃角（順時針為負）。
    Arc(DVec2, f64, f64, f64),
}

impl Piece {
    fn at(&self, t: f64) -> DVec2 {
        match *self {
            Self::Line(a, b) => a.lerp(b, t),
            Self::Arc(c, r, a, sweep) => c + DVec2::from_angle(a + sweep * t) * r,
        }
    }

    fn dir(&self, t: f64) -> DVec2 {
        match *self {
            Self::Line(a, b) => (b - a).normalize_or_zero(),
            Self::Arc(_, _, a, sweep) => DVec2::from_angle(a + sweep * t).perp() * sweep.signum(),
        }
    }

    fn reversed(self) -> Self {
        match self {
            Self::Line(a, b) => Self::Line(b, a),
            Self::Arc(c, r, a, sweep) => Self::Arc(c, r, a + sweep, -sweep),
        }
    }

    fn is_arc(&self) -> bool {
        matches!(self, Self::Arc(..))
    }

    /// 和平面 `n·p = d` 相交的位置（0 到 1，含兩端貼著平面的情況）。
    fn crossings(&self, n: DVec3, d: f64, tol: f64) -> Vec<f64> {
        let n = n.truncate();
        let inside = match *self {
            Self::Line(a, b) => vec![(d - n.dot(a)) / n.dot(b - a)],
            Self::Arc(c, r, a, sweep) => {
                let (middle, open) = (n.to_angle(), ((d - n.dot(c)) / (r * n.length())).acos());
                [middle + open, middle - open].map(|at| ((at - a) * sweep.signum()).rem_euclid(TAU) / sweep.abs()).to_vec()
            }
        };
        let ends = [0.0, 1.0].into_iter().filter(|t| (n.dot(self.at(*t)) - d).abs() <= tol);
        inside.into_iter().filter(|t| (0.0..=1.0).contains(t)).chain(ends).collect()
    }
}

/// 首尾相接的圖元依序排好；第二個值是要不要反過來走，最後回傳是不是封閉。
pub(super) fn in_order(ents: &[SketchEntity]) -> Option<(Vec<(&SketchEntity, bool)>, bool)> {
    if let [only] = ents {
        return Some((vec![(only, false)], is_closed_entity(only)));
    }
    let ends: Vec<[DVec2; 2]> = ents
        .iter()
        .map(|e| match entity_ends(e).as_slice() {
            [a, b] => Some([DVec2::from_array(*a), DVec2::from_array(*b)]),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let near = |a: DVec2, b: DVec2| a.distance(b) < LOOP_JOIN_TOL;
    let touching = |p: DVec2| ends.iter().flatten().filter(|q| near(p, **q)).count();
    if ends.iter().flatten().any(|p| touching(*p) > 2) {
        return None;
    }
    // 從沒有接到別人的那一端開始；都有接就是封閉的
    let loose = (0..ends.len()).flat_map(|i| [(i, false), (i, true)]).find(|&(i, back)| touching(ends[i][usize::from(back)]) == 1);
    let first = loose.unwrap_or((0, false));
    let mut order = vec![first];
    while order.len() < ends.len() {
        let (i, back) = order[order.len() - 1];
        let tip = ends[i][usize::from(!back)];
        let left = |j: &usize| order.iter().all(|(k, _)| k != j);
        let next = (0..ends.len()).filter(left).find_map(|j| [false, true].into_iter().find(|b| near(ends[j][usize::from(*b)], tip)).map(|b| (j, b)))?;
        order.push(next);
    }
    let (last, back) = order[order.len() - 1];
    let closed = near(ends[last][usize::from(!back)], ends[first.0][usize::from(first.1)]);
    Some((order.into_iter().map(|(i, back)| (&ents[i], back)).collect(), closed))
}

fn pieces(path: &[SketchEntity]) -> Result<(Vec<Piece>, bool), String> {
    let (order, closed) = in_order(path).ok_or("路徑要是一條首尾相接、沒有分岔的線")?;
    let piece = |(e, back): (&SketchEntity, bool)| {
        let p = match e {
            SketchEntity::Line { a, b, .. } => Piece::Line(DVec2::from_array(*a), DVec2::from_array(*b)),
            SketchEntity::Arc { c, r, a0, a1, .. } => Piece::Arc(DVec2::from_array(*c), *r, *a0, a1 - a0),
            SketchEntity::Circle { c, r, .. } => Piece::Arc(DVec2::from_array(*c), *r, 0.0, TAU),
            _ => return Err("有轉角的路徑只能用直線和圓弧".to_owned()),
        };
        Ok(if back { p.reversed() } else { p })
    };
    Ok((order.into_iter().map(piece).collect::<Result<_, _>>()?, closed))
}

/// 斷面在路徑上的起點：位置與前進方向。開放的路徑從碰到斷面的那一端走起。
fn start(path: &mut [Piece], closed: bool, center: DVec3, n: DVec3, d: f64, tol: f64) -> Result<(DVec2, DVec2), String> {
    let mut spots: Vec<(usize, f64)> = Vec::new();
    if closed {
        spots.extend(path.iter().enumerate().flat_map(|(i, p)| p.crossings(n, d, tol).into_iter().map(move |t| (i, t))));
    } else {
        spots.extend([(0, 0.0), (path.len() - 1, 1.0)].into_iter().filter(|&(i, t)| (n.truncate().dot(path[i].at(t)) - d).abs() <= tol));
    }
    // 一樣近的（轉角上）取和斷面垂直的那一段
    let score = |&(i, t): &(usize, f64)| path[i].at(t).extend(0.0).distance(center) - path[i].dir(t).dot(n.truncate()).abs() * 1e-3;
    let (i, t) = spots.into_iter().min_by(|a, b| score(a).total_cmp(&score(b))).ok_or("路徑沒有接觸到斷面所在的面")?;
    let (at, dir) = (path[i].at(t), path[i].dir(t));
    if !closed && t > 0.5 {
        path.reverse();
        path.iter_mut().for_each(|p| *p = p.reversed());
        return Ok((at, -dir));
    }
    Ok((at, dir))
}

/// 兩段相接處，斷面往旁邊伸的方向；斜接的比 1 長。
fn corner(before: &Piece, after: &Piece) -> Result<DVec2, String> {
    let (a, b) = (before.dir(1.0), after.dir(0.0));
    if a.angle_to(b).abs() < SMOOTH {
        return Ok(if before.is_arc() { a.perp() } else { b.perp() });
    }
    if before.is_arc() || after.is_arc() {
        return Err("圓弧和相鄰的線要相切；尖角只能是直線接直線".into());
    }
    if a.dot(b) < SHARPEST {
        return Err("路徑折返得太尖，斜接不起來".into());
    }
    Ok((a.perp() + b.perp()) / (1.0 + a.dot(b)))
}

/// 一段路徑的控制點（不含起點那一排）與權重；`sections` 是頭尾兩個斷面。
fn rows(piece: &Piece, from: &[DVec3], to: &[DVec3], lines_only: bool) -> Result<Vec<(Vec<DVec3>, f64)>, String> {
    const TOO_TIGHT: &str = "轉角太急或路徑太短，斷面會疊到自己";
    match *piece {
        Piece::Line(..) => {
            let dir = piece.dir(0.0).extend(0.0);
            if from.iter().zip(to).any(|(a, b)| (*b - *a).dot(dir) < 1e-6) {
                return Err(TOO_TIGHT.into());
            }
            let middle = (!lines_only).then(|| (from.iter().zip(to).map(|(a, b)| (*a + *b) / 2.0).collect(), 1.0));
            Ok(middle.into_iter().chain([(to.to_vec(), 1.0)]).collect())
        }
        Piece::Arc(c, r, a, sweep) => {
            let (c, out) = (c.extend(0.0), DVec2::from_angle(a).extend(0.0));
            if from.iter().any(|p| (*p - c).dot(out) < 1e-6 * r.max(1.0)) {
                return Err(TOO_TIGHT.into());
            }
            let n = (sweep.abs() / FRAC_PI_2 - 1e-9).ceil().max(1.0);
            let half = sweep / n / 2.0;
            let turned = |angle: f64, grow: f64| -> Vec<DVec3> {
                let spin = DVec2::from_angle(angle);
                from.iter().map(|p| (spin.rotate((*p - c).truncate()) * grow).extend(p.z) + c).collect()
            };
            let mut out = Vec::new();
            for k in 0..n as usize {
                let at = half * (2 * k) as f64;
                out.push((turned(at + half, 1.0 / half.cos()), half.cos()));
                out.push((turned(at + half * 2.0, 1.0), 1.0));
            }
            Ok(out)
        }
    }
}

/// `profile` 是世界座標的斷面，`origin`、`normal` 是它所在的平面；`path` 是草圖座標，用 `world` 擺放。
pub(super) fn follow(
    profile: &NurbsCurveData,
    (origin, normal): (DVec3, DVec3),
    path: &[SketchEntity],
    world: &DMat4,
    tol: f64,
) -> Result<NurbsSurfaceData, String> {
    let (mut path, closed) = pieces(path)?;
    let local = world.inverse();
    let points: Vec<DVec3> = profile.points.iter().map(|p| local.transform_point3(DVec3::from_array(*p))).collect();
    let n = world.transpose().transform_vector3(normal).normalize_or_zero();
    let d = n.dot(local.transform_point3(origin));
    let center = local.transform_point3(DVec3::from_array(super::profile_center(profile)));
    let (at, dir) = start(&mut path, closed, center, n, d, tol)?;
    let square = dir.dot(n.truncate()).abs();
    if square < 0.05 {
        if n.truncate().length() < 0.05 {
            return Err("斷面和路徑在同一或平行的平面上，無法繞轉角；請改在垂直於路徑的平面上畫斷面".into());
        }
        return Err("斷面平面沿著路徑方向平行，無法掃出厚度；請改在垂直於路徑的平面上畫斷面".into());
    }
    // 斜的切口只有開頭是直線時留得住，其他地方都和路徑垂直
    let slanted = !closed && !path[0].is_arc();
    if !slanted && square < 0.999 {
        let deg = square.clamp(0.0, 1.0).asin().to_degrees().round() as i32;
        if closed {
            return Err(format!("封閉路徑繞轉角時，斷面要和路徑垂直（90°），目前夾角約 {deg}°；請改在垂直於路徑的平面上畫斷面"));
        }
        return Err(format!("從圓弧開始的路徑，斷面要和起點切線垂直（90°），目前夾角約 {deg}°；請改在垂直於起點切線的平面上畫斷面"));
    }
    if closed {
        // 從轉角開始，接縫才不會落在平的面中間
        let turn = (0..path.len()).find(|&i| path[(i + path.len() - 1) % path.len()].dir(1.0).angle_to(path[i].dir(0.0)).abs() >= SMOOTH);
        path.rotate_left(turn.unwrap_or(0));
    }

    let section = |p: DVec2, side: DVec2, along: DVec2| -> Vec<DVec3> {
        points
            .iter()
            .map(|q| {
                let off = q.truncate() - at;
                (p + side * off.dot(dir.perp()) + along * off.dot(dir)).extend(q.z)
            })
            .collect()
    };
    let count = path.len();
    let mut joints = Vec::with_capacity(count + 1);
    for i in 0..=count {
        let (before, after) = (&path[(i + count - 1) % count], &path[i % count]);
        joints.push(match i {
            _ if closed => section(after.at(0.0), corner(before, after)?, DVec2::ZERO),
            0 => section(after.at(0.0), after.dir(0.0).perp(), if slanted { dir } else { DVec2::ZERO }),
            _ if i == count => section(before.at(1.0), before.dir(1.0).perp(), DVec2::ZERO),
            _ => section(after.at(0.0), corner(before, after)?, DVec2::ZERO),
        });
    }

    let lines_only = !path.iter().any(Piece::is_arc);
    let mut grid = vec![(joints[0].clone(), 1.0)];
    for (i, piece) in path.iter().enumerate() {
        grid.extend(rows(piece, &joints[i], &joints[i + 1], lines_only)?);
    }
    if closed {
        let last = grid.len() - 1;
        grid[last] = grid[0].clone();
    }
    Ok(surface(profile, &grid, world, if lines_only { 1 } else { 2 }))
}

/// 一排一排的斷面組成曲面；每 `degree` 排一段。
fn surface(profile: &NurbsCurveData, grid: &[(Vec<DVec3>, f64)], world: &DMat4, degree: usize) -> NurbsSurfaceData {
    let spans = (grid.len() - 1) / degree;
    let inner = (1..spans).flat_map(|k| std::iter::repeat_n(k as f64, degree));
    let clamp = |v: f64| std::iter::repeat_n(v, degree + 1);
    let (mut points, mut weights) = (Vec::new(), Vec::new());
    for (i, w) in profile.weights.iter().enumerate() {
        for (row, rw) in grid {
            points.push(world.transform_point3(row[i]).to_array());
            weights.push(w * rw);
        }
    }
    NurbsSurfaceData {
        degree_u: profile.degree,
        degree_v: degree as u32,
        knots_u: profile.knots.clone(),
        knots_v: clamp(0.0).chain(inner).chain(clamp(spans as f64)).collect(),
        count_u: profile.points.len() as u32,
        count_v: grid.len() as u32,
        points,
        weights,
        split: true,
    }
}
