//! 草圖擠出差集會穿過哪些實體。
use crate::{FeatureBoolMode, Session};
use doc::SceneNode;
use geom::import2d::in_face;
use geom::reach::Sweep;
use geom::{BoolOp, DisplayMesh, Geom, SketchRegion, Vec2};
use std::borrow::Cow;

/// 一次草圖擠出的設定。
#[derive(Clone, Copy, Debug)]
pub struct SketchSweep<'a> {
    pub sketch_id: &'a str,
    pub point: Vec2,
    pub dist: f64,
    pub draft: f64,
    pub mode: FeatureBoolMode,
}

impl SketchSweep<'_> {
    /// 有主體時會不會是差集。
    pub fn cuts(&self) -> bool {
        self.mode.resolve(self.dist, true) == Some(BoolOp::Cut)
    }
}

impl Session {
    /// 差集除了草圖所在的實體，還會切到哪些看得見的最上層實體。
    /// `regions` 是草圖的封閉區域，`mesh` 給實體的網格（拿不到就當作沒切到）。
    pub fn solids_cut_through<'m>(
        &self,
        sweep: SketchSweep<'_>,
        regions: &[SketchRegion],
        mut mesh: impl FnMut(&Geom) -> Option<Cow<'m, DisplayMesh>>,
    ) -> Vec<String> {
        let (Some(SceneNode::Sketch(sketch)), Some(world)) =
            (self.doc.find(sweep.sketch_id), self.doc.world_of(sweep.sketch_id))
        else {
            return Vec::new();
        };
        let Some(host) = sketch.host_id.as_deref().filter(|_| sweep.cuts()) else {
            return Vec::new();
        };
        if !matches!(self.doc.get(host), Some(SceneNode::Solid(_))) {
            return Vec::new();
        }
        // 2D 面整組擠出，一般草圖只擠出點到的區域
        let used = |r: &&SketchRegion| match &sketch.face_contours {
            Some(contours) => in_face(contours, r.point),
            None => holds(r, sweep.point),
        };
        let draft = if sketch.face_contours.is_some() { 0.0 } else { sweep.draft };
        let Some(range) = Sweep::new(regions.iter().filter(used), sweep.dist, draft) else {
            return Vec::new();
        };
        let to_sketch = world.inverse();
        let solids = self.doc.flatten(false).into_iter();
        let others = solids.filter(|f| f.id != host && matches!(self.doc.get(f.id), Some(SceneNode::Solid(_))));
        others
            .filter(|f| !f.geom.has_mesh())
            .filter(|f| {
                let m = mesh(&f.geom);
                m.is_some_and(|m| range.enters(&m.positions, &m.indices, &(to_sketch * f.world).to_cols_array()))
            })
            .map(|f| f.id.to_owned())
            .collect()
    }
}

/// 點在區域裡；區域自己的代表點一定算。
fn holds(region: &SketchRegion, p: Vec2) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let tri = |t: &[f32]| -> Vec<Vec2> { t.chunks_exact(2).map(|v| [f64::from(v[0]), f64::from(v[1])]).collect() };
    (near(region.point[0], p[0]) && near(region.point[1], p[1]))
        || region.tris.chunks_exact(6).any(|t| in_face(&[tri(t)], p))
}

#[cfg(test)]
#[path = "extrude_cut_tests.rs"]
mod tests;
