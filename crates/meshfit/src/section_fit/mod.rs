//! 剖面折線擬合成草圖的直線、圓弧與圓（「剖面取樣成草圖」的第二步）。
//!
//! 移植自 SurfaceCraft（<https://github.com/d0pawlus/SurfaceCraft>，版本 e8293d0）的
//! `crates/sketch/src/chains/`。Copyright (c) 2026 SurfaceCraft contributors，
//! 授權 MIT OR Apache-2.0，本專案採 Apache-2.0。
//!
//! 已修改：輸出改為 [`SketchEntity`]，圓弧由「圓心＋兩端點」換算成「圓心、半徑、起訖角」；
//! 拿掉自動約束與草圖轉正（依賴它自己的求解器）；線性方程改用本套件的 `linalg`；
//! 圓弧加上相鄰點角度上限，避免共圓的角點被誤認成圓弧。

mod build;
mod primitive;
mod segment;
mod spline;
#[cfg(test)]
mod tests;

pub use spline::fit_section_spline;

use crate::section_cut::SectionChain;
use geom::SketchEntity;

/// 預設擬合容差（mm）。
pub const DEFAULT_SECTION_TOLERANCE: f64 = 0.05;

/// 一條剖面折線的擬合結果。
#[derive(Clone, Debug, PartialEq)]
pub struct SectionFit {
    /// 依序首尾相接的直線與圓弧，或單獨一個圓。
    pub entities: Vec<SketchEntity>,
    /// 取樣點到所屬圖元的均方根誤差（mm）。
    pub rms: f64,
    /// 取樣點到所屬圖元的最大誤差（mm）。
    pub max: f64,
}

/// 折線無法擬合的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionFitError {
    /// 座標含有無限大或 NaN。
    NotFinite,
    /// 不到兩個相異點，或總長短於 4 倍容差。
    TooShort,
    /// 找不到符合的直線或圓弧。
    NotFitted,
}

/// 把剖面折線擬合成草圖圖元。
///
/// `tolerance`（mm）是每段均方根誤差的上限，單點最多可到 3 倍；不是正數時用
/// [`DEFAULT_SECTION_TOLERANCE`]。接點與圓弧換算後誤差可能略增，以回傳的 `rms`、`max` 為準。
/// `next_id` 供應圖元編號。
pub fn fit_section(
    chain: &SectionChain,
    tolerance: f64,
    next_id: &mut impl FnMut() -> String,
) -> Result<SectionFit, SectionFitError> {
    let tol = if tolerance.is_finite() && tolerance > 0.0 { tolerance } else { DEFAULT_SECTION_TOLERANCE };
    let (samples, pieces) = segment::segment(chain, tol)?;
    build::build(&samples, &pieces, tol, next_id).ok_or(SectionFitError::NotFitted)
}
