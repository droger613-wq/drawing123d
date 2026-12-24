//! 由世界座標的線或三角形建立路徑與面的限制。

use super::model::{AXES, Dof, InteractNode};
use super::track::{CLOSE_TOL, Track, TrackGeometry, any_perpendicular};
use crate::Vec3;
use crate::anim::math::{self, M4};
use crate::anim::{AnimScene, AnimTarget};

/// 點列偏離平面不超過此值（相對全長）視為平面曲線。
const FLAT: f64 = 1e-5;

/// 使用者選到的東西，世界座標。
#[derive(Clone, Debug)]
pub enum TrackShape {
    Path(Vec<Vec3>),
    /// 每三點一個三角形；`axis` 是繞軸曲面的軸向。
    /// `round` 有值表示圓柱面。
    Surface { triangles: Vec<[Vec3; 3]>, axis: Option<Vec3>, round: Option<Round> },
}

/// 圓柱面：軸上位於面中間的點，與面沿軸向的一半長度。
#[derive(Clone, Copy, Debug)]
pub struct Round {
    pub center: Vec3,
    pub half: f64,
}

/// 讓 `node` 沿著 `shape` 走，並接在 `source` 上。`contact` 是物件的參考點（世界座標），
/// 接觸點取 `shape` 上離它最近的位置；物件與路徑維持目前的距離。
pub fn set_track(
    scene: &AnimScene,
    node: &mut InteractNode,
    source: Option<AnimTarget>,
    shape: &TrackShape,
    contact: Vec3,
    follow: bool,
) -> Result<(), String> {
    if let TrackShape::Surface { axis: Some(axis), round: Some(round), .. } = shape
        && follow
    {
        return around_cylinder(scene, node, source, *axis, *round, contact);
    }
    let frame = match &source {
        Some(s) => math::rigid_frame(&scene.rest_world(s).ok_or("找不到路徑所在的物件")?),
        None => math::IDENTITY,
    };
    let back = math::inverse(&frame).ok_or("路徑或面的資料不正確")?;
    let near = math::transform_point(&back, contact);
    let geometry = match shape {
        TrackShape::Path(p) => path_geometry(p, &back)?,
        TrackShape::Surface { triangles, axis, .. } => surface_geometry(triangles, *axis, &back, near)?,
    };
    let track = Track::new(geometry, follow)?;
    node.attach = source;
    node.value = track.value_near(near);
    node.dofs = open_dofs(&track);
    node.value[0] = node.dofs[0].clamp(node.value[0]);
    node.p = math::inverse(&scene.rest_world(&node.target).ok_or("找不到要加節點的物件")?)
        .map_or([0.0; 3], |m| math::transform_point(&m, math::origin(&math::mul(&frame, &track.joint(&node.value)))));
    node.track = Some(track);
    Ok(())
}

/// 圓柱面等於繞軸轉加上沿軸滑，直接用一般節點，兩個方向才能各自設範圍。
fn around_cylinder(
    scene: &AnimScene,
    node: &mut InteractNode,
    source: Option<AnimTarget>,
    axis: Vec3,
    round: Round,
    contact: Vec3,
) -> Result<(), String> {
    let z = math::normalize(axis).ok_or("路徑或面的資料不正確")?;
    let along = math::dot(math::sub(contact, round.center), z);
    let x = any_perpendicular(z);
    let mut frame = math::IDENTITY;
    let origin = math::add(round.center, math::scale3(z, along));
    for (c, v) in [x, math::cross(z, x), z, origin].iter().enumerate() {
        frame[c * 4..c * 4 + 3].copy_from_slice(v);
    }
    node.track = None;
    node.attach = source;
    node.value = [0.0; AXES];
    node.dofs = [Dof::Fixed; AXES];
    // 物件一開始就在面的外面時，範圍也要包含它目前的位置
    node.dofs[2] = Dof::Range { min: (-round.half - along).min(0.0), max: (round.half - along).max(0.0) };
    node.dofs[5] = Dof::Free;
    if !super::pose::place(scene, node, &frame) {
        return Err("節點的位置或方向不正確".into());
    }
    Ok(())
}

/// 沒有另設範圍時的自由度：開放路徑到兩端停住，封閉路徑可以一直繞。
fn open_dofs(track: &Track) -> [Dof; AXES] {
    let mut out = [Dof::Fixed; AXES];
    match track.path_length() {
        Some((_, true)) => out[0] = Dof::Free,
        Some((length, false)) => out[0] = Dof::Range { min: 0.0, max: length },
        None => out[..3].fill(Dof::Free),
    }
    out
}

/// 存檔用的精度（0.00001 mm），檔案才不會充滿無意義的位數。
fn rounded(p: Vec3) -> Vec3 {
    p.map(|v| (v * 1e5).round() / 1e5)
}

