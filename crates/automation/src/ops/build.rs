//! 建築元件：牆、樓板、門窗；樓梯和屋頂在 `stairs_roof.rs`。

use super::check::run_checked;
use super::feature::resolve_point;
use super::op::Op;
use crate::{ApiError, Code, Kernel};
use doc::{Doc, SceneNode};
use geom::build::{Build, Opening, Slab, Spot, Wall, WallSpec};
use geom::{SketchEntity, Transform};
use kernel_api::GeometryKernel;
use serde_json::{Value, json};
use session::{Command, Session};

pub(super) fn is_build_op(op: &Op) -> bool {
    matches!(
        op,
        Op::AddWall { .. } | Op::AddSlab { .. } | Op::AddOpening { .. } | Op::EditWall { .. } | Op::EditSlab { .. } |
        Op::EditOpening { .. } | Op::AddStairs { .. } | Op::EditStairs { .. } | Op::AddRoof { .. } | Op::EditRoof { .. } |
        Op::AddComponent { .. }
    )
}

/// `info` 裡建築元件的參數。
pub fn add_json(v: &mut Value, n: &SceneNode) {
    match n {
        SceneNode::Solid(s) => match &s.build {
            Some(Build::Wall(w)) => {
                v["wall"] = json!({
                    "points": w.path, "closed": w.closed, "thickness": w.t, "height": w.h, "align": w.align,
                    "lengths": w.lengths(), "openings": w.cuts.len(), "editable": s.build.as_ref().is_some_and(|b| b.geom().is_ok_and(|g| g == s.geom)),
                });
            }
            Some(Build::Slab(b)) => v["slab"] = json!({ "thickness": b.t, "below": b.top, "openings": b.cuts.len() }),
            Some(b) => super::stairs_roof::add_json(v, b),
            None => {}
        },
        SceneNode::Group(g) => {
            if let Some(o) = &g.opening {
                v["opening"] = json!({
                    "kind": o.kind, "wall": o.host, "segment": o.spot.seg, "along": o.spot.along, "sill": o.spot.sill,
                    "width": o.w, "height": o.h, "flip": o.flip, "turn": o.turn,
                });
            }
        }
        _ => {}
    }
}

pub(super) fn need(what: &str) -> ApiError {
    ApiError::new(Code::Schema, what)
}

fn at(pos: [f64; 3]) -> Transform {
    Transform { p: pos, ..Default::default() }
}

fn wall_of(doc: &Doc, id: &str) -> Result<Wall, ApiError> {
    match doc.live_build(id) {
        Some(Build::Wall(w)) => Ok(w.clone()),
        _ => Err(ApiError::new(Code::Op, format!("物件 {id} 不是牆，或形狀已經用別的工具改過"))),
    }
}

fn add_wall(op: &Op) -> Result<Command, ApiError> {
    let Op::AddWall { points, closed, sketch, lines, thickness, height, align, pos } = op else { unreachable!("分派已確認") };
    let plain = WallSpec::default();
    let spec = WallSpec { t: thickness.unwrap_or(plain.t), h: height.unwrap_or(plain.h), align: *align };
    match sketch {
        Some(_) if !points.is_empty() => Err(need("points 和 sketch 只能給一個")),
        Some(id) => Ok(Command::BuildWalls { sketch_id: id.clone(), lines: lines.clone(), spec, consume: false }),
        None => {
            let wall = Wall { path: points.clone(), closed: *closed, t: spec.t, h: spec.h, align: spec.align, cuts: Vec::new() };
            Ok(Command::AddBuild { build: Box::new(Build::Wall(wall)), t: at(*pos) })
        }
    }
}

fn add_slab(session: &Session, kernel: &mut Kernel, op: &Op) -> Result<Command, ApiError> {
    let Op::AddSlab { points, sketch, point, thickness, below, pos } = op else { unreachable!("分派已確認") };
    let (t, top) = (thickness.unwrap_or(150.0), *below);
    if let Some(id) = sketch {
        if !points.is_empty() {
            return Err(need("points 和 sketch 只能給一個"));
        }
        let Some(SceneNode::Sketch(sk)) = session.doc.find(id) else {
            return Err(ApiError::new(Code::NotFound, format!("找不到草圖：{id}")));
        };
        let point = resolve_point(kernel, sk, *point)?;
        return Ok(Command::BuildSlabs { sketch_id: id.clone(), points: vec![point], t, top, consume: false });
    }
    if points.len() < 3 {
        return Err(need("points 至少要三個點"));
    }
    let n = points.len();
    let line = |i: usize| SketchEntity::Line { id: format!("s{i}"), a: points[i], b: points[(i + 1) % n] };
    let entities: Vec<SketchEntity> = (0..n).map(line).collect();
    let regions = kernel.sketch_regions(&entities).map_err(|e| ApiError::new(Code::Kernel, e))?;
    let [region] = regions.as_slice() else { return Err(need("points 要圍成一個不交叉的範圍")) };
    let slab = Slab { entities, point: region.point, t, top, cuts: Vec::new() };
    Ok(Command::AddBuild { build: Box::new(Build::Slab(slab)), t: at(*pos) })
}

