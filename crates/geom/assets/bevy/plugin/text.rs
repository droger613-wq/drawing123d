//! 畫面上文字的字型與顏色。

use bevy::prelude::*;
use bevy::text::FontSource;

pub(crate) const INK: Color = Color::srgb(0.15, 0.19, 0.25);
pub(crate) const PAPER: Color = Color::srgba(1.0, 1.0, 1.0, 0.94);
pub(crate) const ACCENT: Color = Color::srgb(0.10, 0.37, 0.71);

/// 字型用系統的，中文才顯示得出來。
pub(crate) fn font(size: f32) -> TextFont {
    TextFont { font: FontSource::sans_serif(), font_size: FontSize::Px(size), ..default() }
}