fn path_geometry(points: &[Vec3], back: &M4) -> Result<TrackGeometry, String> {
    let mut out: Vec<Vec3> = Vec::with_capacity(points.len());
    for p in points.iter().map(|p| rounded(math::transform_point(back, *p))) {
        if out.last().is_none_or(|q| math::dist(*q, p) > 1e-4) {
            out.push(p);
        }
    }
    let (Some(first), Some(last)) = (out.first().copied(), out.last().copied()) else {
        return Err("路徑或面的資料不正確".into());
    };
    let closed = out.len() > 3 && math::dist(first, last) < CLOSE_TOL;
    if closed && let Some(p) = out.last_mut() {
        *p = first;
    }
    let up = up_directions(&out, closed);
    Ok(TrackGeometry::Path { points: out, up, closed })
}

/// 平面曲線用平面的法向；立體曲線讓方向沿線平順轉過去，封閉時把累積的扭轉平均分掉。
fn up_directions(p: &[Vec3], closed: bool) -> Vec<Vec3> {
    let dirs: Vec<Vec3> = p.windows(2).filter_map(|w| math::normalize(math::sub(w[1], w[0]))).collect();
    let Some(d0) = dirs.first().copied() else { return vec![[0.0, 0.0, 1.0]] };
    let size: f64 = p.windows(2).map(|w| math::dist(w[0], w[1])).sum();
    let across = dirs.iter().map(|d| math::cross(d0, *d)).max_by(|a, b| math::len(*a).total_cmp(&math::len(*b)));
    let Some(n) = across.filter(|c| math::len(*c) > 1e-6).and_then(math::normalize) else {
        return vec![any_perpendicular(d0)];
    };
    if p.iter().all(|q| math::dot(math::sub(*q, p[0]), n).abs() <= FLAT * size + 1e-4) {
        return vec![n];
    }
    let mut up = vec![any_perpendicular(d0)];
    let carry = |u: Vec3, d: Vec3| {
        math::normalize(math::sub(u, math::scale3(d, math::dot(u, d)))).unwrap_or_else(|| any_perpendicular(d))
    };
    for i in 1..p.len() {
        let d = dirs.get(i).or(dirs.last()).copied().unwrap_or(d0);
        let u = up[i - 1];
        up.push(carry(u, d));
    }
    if closed {
        let end = carry(up[p.len() - 1], d0);
        let twist = math::dot(math::cross(up[0], end), d0).atan2(math::dot(up[0], end));
        let n = (p.len() - 1) as f64;
        for (i, u) in up.iter_mut().enumerate() {
            let d = dirs.get(i).copied().unwrap_or(d0);
            let q = math::quat_from_axis_angle(d, -twist * i as f64 / n);
            *u = math::transform_vector(&math::quat_to_mat(q), *u);
        }
        up[p.len() - 1] = up[0];
    }
    up.into_iter().map(rounded).collect()
}

fn surface_geometry(
    triangles: &[[Vec3; 3]],
    axis: Option<Vec3>,
    back: &M4,
    near: Vec3,
) -> Result<TrackGeometry, String> {
    if triangles.len() > super::track::MAX_TRIANGLES {
        return Err("這個面太細，請改選較簡單的面".into());
    }
    let mut points = Vec::new();
    let mut index = std::collections::HashMap::new();
    let mut tris = Vec::with_capacity(triangles.len());
    for t in triangles {
        let ids = t.map(|p| {
            let p = rounded(math::transform_point(back, p));
            *index.entry(p.map(|v| (v * 1e4).round() as i64)).or_insert_with(|| {
                points.push(p);
                points.len() as u32 - 1
            })
        });
        if ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2] {
            tris.push(ids);
        }
    }
    let axis = axis.and_then(|a| math::normalize(math::transform_vector(back, a)));
    let hit = super::surface::Surface::new(&points, &tris).nearest(near, None);
    let up = hit.map(|h| h.normal).ok_or("路徑或面的資料不正確")?;
    Ok(TrackGeometry::Surface { points, tris, axis, up })
}

/// 由第 `picked` 條線往兩端接上端點相連的線；分岔時停住。
pub fn chain_through(lines: &[Vec<Vec3>], picked: usize) -> Vec<Vec3> {
    let Some(mut out) = lines.get(picked).cloned() else { return Vec::new() };
    let mut used = vec![false; lines.len()];
    used[picked] = true;
    let closed = |p: &[Vec3]| p.len() > 2 && math::dist(p[0], p[p.len() - 1]) < CLOSE_TOL;
    for _ in 0..2 {
        while !closed(&out) && let Some(end) = out.last().copied() {
            let touches = |i: usize| {
                let l = &lines[i];
                let ends = [l.first(), l.last()].map(|p| p.is_some_and(|p| math::dist(*p, end) < CLOSE_TOL));
                (!closed(l) && (ends[0] || ends[1])).then_some((i, ends[0]))
            };
            let next: Vec<_> = (0..lines.len()).filter(|i| !used[*i]).filter_map(touches).collect();
            let [(i, forward)] = next[..] else { break };
            used[i] = true;
            if forward {
                out.extend(lines[i].iter().skip(1));
            } else {
                out.extend(lines[i].iter().rev().skip(1));
            }
        }
        out.reverse();
    }
    out
}
