//! L5 測量／標註的取點：吸附實體與草圖的端點、中點、邊線、圓心、面中心，最後回落到格面。
//! 優先順序與像素容許值對齊 V16 `pickMeasurePoint`。

use geom::sketch::{self, SketchSnapKind};
use geom::{DisplayMesh, SketchEntity};
use glam::{DVec3, Vec3};

use crate::subpick::{
    edge_circle, edge_points, pick_edge, pick_scene_solid, point_in_region_tris, ray_to_sketch_local, SketchPickTarget,
    SolidPickTarget,
};
use crate::Camera;

const FACE_PX: f32 = 16.0;
const EDGE_PX: f32 = 14.0;
const CENTER_PX: f32 = 18.0;
const SKETCH_PX: f32 = 14.0;
/// 比最近的表面遠超過這個距離（mm）的特徵視為被擋住。
const HIDDEN_SLACK: f32 = 2.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureSnap {
    Vertex,
    Mid,
    Center,
    FaceCenter,
    Edge,
    Surface,
    Ground,
}

impl MeasureSnap {
    pub fn hint(self) -> &'static str {
        match self {
            Self::Vertex => "吸附：端點",
            Self::Mid => "吸附：邊中點",
            Self::Center => "吸附：圓心",
            Self::FaceCenter => "吸附：面中心",
            Self::Edge => "吸附：邊線",
            Self::Surface => "吸附：表面",
            Self::Ground => "吸附：格面",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MeasureCircle {
    pub center: Vec3,
    pub radius: f32,
    pub normal: Vec3,
}

#[derive(Clone, Debug)]
pub struct MeasurePick {
    pub point: Vec3,
    pub normal: Option<Vec3>,
    pub snap: MeasureSnap,
    /// 吸附在圓、圓弧或圓心上時的圓資訊。
    pub circle: Option<MeasureCircle>,
    /// 落在直線邊或草圖直線上時的方向。
    pub dir: Option<Vec3>,
    /// 命中實體表面時的實體 id（供呼叫端判斷圓柱、球等曲面）。
    pub solid_id: Option<String>,
}

struct Candidate {
    pick: MeasurePick,
    px: f32,
}

struct View<'a> {
    cam: &'a Camera,
    w: f32,
    h: f32,
    x: f32,
    y: f32,
}

impl View<'_> {
    fn px(&self, p: Vec3) -> Option<f32> {
        self.cam.world_to_screen(p, self.w, self.h).map(|s| (s[0] - self.x).hypot(s[1] - self.y))
    }
}

fn is_closed(mesh: &DisplayMesh, edge: usize) -> bool {
    let Some(r) = mesh.edge_ranges.get(edge) else { return false };
    if r.count < 3 {
        return false;
    }
    let (first, last) = (r.start as usize * 6, (r.start + r.count - 1) as usize * 6 + 3);
    match (mesh.edges.get(first..first + 3), mesh.edges.get(last..last + 3)) {
        (Some(a), Some(b)) => Vec3::from_slice(a).distance(Vec3::from_slice(b)) < 1e-3,
        _ => false,
    }
}

fn circle_of(mesh: &DisplayMesh, edge: u32, model: glam::Mat4) -> Option<MeasureCircle> {
    let (center, normal) = edge_circle(mesh, edge, model)?;
    let radius = edge_points(mesh, edge, model).first()?.distance(center);
    Some(MeasureCircle { center, radius, normal })
}

/// 整條折線都在同一直線上時的方向；曲線回 `None`。
fn straight_dir(points: &[Vec3]) -> Option<Vec3> {
    let (a, b) = (*points.first()?, *points.last()?);
    let dir = (b - a).try_normalize()?;
    let tol = a.distance(b) * 1e-4;
    points.iter().all(|p| (*p - a).cross(dir).length() <= tol).then_some(dir)
}

/// 折線依長度取中點。
fn polyline_mid(points: &[Vec3]) -> Option<Vec3> {
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut acc = 0.0;
    for w in points.windows(2) {
        let len = w[0].distance(w[1]);
        if len > 1e-9 && acc + len >= total * 0.5 {
            return Some(w[0].lerp(w[1], (total * 0.5 - acc) / len));
        }
        acc += len;
    }
    points.first().copied()
}

