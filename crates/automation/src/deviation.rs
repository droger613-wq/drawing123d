//! `query` 的偏差比對：重建出來的實體和原網格差多少。
//! 計算與介面的「偏差熱力圖」共用 `viewport::deviation`。

use crate::topology::round6;
use crate::{ApiError, Code};
use doc::Doc;
use geom::Geom;
use kernel_api::GeometryKernel;
use serde_json::{json, Value};
use viewport::deviation::{compare, DeviationError};

const DEFAULT_TOLERANCE: f64 = 0.1;

pub(crate) fn query<K: GeometryKernel>(
    kernel: &mut K,
    doc: &Doc,
    reference: &str,
    ids: &[String],
    tolerance: Option<f64>,
) -> Result<Value, ApiError> {
    let tolerance = tolerance.unwrap_or(DEFAULT_TOLERANCE);
    if !(tolerance > 0.0 && tolerance.is_finite()) {
        return Err(ApiError::new(Code::Schema, "tolerance 必須大於 0").with_field("tolerance"));
    }
    if ids.is_empty() || ids.iter().any(|i| i == reference) {
        return Err(ApiError::new(Code::Usage, "deviation 要用 ids 指定要比對的實體（不含原網格）"));
    }
    let flats = doc.flatten(false);
    let find = |id: &str| {
        flats.iter().find(|f| f.id == id || f.top_id == id).ok_or_else(|| {
            ApiError::new(Code::NotFound, format!("找不到實體：{id}")).with_hint("先用 info 查目前的 id")
        })
    };
    let source = find(reference)?;
    let Geom::Mesh { data, .. } = &*source.geom else {
        return Err(ApiError::new(Code::Op, format!("物件 {reference} 不是網格")));
    };
    let mesh = geom::decode_mesh_b64(data).map_err(|e| ApiError::new(Code::Op, e))?;
    let mut shown = Vec::new();
    for id in ids {
        let f = find(id)?;
        let out = kernel.mesh(&f.geom).map_err(|e| ApiError::new(Code::Kernel, e))?;
        shown.push((out.mesh, f.world));
    }
    let targets: Vec<_> = shown.iter().map(|(m, w)| (m, *w)).collect();
    let d = compare(&mesh, &source.world, &targets).map_err(|e| {
        ApiError::new(Code::Op, match e {
            DeviationError::Invalid => "網格資料是空的或壞掉",
            DeviationError::Apart => "兩者的外框沒有重疊，無法比對",
        })
    })?;
    Ok(json!({
        "reference": reference,
        "ids": ids,
        "tolerance": tolerance,
        "within_percent": round6(d.within(tolerance) * 100.0),
        "mean": round6(d.mean),
        "max": round6(d.max),
        "missing_p95": round6(d.missing_p95),
        "missing_max": round6(d.missing_max),
    }))
}
