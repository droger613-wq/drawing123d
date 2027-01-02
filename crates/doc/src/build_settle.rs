//! 建築元件自動連動：樓梯上方的樓板開口與屋頂隨牆更新。

use crate::build::{BuildFrames, HostedRoof, StandingSlab, StandingStairs};
use crate::{Doc, SceneNode, mat_to_t, t_to_mat};
use geom::Vec2;
use geom::build::{Build, Roof, SlabCut};
use geom::sketch::{point_in_poly_2d, signed_area_2d};
use glam::{DMat4, DVec2, DVec3};

/// 樓板底部高於樓梯起點的最小高度（mm），避免切到樓梯起點同一層的樓板。
const MIN_FLOOR_ABOVE_START: f64 = 50.0;
/// 樓板底部可高於樓梯頂面的容差（mm），容許樓板頂面與梯頂齊平。
const MAX_FLOOR_ABOVE_TOP: f64 = 50.0;
/// 比較開口頂點座標是否未變的容差（mm）。
const CUT_EPS: f64 = 1e-5;

pub(super) fn slab_cuts_eq(a: &[SlabCut], b: &[SlabCut]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(ca, cb)| {
            ca.points.len() == cb.points.len()
                && ca.points.iter().zip(&cb.points).all(|(pa, pb)| (pa[0] - pb[0]).abs() < CUT_EPS && (pa[1] - pb[1]).abs() < CUT_EPS)
        })
}

fn segs_intersect(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    let (s1, s2, s3, s4) = (side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b));
    s1 * s2 < 0.0 && s3 * s4 < 0.0
}

fn on_segment(p: DVec2, a: DVec2, b: DVec2) -> bool {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-12 {
        return p.distance_squared(a) < 1e-8;
    }
    let t = (p - a).dot(ab) / len2;
    (0.0..=1.0).contains(&t) && (a + ab * t).distance_squared(p) < 1e-8
}

fn on_poly_boundary(p: Vec2, poly: &[Vec2]) -> bool {
    let q = DVec2::from_array(p);
    let n = poly.len();
    (0..n).any(|i| on_segment(q, DVec2::from_array(poly[i]), DVec2::from_array(poly[(i + 1) % n])))
}

fn strictly_in_poly(p: Vec2, poly: &[Vec2]) -> bool {
    !on_poly_boundary(p, poly) && point_in_poly_2d(p, poly)
}

fn in_or_on_poly(p: Vec2, poly: &[Vec2]) -> bool {
    on_poly_boundary(p, poly) || point_in_poly_2d(p, poly)
}

fn polys_overlap(a: &[Vec2], b: &[Vec2]) -> bool {
    if a.iter().any(|&p| strictly_in_poly(p, b)) || b.iter().any(|&p| strictly_in_poly(p, a)) {
        return true;
    }
    let (na, nb) = (a.len(), b.len());
    let mid_in = |p: &[Vec2], q: &[Vec2]| {
        (0..p.len()).any(|i| {
            let (p0, p1) = (p[i], p[(i + 1) % p.len()]);
            strictly_in_poly([(p0[0] + p1[0]) * 0.5, (p0[1] + p1[1]) * 0.5], q)
        })
    };
    if mid_in(a, b) || mid_in(b, a) {
        return true;
    }
    (0..na).any(|i| {
        let (p0, p1) = (DVec2::from_array(a[i]), DVec2::from_array(a[(i + 1) % na]));
        (0..nb).any(|j| {
            let (q0, q1) = (DVec2::from_array(b[j]), DVec2::from_array(b[(j + 1) % nb]));
            segs_intersect(p0, p1, q0, q1)
        })
    })
}

fn stair_cut_for_slab(sl: &StandingSlab, slab_z0: f64, st: &StandingStairs, outer: &[Vec2], outer_area: f64) -> Option<SlabCut> {
    if st.world.z_axis.truncate().normalize_or_zero().z <= 0.99 {
        return None;
    }
    let stair_z0 = st.world.w_axis.z;
    let stair_z1 = st.world.transform_point3(DVec3::Z * st.stairs.h).z;
    if slab_z0 < stair_z0 + MIN_FLOOR_ABOVE_START || slab_z0 > stair_z1 + MAX_FLOOR_ABOVE_TOP {
        return None;
    }
    let rel: DMat4 = sl.world.inverse() * st.world;
    let mut pts: Vec<Vec2> = st
        .stairs
        .opening_polygon()
        .into_iter()
        .map(|p| rel.transform_point3(DVec3::new(p[0], p[1], 0.0)).truncate().to_array())
        .collect();
    if pts.len() < 3 {
        return None;
    }
    if signed_area_2d(&pts) < 0.0 {
        pts.reverse();
    }
    if !polys_overlap(&pts, outer) {
        return None;
    }
    let cut_area = signed_area_2d(&pts).abs();
    let swallowed = cut_area >= outer_area - 1.0 && outer.iter().all(|&p| in_or_on_poly(p, &pts));
    (!swallowed && cut_area > 1.0).then_some(SlabCut { points: pts })
}