fn edge_candidate(view: &View, solids: &[SolidPickTarget], visible: &impl Fn(Vec3) -> bool) -> Option<Candidate> {
    let hit = pick_edge(view.cam, view.w, view.h, view.x, view.y, solids, EDGE_PX).filter(|e| visible(e.point))?;
    let target = solids.iter().find(|t| t.solid_id == hit.solid_id)?;
    let circle = circle_of(target.mesh, hit.edge_index, target.model);
    let points = edge_points(target.mesh, hit.edge_index, target.model);
    let dir = straight_dir(&points);
    let features: Vec<(Vec3, MeasureSnap, f32)> = if is_closed(target.mesh, hit.edge_index as usize) {
        circle.map(|c| (c.center, MeasureSnap::Center, CENTER_PX)).into_iter().collect()
    } else {
        [points.first().copied(), points.last().copied()]
            .into_iter()
            .flatten()
            .map(|p| (p, MeasureSnap::Vertex, EDGE_PX))
            .chain(polyline_mid(&points).map(|p| (p, MeasureSnap::Mid, EDGE_PX)))
            .collect()
    };
    let feature = features
        .into_iter()
        .filter_map(|(p, snap, tol)| view.px(p).filter(|d| *d < tol).map(|d| (p, snap, d)))
        .min_by(|a, b| a.2.total_cmp(&b.2));
    let (point, snap, px) = feature.unwrap_or((hit.point, MeasureSnap::Edge, hit.px_dist));
    Some(Candidate { pick: MeasurePick { point, normal: None, snap, circle, dir, solid_id: None }, px })
}

fn center_candidate(view: &View, solids: &[SolidPickTarget], visible: &impl Fn(Vec3) -> bool) -> Option<Candidate> {
    let mut best: Option<(f32, f32, MeasureCircle)> = None;
    for t in solids {
        for edge in 0..t.mesh.edge_ranges.len() {
            if !is_closed(t.mesh, edge) {
                continue;
            }
            let Some(c) = circle_of(t.mesh, edge as u32, t.model) else { continue };
            let Some(px) = view.px(c.center).filter(|d| *d < CENTER_PX) else { continue };
            if !visible(c.center) {
                continue;
            }
            // 同心的圓在正視時重疊，取離相機近的
            let depth = c.center.distance(view.cam.pos);
            if best.is_none_or(|(bp, bd, _)| px + 1.5 < bp || ((px - bp).abs() <= 1.5 && depth < bd)) {
                best = Some((px, depth, c));
            }
        }
    }
    best.map(|(px, _, c)| Candidate {
        pick: MeasurePick { point: c.center, normal: Some(c.normal), snap: MeasureSnap::Center, circle: Some(c), dir: None, solid_id: None },
        px,
    })
}

struct SketchCandidate {
    cand: Candidate,
    /// 0＝點特徵、1＝線上、2＝填色面。
    tier: u8,
    depth: f32,
}

