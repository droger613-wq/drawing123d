//! 建築元件：樓梯和屋頂。

use super::build::need;
use super::op::Op;
use crate::{ApiError, Code};
use doc::{Doc, mat_to_t, t_to_mat};
use geom::Transform;
use geom::build::{Build, RailSide, Roof, RoofKind, StairShape, Stairs};
use glam::DQuat;
use serde_json::{Value, json};
use session::Command;

/// `info` 裡樓梯和屋頂的參數。
pub(super) fn add_json(v: &mut Value, b: &Build) {
    match b {
        Build::Stairs(s) => {
            v["stairs"] = json!({
                "height": s.h, "width": s.w, "steps": s.steps, "riser": s.riser(), "going": s.going,
                "thickness": s.t, "shape": s.shape, "rail": s.rail, "rail_height": s.rail_h,
            });
        }
        Build::Roof(r) => {
            v["roof"] = json!({
                "kind": r.kind, "width": r.w, "depth": r.d, "angle": r.angle, "overhang": r.over,
                "thickness": r.t, "gable": r.gable, "top": r.top(), "wall": r.host, "outline": r.outline.len(),
            });
        }
        _ => {}
    }
}

fn at(pos: [f64; 3], turn: f64) -> Transform {
    Transform { p: pos, q: DQuat::from_rotation_z(turn.to_radians()).to_array(), s: [1.0; 3] }
}

fn lost(id: &str, what: &str) -> ApiError {
    ApiError::new(Code::Op, format!("物件 {id} 不是{what}，或形狀已經用別的工具改過"))
}

/// 沒給的尺寸照舊。
type StairSizes<'a> = (
    &'a Option<f64>,
    &'a Option<f64>,
    &'a Option<usize>,
    &'a Option<f64>,
    &'a Option<f64>,
    &'a Option<StairShape>,
    &'a Option<RailSide>,
    &'a Option<f64>,
);

fn sized_stairs(mut s: Stairs, (height, width, steps, going, thickness, shape, rail, rail_height): StairSizes) -> Stairs {
    if let Some(h) = *height {
        if s.steps == Stairs::steps_for(s.h) {
            s.steps = Stairs::steps_for(h);
        }
        s.h = h;
    }
    s.w = width.unwrap_or(s.w);
    s.steps = steps.unwrap_or(s.steps);
    s.going = going.unwrap_or(s.going);
    s.t = thickness.unwrap_or(s.t);
    s.shape = shape.unwrap_or(s.shape);
    s.rail = rail.unwrap_or(s.rail);
    s.rail_h = rail_height.unwrap_or(s.rail_h);
    s
}

type RoofSizes<'a> = (&'a Option<RoofKind>, &'a Option<f64>, &'a Option<f64>, &'a Option<f64>, &'a Option<f64>);

fn sized_roof(mut r: Roof, (kind, angle, overhang, thickness, gable): RoofSizes) -> Roof {
    r.kind = kind.unwrap_or(r.kind);
    r.angle = angle.unwrap_or(r.angle);
    r.over = overhang.unwrap_or(r.over);
    r.t = thickness.unwrap_or(r.t);
    r.gable = gable.unwrap_or(r.gable);
    r
}

fn add_roof(doc: &Doc, op: &Op) -> Result<Command, ApiError> {
    let Op::AddRoof { wall, width, depth, kind, angle, overhang, thickness, gable, pos, turn } = op else { unreachable!("分派已確認") };
    let (roof, t) = match (wall, width, depth) {
        (Some(id), None, None) => {
            let Some(Build::Wall(w)) = doc.live_build(id) else { return Err(lost(id, "牆")) };
            let (mut roof, t) = Roof::over_wall(w).ok_or_else(|| need("這面牆蓋不上屋頂"))?;
            roof.host = Some(id.clone());
            let world = doc.world_of(id).unwrap_or_default();
            (roof, mat_to_t(world * t_to_mat(&t)))
        }
        (None, Some(w), Some(d)) => (Roof::new(*w, *d), at(*pos, *turn)),
        _ => return Err(need("給 wall，或給 width 和 depth")),
    };
    let roof = sized_roof(roof, (kind, angle, overhang, thickness, gable));
    Ok(Command::AddBuild { build: Box::new(Build::Roof(roof)), t })
}

pub(super) fn command(doc: &Doc, op: &Op) -> Result<Command, ApiError> {
    match op {
        Op::AddStairs { height, width, steps, going, thickness, shape, rail, rail_height, pos, turn } => {
            let s = sized_stairs(Stairs::new(3000.0), (height, width, steps, going, thickness, shape, rail, rail_height));
            Ok(Command::AddBuild { build: Box::new(Build::Stairs(s)), t: at(*pos, *turn) })
        }
        Op::EditStairs { id, height, width, steps, going, thickness, shape, rail, rail_height } => {
            let Some(Build::Stairs(s)) = doc.live_build(id) else { return Err(lost(id, "樓梯")) };
            let s = sized_stairs(s.clone(), (height, width, steps, going, thickness, shape, rail, rail_height));
            Ok(Command::SetBuild { id: id.clone(), build: Box::new(Build::Stairs(s)) })
        }
        Op::AddRoof { .. } => add_roof(doc, op),
        Op::EditRoof { id, width, depth, kind, angle, overhang, thickness, gable } => {
            let Some(Build::Roof(r)) = doc.live_build(id) else { return Err(lost(id, "屋頂")) };
            let mut r = sized_roof(r.clone(), (kind, angle, overhang, thickness, gable));
            if width.is_some() || depth.is_some() {
                r.host = None;
                r.outline.clear();
            }
            (r.w, r.d) = (width.unwrap_or(r.w), depth.unwrap_or(r.d));
            Ok(Command::SetBuild { id: id.clone(), build: Box::new(Build::Roof(r)) })
        }
        _ => unreachable!("只接受樓梯和屋頂的操作"),
    }
}
