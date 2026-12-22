//! 幾何結果把關：布林與特徵套用在寫入文件前都走這裡，桌面、指令列與
//! Session 共用同一套判準。回 Err 時呼叫端不得寫入文件。
use crate::{GeometryKernel, MeshOutput};
use geom::{BoolOp, Geom};

/// 布林嚴格檢查錯誤訊息的開頭（桌面端用它換成 i18n 的回滾訊息）。
pub const STRICT_PREFIX: &str = "嚴格布林：";

/// 超過這個面數時，引擎的體積是由網格算的（和引擎的 HEAVY_FACES 相同），只能寬鬆比較。
const APPROX_VOLUME_FACES: usize = 300;
const EXACT_TOLERANCE: f64 = 1e-4;
const APPROX_TOLERANCE: f64 = 2e-2;

/// 布林結果必須落在運算元體積的數學界限內、是實體且無壞面；超出界限代表
/// 核心為了成功而移動了工具或產生近似結果（0.37.0 嚴格布林）。
/// `group_volumes` 依序為各組體積（第一組是目標）；`largest_operand` 是單一
/// 運算元的最大體積（同組運算元可能互相重疊，聯集下限不能用整組加總）。
fn check_boolean(
    op: BoolOp,
    group_volumes: &[f64],
    largest_operand: f64,
    out: &MeshOutput,
    rel_tolerance: f64,
) -> Result<(), String> {
    let fail = |why: &str| Err(format!("{STRICT_PREFIX}{why}，已回滾"));
    let result = out.mesh.volume.abs();
    if group_volumes.is_empty() || group_volumes.iter().any(|v| !v.is_finite()) {
        return fail("運算元體積無效");
    }
    if !result.is_finite() || result <= 1e-9 {
        return fail("結果是空的（物體之間沒有重疊或已被完全減去）");
    }
    if out.solids == 0 {
        return fail("結果不是實體");
    }
    if out.bad_faces > 0 {
        return fail(&format!("結果有 {} 個壞面", out.bad_faces));
    }
    let sum: f64 = group_volumes.iter().sum();
    let tol = (sum * rel_tolerance).max(1e-6);
    let ok = match op {
        BoolOp::Union => result <= sum + tol && result >= largest_operand - tol,
        BoolOp::Cut => result <= group_volumes[0] + tol,
        BoolOp::Common => result <= group_volumes.iter().copied().fold(f64::INFINITY, f64::min) + tol,
    };
    if ok {
        Ok(())
    } else {
        fail(&format!("結果體積 {result:.3} 超出運算元界限（疑似移動工具的近似結果）"))
    }
}

/// 建出布林結果並做嚴格檢查。`geom` 必須是不含網格物件的 `Geom::Bool`
/// （含網格的布林走 `mesh_boolean`）。
pub fn strict_boolean_mesh<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    op: BoolOp,
    geom: &Geom,
) -> Result<MeshOutput, String> {
    let Geom::Bool { groups, .. } = geom else {
        return Err(format!("{STRICT_PREFIX}布林資料不正確，已回滾"));
    };
    let mut volumes = Vec::with_capacity(groups.len());
    let mut largest = 0.0_f64;
    let mut approximate = false;
    for group in groups {
        let mut sum = 0.0;
        for operand in group {
            let out = kernel.mesh(&operand.geom)?;
            approximate |= out.mesh.faces.len() > APPROX_VOLUME_FACES;
            let volume = out.mesh.volume.abs() * det3(&operand.m).abs();
            largest = largest.max(volume);
            sum += volume;
        }
        volumes.push(sum);
    }
    let out = kernel.mesh(geom)?;
    approximate |= out.mesh.faces.len() > APPROX_VOLUME_FACES;
    let tolerance = if approximate { APPROX_TOLERANCE } else { EXACT_TOLERANCE };
    check_boolean(op, &volumes, largest, &out, tolerance)?;
    Ok(out)
}

/// 建出特徵結果並確認它還是可用的實體：有實體、體積不為 0、壞面不比來源多
/// （匯入檔原本就有壞面時仍可編輯）。網格物件與 NURBS 曲面本來就可能沒有
/// 實體，原樣放行。
pub fn verified_mesh<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    geom: &Geom,
) -> Result<MeshOutput, String> {
    let out = kernel.mesh(geom)?;
    let is_feature = matches!(
        geom,
        Geom::Bool { .. }
            | Geom::Extrude { .. }
            | Geom::Revolve { .. }
            | Geom::FaceExtrude { .. }
            | Geom::Fillet { .. }
            | Geom::Chamfer { .. }
            | Geom::EdgeTweak { .. }
            | Geom::Shell { .. }
    );
    if !is_feature || geom.has_mesh() || geom.has_nurbs() {
        return Ok(out);
    }
    let volume = out.mesh.volume.abs();
    if out.solids == 0 || !volume.is_finite() || volume <= 1e-9 {
        return Err("運算結果不是實體或體積為 0（模型保持原狀）".into());
    }
    if out.bad_faces > 0 && out.bad_faces > source_bad_faces(kernel, geom)? {
        return Err(format!("運算結果有 {} 個壞面（模型保持原狀）", out.bad_faces));
    }
    Ok(out)
}

fn source_bad_faces<K: GeometryKernel + ?Sized>(kernel: &mut K, geom: &Geom) -> Result<u32, String> {
    match geom {
        Geom::FaceExtrude { base, .. }
        | Geom::Fillet { base, .. }
        | Geom::Chamfer { base, .. }
        | Geom::EdgeTweak { base, .. }
        | Geom::Shell { base, .. } => Ok(kernel.mesh(base)?.bad_faces),
        Geom::Bool { groups, .. } => {
            let mut total = 0;
            for operand in groups.iter().flatten() {
                total += kernel.mesh(&operand.geom)?.bad_faces;
            }
            Ok(total)
        }
        _ => Ok(0),
    }
}

/// column-major 4x4 的左上 3x3 行列式（體積縮放倍率）。
fn det3(m: &[f64; 16]) -> f64 {
    m[0] * (m[5] * m[10] - m[9] * m[6]) - m[4] * (m[1] * m[10] - m[9] * m[2])
        + m[8] * (m[1] * m[6] - m[5] * m[2])
}

#[cfg(test)]
mod tests;
