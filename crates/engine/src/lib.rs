//! Drawing123D 幾何引擎：[`direct`] 提供直接的 Rust API（實作 `kernel_api::GeometryKernel`），
//! 本檔只放模組宣告與各模組共用的小工具。
pub mod anim_export;
pub mod scenes_html;
mod glb_soup;
pub use glb_soup::static_glb;
mod bevy_scenes;
pub mod direct;
mod bezier_solid;
mod mesh_bool;
pub mod mesh_convert;
mod mesh_hint;
#[cfg(not(target_arch = "wasm32"))]
mod worker_guard;

use cadrum::d123::Shape;

/// WASM 啟動時必須在首次呼叫 OCCT 前執行一次，初始化 cadrum 的 C++ 靜態建構子。
#[cfg(target_arch = "wasm32")]
pub fn init_wasm() {
    cadrum::__anchor_wasi_stub();
    unsafe extern "C" {
        fn __wasm_call_ctors();
    }
    unsafe { __wasm_call_ctors() };
}

/// 和 V15 kernel.ts 相同：面數超過這個值就用粗略外框、由網格算體積
pub(crate) const HEAVY_FACES: u32 = 300;
pub(crate) const CACHE_LIMIT: usize = 400;

/// 尺寸都要大於 0（訊息同 V15）
fn positive(values: &[f64], names: &[&str]) -> Result<(), String> {
    match values.iter().zip(names).find(|&(&v, _)| v <= 0.0) {
        Some((_, name)) => Err(format!("尺寸「{name}」必須大於 0")),
        None => Ok(()),
    }
}

pub(crate) fn prim(kind: u8, p: &[f64]) -> Result<Shape, String> {
    let need = [3, 1, 2, 3, 2, 3, 3, 3, 1, 7];
    if need.get(kind as usize) != Some(&p.len()) || p.iter().any(|v| !v.is_finite()) {
        return Err("形體參數不正確".into());
    }
    let mut p = p.to_vec();
    match kind {
        3 => {
            p[0] = p[0].max(0.0);
            p[1] = p[1].max(0.0);
            positive(&p[2..3], &["高"])?;
            if p[0] <= 0.0 && p[1] <= 0.0 {
                return Err("圓錐的底半徑與頂半徑不可同時為 0".into());
            }
        }
        6 | 7 => {
            p[0] = (p[0] + 0.5).floor();
            if !(3.0..=64.0).contains(&p[0]) {
                return Err("邊數必須介於 3 到 64".into());
            }
            positive(&p[1..3], &["半徑", "高"])?;
        }
        // 螺紋 d, pitch, h, clearance, profile, hand, leadIn：完整檢查（含訊息）在畫面端 validateThreadParams
        // profile=2/3 是內螺紋牙溝刀具（螺紋孔真牙型，2 三角／3 梯形）：d=公稱徑、clearance=牙高，
        // 小徑半徑 = d/2 − clearance；參數不合或掃掠失敗時退回底孔圓柱，
        // 不讓整顆宿主消失（退回條件與提示在 doc/session 層先擋一輪）。
        // 圈數上限 240 須涵蓋 doc 的 MAX_THREAD_TURNS=160＋margin／螺距：
        // 舊上限 60 會把 100 圈牙刀靜默退成底孔圓柱（多切量 0），
        // 長牙差集另由 build_bool 分段逐支切，不靠單支長刀一次成功。
        9 if p[4] == 2.0 || p[4] == 3.0 => {
            let minor_r = p[0] / 2.0 - p[3];
            let valid = p[0] > 0.0 && p[1] > 0.0 && p[2] > 0.0 && p[3] > 0.01
                && p[3] <= 0.7 * p[1] && p[2] / p[1] <= 240.0 && minor_r > 0.1
                && p[1] <= minor_r * 2.0;
            if valid {
                return Shape::prim(9, &p).or_else(|_| Shape::prim(2, &[minor_r, p[2]]));
            }
            if minor_r > 0.0 && p[2] > 0.0 {
                return Shape::prim(2, &[minor_r, p[2]]);
            }
            return Err("螺紋參數不正確".into());
        }
        9 => {
            let depth = if p[4] == 1.0 { 0.5 } else { 0.6134 } * p[1];
            if p[0] <= 0.0 || p[1] <= 0.0 || p[2] <= 0.0 || p[2] / p[1] > 60.0 || p[0] / 2.0 - p[3] - depth <= 0.1 {
                return Err("螺紋參數不正確".into());
            }
        }
        _ => {
            let names: &[&str] = match kind {
                0 => &["寬", "深", "高"],
                1 | 8 => &["半徑"],
                2 => &["半徑", "高"],
                4 => &["環半徑", "管半徑"],
                _ => &["長", "寬", "高"],
            };
            positive(&p, names)?;
            if kind == 4 && p[1] >= p[0] {
                return Err("圓環的管半徑必須小於環半徑".into());
            }
        }
    }
    Shape::prim(u32::from(kind), &p)
}

pub(crate) fn mesh_volume(positions: &[f32], indices: &[u32]) -> f64 {
    let at = |i: u32| {
        let k = i as usize * 3;
        [positions[k] as f64, positions[k + 1] as f64, positions[k + 2] as f64]
    };
    let sum: f64 = indices
        .chunks_exact(3)
        .map(|t| {
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum();
    sum.abs() / 6.0
}
