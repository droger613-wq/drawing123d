//! 用線把實體的面分成幾塊，並替各塊上色。

use super::check::{is_hex_color, require_node, run_checked, solid_mesh_world};
use crate::selector::{FaceOne, resolve_face_one};
use crate::{ApiError, Code};
use doc::{FaceLink, SceneNode, mat_to_t};
use geom::sketch::outline::{as_outline, divides};
use geom::{SketchEntity, geom_key};
use glam::{DMat4, DVec3};
use kernel_api::GeometryKernel;
use session::{Command, Session};

fn op_err(msg: impl Into<String>) -> ApiError {
    ApiError::new(Code::Op, msg.into())
}

/// `lines` 是世界座標的折線，投影到那一面上；至少要有一段把面分開。
pub fn divide_face<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    face: &FaceOne,
    lines: &[Vec<[f64; 3]>],
) -> Result<String, ApiError> {
    let (mesh, world) = solid_mesh_world(session, kernel, id)?;
    let faces = crate::topology::faces(&mesh, &world);
    let face = resolve_face_one(face, &faces, id, "face")?;
    let info = faces.iter().find(|f| f.index == face as usize).filter(|f| f.planar);
    let info = info.ok_or_else(|| op_err("只能分割平面"))?;
    let on = viewport::subpick::frame_from_face(DVec3::from_array(info.center).as_vec3(), DVec3::from_array(info.normal).as_vec3());
    let on = DMat4::from_cols_array(&on);
    let at = world.inverse() * on;
    let geom = match session.doc.find(id) {
        Some(SceneNode::Solid(s)) => s.geom.clone(),
        _ => return Err(op_err(format!("物件 {id} 不是實體"))),
    };
    let outline = kernel.project_face(&geom, face, &at.inverse().to_cols_array()).map_err(|e| ApiError::new(Code::Kernel, e))?;
    let outline = as_outline(outline);
    let drawn = drawn_lines(lines, &on.inverse());
    if !divides(&drawn, &outline) {
        return Err(op_err("這些線沒有把面分開").with_hint("線的兩端都要碰到面的邊緣，或和邊緣圍成封閉的形狀"));
    }
    run_checked(session, kernel, Command::AddSketch { t: mat_to_t(on), host_id: Some(id.to_owned()), name: None, entities: Vec::new() })?;
    let sketch = session.selection.first().cloned().ok_or_else(|| op_err("沒有建立草圖"))?;
    let link = FaceLink { face, at: mat_to_t(at), shape: geom_key(&geom) };
    run_checked(session, kernel, Command::DivideFace { id: sketch, entities: drawn, outline, face: link })
}

fn drawn_lines(lines: &[Vec<[f64; 3]>], to_sketch: &DMat4) -> Vec<SketchEntity> {
    let flat = |p: &[f64; 3]| {
        let q = to_sketch.transform_point3(DVec3::from_array(*p));
        [q.x, q.y]
    };
    lines
        .iter()
        .flat_map(|l| l.windows(2))
        .enumerate()
        .map(|(i, w)| SketchEntity::Line { id: format!("e_{}", i + 1), a: flat(&w[0]), b: flat(&w[1]) })
        .collect()
}

pub fn fill_region<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    point: [f64; 2],
    color: Option<&str>,
) -> Result<String, ApiError> {
    if !matches!(require_node(&session.doc, id)?, SceneNode::Sketch(_)) {
        return Err(op_err(format!("物件 {id} 不是草圖")));
    }
    if let Some(c) = color.filter(|c| !is_hex_color(c)) {
        return Err(ApiError::new(Code::Schema, format!("顏色格式錯誤：{c}")).with_hint("用 #rrggbb"));
    }
    run_checked(session, kernel, Command::SetRegionFill { id: id.to_owned(), points: vec![point], color: color.map(str::to_owned) })
}

#[cfg(test)]
#[path = "face_sketch_tests.rs"]
mod tests;