fn sketch_candidate(view: &View, orig: Vec3, dir: Vec3, sketches: &[SketchPickTarget]) -> Option<SketchCandidate> {
    let mut best: Option<SketchCandidate> = None;
    for t in sketches {
        let normal = t.world.transform_vector3(DVec3::Z).normalize_or(DVec3::Z).as_vec3();
        let scale = t.world.transform_vector3(DVec3::X).length() as f32;
        let to_world = |p: [f64; 2]| t.world.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3();
        let circle_for = |e: &SketchEntity| match e {
            SketchEntity::Circle { c, r, .. } | SketchEntity::Arc { c, r, .. } => {
                Some(MeasureCircle { center: to_world(*c), radius: *r as f32 * scale, normal })
            }
            _ => None,
        };
        let mut consider = |point: Vec3, snap: MeasureSnap, tier: u8, circle: Option<MeasureCircle>, dir: Option<Vec3>| {
            let Some(px) = view.px(point) else { return };
            if tier < 2 && px > SKETCH_PX {
                return;
            }
            let depth = point.distance(view.cam.pos);
            let better = best.as_ref().is_none_or(|b| {
                tier < b.tier || (tier == b.tier && if tier == 2 { depth < b.depth } else { px < b.cand.px })
            });
            if better {
                let pick = MeasurePick { point, normal: Some(normal), snap, circle, dir, solid_id: None };
                best = Some(SketchCandidate { cand: Candidate { pick, px }, tier, depth });
            }
        };
        let local = ray_to_sketch_local(orig, dir, t.world).map(|p| [f64::from(p.x), f64::from(p.y)]);
        for e in t.entities {
            let dir = match e {
                SketchEntity::Line { a, b, .. } => (to_world(*b) - to_world(*a)).try_normalize(),
                _ => None,
            };
            for sp in sketch::snap_points(std::slice::from_ref(e)) {
                let snap = match sp.kind {
                    SketchSnapKind::Mid => MeasureSnap::Mid,
                    SketchSnapKind::Center => MeasureSnap::Center,
                    _ => MeasureSnap::Vertex,
                };
                consider(to_world(sp.p), snap, 0, circle_for(e), dir);
            }
            if let Some(p) = local {
                consider(to_world(sketch::closest_point_on_entity(e, p)), MeasureSnap::Edge, 1, circle_for(e), dir);
            }
        }
        if let Some(p) = ray_to_sketch_local(orig, dir, t.world)
            && t.regions.iter().any(|r| point_in_region_tris(p, &r.tris))
        {
            consider(to_world([f64::from(p.x), f64::from(p.y)]), MeasureSnap::Surface, 2, None, None);
        }
    }
    best
}