pub(super) fn slab_cuts(now: &BuildFrames, sl: &StandingSlab) -> Vec<SlabCut> {
    if sl.world.z_axis.truncate().normalize_or_zero().z.abs() <= 0.99 {
        return Vec::new();
    }
    let Some(outer) = sl.slab.outer_loop() else {
        return Vec::new();
    };
    let outer_area = signed_area_2d(&outer).abs();
    let (z_lo, z_hi) = if sl.slab.top { (-sl.slab.t, 0.0) } else { (0.0, sl.slab.t) };
    let za = sl.world.transform_point3(DVec3::Z * z_lo).z;
    let zb = sl.world.transform_point3(DVec3::Z * z_hi).z;
    let slab_z0 = za.min(zb);
    let mut stairs: Vec<&StandingStairs> = now.stairs.iter().filter(|st| st.live).collect();
    stairs.sort_by(|a, b| a.id.cmp(&b.id));
    stairs
        .into_iter()
        .filter_map(|st| stair_cut_for_slab(sl, slab_z0, st, &outer, outer_area))
        .collect()
}

pub(super) fn settle_slab_cuts(doc: &mut Doc, before: &BuildFrames, now: &BuildFrames) {
    if now.slabs.is_empty() || (now.stairs.is_empty() && before.stairs.is_empty() && now.slabs.values().all(|s| s.slab.cuts.is_empty())) {
        return;
    }
    let updates: Vec<(String, Vec<SlabCut>)> = now
        .slabs
        .iter()
        .filter(|(_, sl)| sl.live)
        .filter_map(|(id, sl)| {
            let cuts = slab_cuts(now, sl);
            let prev = before.slabs.get(id).map(|b| slab_cuts(before, b));
            let touched = prev.as_deref().is_none_or(|p| !slab_cuts_eq(&cuts, p));
            (touched && !slab_cuts_eq(&cuts, &sl.slab.cuts)).then(|| (id.clone(), cuts))
        })
        .collect();
    for (id, cuts) in updates {
        let Some(SceneNode::Solid(s)) = doc.find_mut(&id) else { continue };
        let Some(Build::Slab(old)) = &s.build else { continue };
        let next = Build::Slab(geom::build::Slab { cuts, ..old.clone() });
        if let Ok(geom) = next.geom() {
            (s.geom, s.build) = (geom, Some(next));
        }
    }
}

fn detach_roof(doc: &mut Doc, id: &str) {
    if let Some(SceneNode::Solid(s)) = doc.find_mut(id)
        && let Some(Build::Roof(r)) = &mut s.build
    {
        r.host = None;
    }
}

fn apply_hosted_roof(doc: &mut Doc, r: &HostedRoof, before: &BuildFrames, now: &BuildFrames) {
    let Some(host_id) = r.roof.host.as_deref() else { return };
    let Some(w) = now.walls.get(host_id).filter(|w| w.live) else {
        detach_roof(doc, &r.id);
        return;
    };
    let before_wall = before.walls.get(host_id);
    let wall_stays = before_wall.is_some_and(|bw| bw.same_place(w));
    let roof_moved = before.roofs.iter().find(|br| br.id == r.id).is_some_and(|br| !br.world.abs_diff_eq(r.world, 1e-6));
    if wall_stays && roof_moved {
        detach_roof(doc, &r.id);
        return;
    }
    if wall_stays {
        return;
    }
    let Some((fresh, rel_t)) = Roof::over_wall(&w.wall) else {
        detach_roof(doc, &r.id);
        return;
    };
    let mut gable = r.roof.gable;
    if gable > 0.0 && before_wall.is_some_and(|bw| (gable - bw.wall.t).abs() < 1e-6) {
        gable = w.wall.t;
    }
    let half = fresh.w.min(fresh.d) * 0.5;
    if gable >= half {
        gable = if half > 2.0 { (half - 1.0).max(0.0) } else { 0.0 };
    }
    let updated = Roof {
        kind: r.roof.kind,
        angle: r.roof.angle,
        over: r.roof.over,
        t: r.roof.t,
        gable,
        w: fresh.w,
        d: fresh.d,
        outline: fresh.outline,
        host: Some(host_id.to_owned()),
    };
    let next_build = Build::Roof(updated);
    let Ok(geom) = next_build.geom() else { return };
    let next_t = mat_to_t(r.parent.inverse() * (w.world * t_to_mat(&rel_t)));
    if let Some(SceneNode::Solid(s)) = doc.find_mut(&r.id) {
        (s.t, s.geom, s.build) = (next_t, geom, Some(next_build));
    }
}

pub(super) fn settle_roofs(doc: &mut Doc, before: &BuildFrames, now: &BuildFrames) {
    for r in now.roofs.iter().filter(|r| r.live && r.roof.host.is_some()) {
        apply_hosted_roof(doc, r, before, now);
    }
}
