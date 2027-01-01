//! 只替實體的一個面上色或換材質。

use super::check::{is_hex_color, run_checked, solid_mesh_world};
use crate::selector::{FaceOne, resolve_face_one};
use crate::{ApiError, Code};
use doc::SceneNode;
use geom::face_paint::{painted_faces, with_paint};
use geom::{DisplayMesh, FacePaint, MaterialSpec, TexturePlace};
use glam::DVec3;
use kernel_api::GeometryKernel;
use session::{Command, Session};

pub struct Look<'a> {
    pub color: Option<&'a str>,
    pub preset: Option<&'a str>,
    pub custom: Option<&'a str>,
    pub place: TexturePlace,
}

/// `look` 是 `None` 時拿掉這一面自己的材質。
pub fn paint_face<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    face: &FaceOne,
    look: Option<Look<'_>>,
) -> Result<String, ApiError> {
    let (mesh, world) = solid_mesh_world(session, kernel, id)?;
    let face = resolve_face_one(face, &crate::topology::faces(&mesh, &world), id, "face")?;
    let Some(SceneNode::Solid(solid)) = session.doc.find(id) else {
        return Err(ApiError::new(Code::Op, format!("物件 {id} 不是實體")));
    };
    let paints = match look {
        Some(look) => {
            let (point, normal) = middle(&mesh, face).ok_or_else(|| ApiError::new(Code::Op, "這個面沒有面積"))?;
            let mat = material(session, &look)?;
            let color = look.color.unwrap_or(&solid.color).to_owned();
            with_paint(&mesh, &solid.paints, FacePaint { point, normal, color, mat, place: look.place })
        }
        None => {
            let own = painted_faces(&mesh, &solid.paints)[face as usize];
            solid.paints.iter().enumerate().filter(|(i, _)| Some(*i) != own).map(|(_, p)| p.clone()).collect()
        }
    };
    run_checked(session, kernel, Command::SetFacePaints { id: id.to_owned(), paints })
}

fn material(session: &Session, look: &Look<'_>) -> Result<Option<MaterialSpec>, ApiError> {
    if let Some(c) = look.color.filter(|c| !is_hex_color(c)) {
        return Err(ApiError::new(Code::Schema, format!("顏色格式不正確：{c}")).with_hint("請用 #rrggbb"));
    }
    if let Some(id) = look.custom.filter(|id| session.doc.custom_material(id).is_none()) {
        return Err(ApiError::new(Code::NotFound, format!("找不到自訂材質：{id}")));
    }
    let mut known = geom::material::MATERIAL_CATEGORIES.iter().flat_map(|c| c.items.iter());
    if let Some(name) = look.preset.filter(|p| !known.any(|m| m.id == *p)) {
        return Err(ApiError::new(Code::Schema, format!("沒有這個材質：{name}")).with_hint("可用的材質同 set_material"));
    }
    let one = look.preset.or(look.custom).map(|_| MaterialSpec {
        preset: look.preset.unwrap_or("default").to_owned(),
        // 有指定顏色就疊在材質上
        overlay: look.color.is_some(),
        custom: look.custom.map(str::to_owned),
    });
    Ok(one)
}

/// 面上最大那個三角形的中心與朝向（實體局部座標）：一定在面上，中間有洞也一樣。
fn middle(mesh: &DisplayMesh, face: u32) -> Option<([f64; 3], [f64; 3])> {
    let r = mesh.faces.get(face as usize)?;
    let at = |i: u32| DVec3::from_array(std::array::from_fn(|k| f64::from(mesh.positions[i as usize * 3 + k])));
    mesh.indices[r.start as usize * 3..(r.start + r.count) as usize * 3]
        .chunks_exact(3)
        .map(|t| [at(t[0]), at(t[1]), at(t[2])])
        .map(|[a, b, c]| ((a + b + c) / 3.0, (b - a).cross(c - a)))
        .max_by(|x, y| x.1.length_squared().total_cmp(&y.1.length_squared()))
        .filter(|(_, n)| n.length_squared() > 0.0)
        .map(|(p, n)| (p.to_array(), n.normalize().to_array()))
}

#[cfg(test)]
#[path = "face_paint_tests.rs"]
mod tests;
