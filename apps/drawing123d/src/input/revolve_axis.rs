//! 旋轉成形點直線當軸：軸線偵測、hover 預覽、點擊套用。

//! 旋轉軸點選獨立成檔：它同時要處理草圖內直線與實體直線邊兩種來源，
//! 且 hover 與 click 共用同一套偵測，混在 placement 會讓兩邊都難讀。
use crate::feature_ctrl::{FeatureKind, RevolveAxisMode};
use crate::App;
use doc::SceneNode;
use geom::sketch::nearest_entity;
use geom::{Axis3D, SketchEntity};
use glam::{DMat4, DVec3, Vec3};
use viewport::subpick::{pick_edge, ray_to_sketch_local, straight_edge_ends};

/// 世界座標線段換算成草圖局部座標的旋轉軸（輪廓位於 Z=0 平面，與平面垂直的線不可用）。
pub(super) fn axis_in_sketch(sketch_world: DMat4, a: Vec3, b: Vec3) -> Option<Axis3D> {
    let inv = sketch_world.inverse();
    let clean = |v: DVec3| v.to_array().map(|c| if c.abs() < 1e-5 { 0.0 } else { c });
    let p = inv.transform_point3(a.as_dvec3());
    let d = inv.transform_point3(b.as_dvec3()) - p;
    (d.truncate().length() > 1e-4).then(|| Axis3D {
        p: clean(p),
        d: clean(d),
    })
}

impl App {
    // ---------- 旋轉成形：點直線當軸 ----------

    pub(crate) fn picking_revolve_axis(&self) -> bool {
        self.feature_session
            .as_ref()
            .is_some_and(|f| matches!(f.kind, FeatureKind::RevolveSketch { .. }))
    }

    /// 滑鼠下可當旋轉軸的直線：輪廓草圖內的直線優先，其次是實體的直線邊。
    /// 回傳世界座標兩端點；點到曲線邊時回傳 `Err`。
    fn axis_line_under(
        &self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> Option<Result<(Vec3, Vec3), ()>> {
        let FeatureKind::RevolveSketch {
            sketch_id,
            sketch_world,
            ..
        } = &self.feature_session.as_ref()?.kind
        else {
            return None;
        };
        if let Some(SceneNode::Sketch(sk)) = self.session.doc.find(sketch_id)
            && let Some(local) = ray_to_sketch_local(orig, dir, *sketch_world)
        {
            let at = sketch_world
                .transform_point3(DVec3::new(local.x as f64, local.y as f64, 0.0))
                .as_vec3();
            let tol = f64::from(self.camera.world_per_px(at, h) * 8.0).max(0.5);
            let lines: Vec<SketchEntity> = sk
                .entities
                .iter()
                .filter(|e| matches!(e, SketchEntity::Line { .. }))
                .cloned()
                .collect();
            if let Some(SketchEntity::Line { a, b, .. }) =
                nearest_entity(&lines, [local.x as f64, local.y as f64], tol)
            {
                let world = |p: &[f64; 2]| {
                    sketch_world
                        .transform_point3(DVec3::new(p[0], p[1], 0.0))
                        .as_vec3()
                };
                return Some(Ok((world(a), world(b))));
            }
        }
        let targets = self.collect_solid_pick_targets();
        let edge = pick_edge(&self.camera, w, h, x, y, &targets, 7.5)?;
        let target = targets.iter().find(|t| t.solid_id == edge.solid_id)?;
        Some(straight_edge_ends(target.mesh, edge.edge_index, target.model).ok_or(()))
    }

    pub(crate) fn revolve_axis_hover(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let line = self
            .axis_line_under(orig, dir, x, y, w, h)
            .and_then(Result::ok);
        self.hovered_top_id = None;
        self.hover_sub = None;
        if let Some(fs) = &mut self.feature_session {
            fs.axis_hover = line;
        }
    }

    // 點到曲線邊要明確報錯而不是默默忽略：使用者以為選了軸，
    // 之後打角度卻繞著舊軸轉，錯誤更難發現。
    pub(super) fn revolve_axis_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let Some(line) = self.axis_line_under(orig, dir, x, y, w, h) else {
            return;
        };
        let Ok((a, b)) = line else {
            self.set_err(self.tr("err.revolve.need_line").to_owned());
            return;
        };
        let Some(fs) = &mut self.feature_session else {
            return;
        };
        let FeatureKind::RevolveSketch {
            sketch_world,
            custom_axis,
            ..
        } = &mut fs.kind
        else {
            return;
        };
        let Some(axis) = axis_in_sketch(*sketch_world, a, b) else {
            self.set_err(self.tr("err.revolve.bad_axis").to_owned());
            return;
        };
        *custom_axis = Some(axis);
        fs.axis_mode = RevolveAxisMode::CustomEdge;
        // 不搶焦點：接著直接打數字會取代角度欄舊值，Enter 套用
        self.set_ok(self.tr("msg.revolve.axis_set").to_owned());
    }
}
