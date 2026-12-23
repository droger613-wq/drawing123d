//! 網格造型（0.38.0）：QEM 簡化、抽殼、倒角、細分曲面。
//! 對象是實體的網格（匯入網格直接用，參數實體先取網格），結果以
//! Geom::Mesh 寫回同一物件（單筆 Undo）；參數歷史不保留，操作前
//! 文件可 Undo 還原。演算法在 geom::mesh_ops（自寫，未用 Sculta 程式碼）。

use super::{require_node, run_checked};
use crate::{ApiError, Code};
use doc::SceneNode;
use geom::{Geom, WeldedMesh};
use kernel_api::GeometryKernel;
use session::{Command, Session};

pub(super) fn local_mesh<K: GeometryKernel>(
    session: &Session,
    kernel: &mut K,
    id: &str,
) -> Result<WeldedMesh, ApiError> {
    require_node(&session.doc, id)?;
    let geom = match session.doc.find(id) {
        Some(SceneNode::Solid(s)) => s.geom.clone(),
        _ => return Err(ApiError::new(Code::Op, format!("物件 {id} 不是實體"))),
    };
    if let Geom::Mesh { data, .. } = &geom {
        return geom::decode_mesh_b64(data).map_err(|e| ApiError::new(Code::Op, e));
    }
    let out = kernel
        .mesh(&geom)
        .map_err(|e| ApiError::new(Code::Kernel, e))?;
    Ok(geom::mesh_ops::weld(&out.mesh.positions, &out.mesh.indices))
}

fn apply<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    mesh: WeldedMesh,
    what: &str,
) -> Result<String, ApiError> {
    let faces = mesh.indices.len() / 3;
    if faces == 0 {
        return Err(ApiError::new(
            Code::Op,
            format!("{what}結果是空網格，未套用"),
        ));
    }
    let data = geom::encode_mesh_b64(&mesh);
    let hash = geom::hash_text(&data);
    let msg = run_checked(
        session,
        kernel,
        Command::ReplaceMesh {
            id: id.to_owned(),
            data,
            hash,
        },
    )?;
    Ok(format!("{msg}（{what}後 {faces} 面）"))
}

pub fn mesh_decimate<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    target_faces: Option<usize>,
    ratio: Option<f64>,
) -> Result<String, ApiError> {
    let mesh = local_mesh(session, kernel, id)?;
    let cur = mesh.indices.len() / 3;
    let target = match (target_faces, ratio) {
        (Some(t), _) => t,
        (None, Some(r)) => {
            if !(r > 0.0 && r <= 1.0) {
                return Err(ApiError::new(Code::Schema, "ratio 需在 (0, 1] 之間")
                    .with_field("ratio"));
            }
            ((cur as f64 * r).round() as usize).max(4)
        }
        (None, None) => {
            return Err(ApiError::new(
                Code::Schema,
                "請給 target_faces 或 ratio 其中一個",
            ))
        }
    };
    if target < 4 {
        return Err(ApiError::new(Code::Schema, "target_faces 至少 4")
            .with_field("target_faces"));
    }
    if target >= cur {
        return Err(ApiError::new(
            Code::Op,
            format!("目前 {cur} 面，目標 {target} 面沒有減少，未套用"),
        ));
    }
    let out = geom::mesh_ops::decimate_qem(&mesh, target)
        .map_err(|e| ApiError::new(Code::Op, e))?;
    apply(session, kernel, id, out, "網格簡化")
}

pub fn mesh_shell<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    thickness: f64,
    open_top: bool,
) -> Result<String, ApiError> {
    if !(thickness > 0.0 && thickness.is_finite()) {
        return Err(ApiError::new(Code::Schema, "thickness 必須大於 0")
            .with_field("thickness"));
    }
    let mesh = local_mesh(session, kernel, id)?;
    let out = geom::mesh_ops::shell_mesh(&mesh, thickness, open_top)
        .map_err(|e| ApiError::new(Code::Op, e))?;
    apply(session, kernel, id, out, "網格抽殼")
}

pub fn mesh_bevel<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    width: f64,
) -> Result<String, ApiError> {
    if !(width > 0.0 && width.is_finite()) {
        return Err(
            ApiError::new(Code::Schema, "width 必須大於 0").with_field("width")
        );
    }
    let mesh = local_mesh(session, kernel, id)?;
    let out = geom::mesh_ops::bevel_mesh(&mesh, width)
        .map_err(|e| ApiError::new(Code::Op, e))?;
    apply(session, kernel, id, out, "網格倒角")
}

pub fn mesh_subsurf<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    id: &str,
    levels: u32,
) -> Result<String, ApiError> {
    if !(1..=3).contains(&levels) {
        return Err(ApiError::new(Code::Schema, "levels 需在 1 到 3 之間")
            .with_field("levels"));
    }
    let mesh = local_mesh(session, kernel, id)?;
    let out = geom::mesh_ops::subsurf_mesh(&mesh, levels)
        .map_err(|e| ApiError::new(Code::Op, e))?;
    apply(session, kernel, id, out, "細分曲面")
}