fn add_opening(doc: &Doc, op: &Op) -> Result<Command, ApiError> {
    let Op::AddOpening { wall, kind, segment, along, sill, width, height, flip, turn } = op else { unreachable!("分派已確認") };
    let w = wall_of(doc, wall)?;
    let seg = segment.unwrap_or(0);
    let len = *w.lengths().get(seg).ok_or_else(|| need("這面牆沒有這一段"))?;
    let plain = Opening::new(*kind, w.t);
    let (width, height) = (width.unwrap_or(plain.w), height.unwrap_or(plain.h));
    let low = kind.sill().min(w.h - height).max(0.0);
    let spot = Spot { seg, along: along.unwrap_or(len / 2.0), sill: sill.unwrap_or(low) };
    let opening = Opening { w: width, h: height, flip: flip.unwrap_or(false), turn: turn.unwrap_or(false), spot, ..plain };
    Ok(Command::AddOpening { wall: wall.clone(), opening })
}

fn edit_wall(doc: &Doc, op: &Op) -> Result<Command, ApiError> {
    let Op::EditWall { id, thickness, height, align, points, segment, length } = op else { unreachable!("分派已確認") };
    let mut w = wall_of(doc, id)?;
    w.t = thickness.unwrap_or(w.t);
    w.h = height.unwrap_or(w.h);
    w.align = align.unwrap_or(w.align);
    if let Some(p) = points {
        w.path.clone_from(p);
    }
    match (segment, length) {
        (Some(seg), Some(len)) => w.set_length(*seg, *len).map_err(|e| ApiError::new(Code::Op, e))?,
        (None, None) => {}
        _ => return Err(need("segment 和 length 要一起給")),
    }
    Ok(Command::SetBuild { id: id.clone(), build: Box::new(Build::Wall(w)) })
}

fn edit_slab(doc: &Doc, id: &str, thickness: f64) -> Result<Command, ApiError> {
    let Some(Build::Slab(s)) = doc.live_build(id) else {
        return Err(ApiError::new(Code::Op, format!("物件 {id} 不是樓板，或形狀已經用別的工具改過")));
    };
    let build = Box::new(Build::Slab(Slab { t: thickness, ..s.clone() }));
    Ok(Command::SetBuild { id: id.to_owned(), build })
}

fn edit_opening(doc: &Doc, op: &Op) -> Result<Command, ApiError> {
    let Op::EditOpening { id, segment, along, sill, width, height, flip, turn } = op else { unreachable!("分派已確認") };
    let mut o = doc.opening(id).cloned().ok_or_else(|| ApiError::new(Code::Op, format!("物件 {id} 不是門窗")))?;
    o.spot.seg = segment.unwrap_or(o.spot.seg);
    o.spot.along = along.unwrap_or(o.spot.along);
    o.spot.sill = sill.unwrap_or(o.spot.sill);
    o.w = width.unwrap_or(o.w);
    o.h = height.unwrap_or(o.h);
    o.flip = flip.unwrap_or(o.flip);
    o.turn = turn.unwrap_or(o.turn);
    Ok(Command::SetOpening { id: id.clone(), opening: o })
}

fn add_component(doc: &Doc, op: &Op) -> Result<Command, ApiError> {
    let Op::AddComponent { component, wall, segment, along, sill, flip, turn, pos, name } = op else {
        unreachable!("分派已確認")
    };
    let def = geom::build::component(component)
        .ok_or_else(|| ApiError::new(Code::Schema, format!("找不到內建元件：{component}")))?;
    match def.kind {
        geom::build::ComponentKind::Opening { kind, w, h, sill: def_sill } => {
            let Some(wall) = wall else {
                return Err(need("門窗元件需要給 wall"));
            };
            let wall_data = wall_of(doc, wall)?;
            let seg = segment.unwrap_or(0);
            let len = *wall_data.lengths().get(seg).ok_or_else(|| need("這面牆沒有這一段"))?;
            let low = def_sill.min(wall_data.h - h).max(0.0);
            let spot = Spot { seg, along: along.unwrap_or(len / 2.0), sill: sill.unwrap_or(low) };
            let turn_bool = (turn.rem_euclid(360.0) - 180.0).abs() < 90.0;
            let opening = Opening {
                w,
                h,
                flip: flip.unwrap_or(false),
                turn: turn_bool,
                spot,
                ..Opening::new(kind, wall_data.t)
            };
            Ok(Command::AddOpening { wall: wall.clone(), opening })
        }
        geom::build::ComponentKind::Furniture { .. } => {
            if wall.is_some() {
                return Err(need("家具元件不能指定 wall，請用 pos 與 turn 擺放"));
            }
            let t = Transform {
                p: *pos,
                q: glam::DQuat::from_rotation_z(turn.to_radians()).to_array(),
                s: [1.0; 3],
            };
            Ok(Command::AddComponent {
                component: component.clone(),
                t,
                name: name.clone(),
            })
        }
    }
}

pub(super) fn apply(session: &mut Session, kernel: &mut Kernel, op: &Op) -> Result<String, ApiError> {
    let cmd = match op {
        Op::AddWall { .. } => add_wall(op)?,
        Op::AddSlab { .. } => add_slab(session, kernel, op)?,
        Op::AddOpening { .. } => add_opening(&session.doc, op)?,
        Op::EditWall { .. } => edit_wall(&session.doc, op)?,
        Op::EditSlab { id, thickness } => edit_slab(&session.doc, id, *thickness)?,
        Op::EditOpening { .. } => edit_opening(&session.doc, op)?,
        Op::AddComponent { .. } => add_component(&session.doc, op)?,
        _ => super::stairs_roof::command(&session.doc, op)?,
    };
    run_checked(session, kernel, cmd)
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