/// 在畫面座標 `(x, y)` 取一個量測點；`grid_step` 大於 0 時格面上的點會吸附格點。
#[allow(clippy::too_many_arguments)]
pub fn pick_measure(
    cam: &Camera,
    w: f32,
    h: f32,
    x: f32,
    y: f32,
    solids: &[SolidPickTarget],
    sketches: &[SketchPickTarget],
    grid_step: f64,
) -> Option<MeasurePick> {
    let view = View { cam, w, h, x, y };
    let (orig, dir) = cam.ray_from_screen(x, y, w, h);
    let hit = pick_scene_solid(orig, dir, solids);
    let visible = |p: Vec3| hit.as_ref().is_none_or(|s| p.distance(orig) <= s.distance + HIDDEN_SLACK);

    let mut solid = hit.as_ref().filter(|s| s.planar).and_then(|s| {
        let px = view.px(s.face_center).filter(|d| *d < FACE_PX)?;
        let pick = MeasurePick {
            point: s.face_center,
            normal: Some(s.normal),
            snap: MeasureSnap::FaceCenter,
            circle: None,
            dir: None,
            solid_id: None,
        };
        Some(Candidate { pick, px })
    });
    if let Some(mut e) = edge_candidate(&view, solids, &visible)
        && solid.as_ref().is_none_or(|s| e.pick.snap != MeasureSnap::Edge || e.px < s.px)
    {
        e.pick.normal = hit.as_ref().map(|s| s.normal);
        solid = Some(e);
    }
    if solid.is_none() {
        solid = center_candidate(&view, solids, &visible);
    }

    let sk = sketch_candidate(&view, orig, dir, sketches).filter(|s| visible(s.cand.pick.point));
    match (solid, sk) {
        (solid, Some(sk)) if sk.tier < 2 && solid.as_ref().is_none_or(|s| sk.cand.px <= s.px) => return Some(sk.cand.pick),
        (Some(s), _) => return Some(s.pick),
        (None, Some(sk)) => return Some(sk.cand.pick),
        (None, None) => {}
    }
    if let Some(s) = hit {
        return Some(MeasurePick {
            point: s.point,
            normal: Some(s.normal),
            snap: MeasureSnap::Surface,
            circle: None,
            dir: None,
            solid_id: Some(s.solid_id),
        });
    }
    if dir.z.abs() < 1e-6 {
        return None;
    }
    let t = -orig.z / dir.z;
    let p = orig + dir * t;
    if t <= 0.0 || p.distance(cam.pos) >= 8000.0 {
        return None;
    }
    let snapped = |v: f32| crate::snap::snap_value(f64::from(v), grid_step) as f32;
    Some(MeasurePick {
        point: Vec3::new(snapped(p.x), snapped(p.y), 0.0),
        normal: Some(Vec3::Z),
        snap: MeasureSnap::Ground,
        circle: None,
        dir: None,
        solid_id: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::{BBox, FaceRange};
    use glam::{DMat4, Mat4};

    /// z=0 上 40×40 的方形面（含四條邊），中央上方 z=0 另有一個半徑 5 的圓邊。
    fn plate() -> DisplayMesh {
        let c = [[-20.0f32, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]];
        let mut edges = Vec::new();
        let mut ranges = Vec::new();
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            ranges.push(FaceRange { start: i as u32, count: 1 });
            edges.extend([a[0], a[1], 0.0, b[0], b[1], 0.0]);
        }
        let n = 48;
        let at = |i: usize| {
            let t = i as f32 / n as f32 * std::f32::consts::TAU;
            [10.0 + 5.0 * t.cos(), 5.0 * t.sin(), 0.0]
        };
        ranges.push(FaceRange { start: 4, count: n as u32 });
        for i in 0..n {
            edges.extend(at(i));
            edges.extend(at((i + 1) % n));
        }
        DisplayMesh {
            positions: c.iter().flat_map(|p| [p[0], p[1], 0.0]).collect(),
            normals: [0.0, 0.0, 1.0].repeat(4),
            uv: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
            faces: vec![FaceRange { start: 0, count: 2 }],
            edges,
            edge_ranges: ranges,
            volume: 0.0,
            bbox: BBox { min: [-20.0, -20.0, 0.0], max: [20.0, 20.0, 0.0] },
        }
    }

    #[test]
    fn measure_pick_snaps() {
        let cam = Camera::default();
        let (w, h) = (1200.0, 800.0);
        let mesh = plate();
        let solids = [SolidPickTarget { solid_id: "s", top_id: "s", mesh: &mesh, model: Mat4::IDENTITY }];
        let pick = |p: [f32; 3], dx: f32, solids: &[SolidPickTarget], sketches: &[SketchPickTarget]| {
            let s = cam.world_to_screen(Vec3::from_array(p), w, h).unwrap();
            pick_measure(&cam, w, h, s[0] + dx, s[1], solids, sketches, 1.0).unwrap()
        };
        let vertex = pick([20.0, -20.0, 0.0], 3.0, &solids, &[]);
        assert_eq!(vertex.snap, MeasureSnap::Vertex);
        assert!(vertex.point.distance(Vec3::new(20.0, -20.0, 0.0)) < 1e-3);
        assert_eq!(pick([0.0, -20.0, 0.0], 0.0, &solids, &[]).snap, MeasureSnap::Mid);
        assert_eq!(pick([0.0, 0.0, 0.0], 0.0, &solids, &[]).snap, MeasureSnap::FaceCenter);
        let center = pick([10.0, 0.0, 0.0], 2.0, &solids, &[]);
        assert_eq!(center.snap, MeasureSnap::Center);
        assert!((center.circle.unwrap().radius - 5.0).abs() < 0.05);
        let ground = pick([60.2, 30.4, 0.0], 0.0, &solids, &[]);
        assert_eq!(ground.snap, MeasureSnap::Ground);
        assert!(ground.point.distance(Vec3::new(60.0, 30.0, 0.0)) < 1e-3);

        let entities = [SketchEntity::Circle { id: "e".into(), c: [60.0, 30.0], r: 8.0 }];
        let sketches = [SketchPickTarget { sketch_id: "k", top_id: "k", world: DMat4::IDENTITY, entities: &entities, regions: &[] }];
        let on_circle = pick([68.0, 30.0, 0.0], 0.0, &[], &sketches);
        assert_eq!(on_circle.snap, MeasureSnap::Edge);
        assert!((on_circle.circle.unwrap().radius - 8.0).abs() < 1e-4);
        assert_eq!(pick([60.0, 30.0, 0.0], 0.0, &[], &sketches).snap, MeasureSnap::Center);
    }
}
