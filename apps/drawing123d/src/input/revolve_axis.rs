//! 旋轉成形點直線當軸：軸線偵測、hover 預覽、點擊套用。

//! 旋轉軸點選獨立成檔：它同時要處理草圖內直線與實體直線邊兩種來源，
//! 且 hover 與 click 共用同一套偵測，混在 placement 會讓兩邊都難讀。
use super::context::{FeatureTag, InputCtx, InputExit};
use doc::SceneNode;
use geom::sketch::nearest_entity;
use geom::{Axis3D, SketchEntity};
use glam::{DMat4, DVec3, Vec3};
use viewport::subpick::{pick_edge, ray_to_sketch_local, straight_edge_ends};

/// 世界座標線段換算成草圖局部座標的旋轉軸（輪廓位於 Z=0 平面，與平面垂直的線不可用）。
pub(super) fn axis_in_sketch(sketch_world: DMat4, a: DVec3, b: DVec3) -> Option<Axis3D> {
    let inv = sketch_world.inverse();
    let clean = |v: DVec3| v.to_array().map(|c| if c.abs() < 1e-5 { 0.0 } else { c });
    let p = inv.transform_point3(a);
    let d = inv.transform_point3(b) - p;
    (d.truncate().length() > 1e-4).then(|| Axis3D {
        p: clean(p),
        d: clean(d),
    })
}

impl InputCtx<'_> {
    // ---------- 旋轉成形：點直線當軸 ----------

    pub(crate) fn picking_revolve_axis(&self) -> bool {
        self.core
            .feature
            .as_ref()
            .is_some_and(|f| f.tag == FeatureTag::Revolve)
    }

    /// 滑鼠下可當旋轉軸的直線：輪廓草圖內的直線優先，其次是實體的直線邊。
    /// 回傳世界座標兩端點（草圖直線保留 f64 精度，軸才能和輪廓邊完全重合）；
    /// 點到曲線邊時回傳 `Err`。
    fn axis_line_under(
        &self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> Option<Result<(DVec3, DVec3), ()>> {
        let (sketch_id, sketch_world) =
            self.core.feature.as_ref().and_then(|f| f.revolve.clone())?;
        if let Some(SceneNode::Sketch(sk)) = self.doc().find(&sketch_id)
            && let Some(local) = ray_to_sketch_local(orig, dir, sketch_world)
        {
            let at = sketch_world
                .transform_point3(DVec3::new(local.x as f64, local.y as f64, 0.0))
                .as_vec3();
            let tol = f64::from(self.core.camera.world_per_px(at, h) * 8.0).max(0.5);
            let lines: Vec<SketchEntity> = sk
                .entities
                .iter()
                .filter(|e| matches!(e, SketchEntity::Line { .. }))
                .cloned()
                .collect();
            if let Some(SketchEntity::Line { a, b, .. }) =
                nearest_entity(&lines, [local.x as f64, local.y as f64], tol)
            {
                let world =
                    |p: &[f64; 2]| sketch_world.transform_point3(DVec3::new(p[0], p[1], 0.0));
                return Some(Ok((world(a), world(b))));
            }
        }
        let targets = self.collect_solid_pick_targets();
        let edge = pick_edge(self.core.camera, w, h, x, y, &targets, 7.5)?;
        let target = targets.iter().find(|t| t.solid_id == edge.solid_id)?;
        Some(
            straight_edge_ends(target.mesh, edge.edge_index, target.model)
                .map(|(a, b)| (a.as_dvec3(), b.as_dvec3()))
                .ok_or(()),
        )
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
            .and_then(Result::ok)
            .map(|(a, b)| (a.as_vec3(), b.as_vec3()));
        self.queue(InputExit::ClearHover);
        self.queue(InputExit::SetAxisHover(line));
    }

    // 點到曲線邊要明確報錯而不是默默忽略：使用者以為選了軸，
    // 之後打角度卻繞著舊軸轉，錯誤更難發現。
    pub(super) fn revolve_axis_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let Some(line) = self.axis_line_under(orig, dir, x, y, w, h) else {
            return;
        };
        let Ok((a, b)) = line else {
            self.queue_set_err(self.tr("err.revolve.need_line").to_owned());
            return;
        };
        let Some((_, sketch_world)) =
            self.core.feature.as_ref().and_then(|f| f.revolve.clone())
        else {
            return;
        };
        let Some(axis) = axis_in_sketch(sketch_world, a, b) else {
            self.queue_set_err(self.tr("err.revolve.bad_axis").to_owned());
            return;
        };
        self.queue(InputExit::SetCustomAxis(axis));
        // 不搶焦點：接著直接打數字會取代角度欄舊值，Enter 套用
        self.queue_set_ok(self.tr("msg.revolve.axis_set").to_owned());
    }
}
