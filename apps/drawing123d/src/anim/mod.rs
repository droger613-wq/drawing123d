//! 動畫分頁的段落管理、時間軸與工具（0.33.6 起無動作編輯面板）。
//!
//! 所有修改都經 `automation::ops::anim` 規劃成一筆 `Command` 再走 `App::exec`，
//! 所以 CLI／MCP 與桌面、網頁版的行為與存檔一致，每次確認都是一個復原步驟。
//! 數值欄位先改編輯草稿，拖曳放開、按 Enter 或離開欄位才寫回文件。
//! 本模組只放子模組宣告與跨檔共用的小工具；面板本體在 `panel`，
//! 時間軸在 `timeline`，碰撞／物理／爆炸／路徑分別在同名子模組。

mod collision_ui;
mod explode_ui;
mod panel;
pub(crate) mod path_ui;
mod physics_ui;
mod timeline;

use eframe::egui::{self, Color32};

/// 拖曳放開、按 Enter 或離開欄位時才算確認（拖曳中只改草稿）。
fn confirmed(r: &egui::Response) -> bool {
    r.drag_stopped() || r.lost_focus() || (r.changed() && !r.dragged() && !r.has_focus())
}

const WARN: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);

/// 點到線段的距離（箭頭點選判定）。
fn seg_dist(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() <= 0.0 {
        0.0
    } else {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    };
    p.distance(a + ab * t)
}

/// 向量繞座標軸（0=X、1=Y、2=Z）旋轉 `angle` 弧度，回傳單位向量。
fn rotate_around_axis(v: [f64; 3], axis: usize, angle: f64) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    let out = match axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c],
        1 => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c],
        _ => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]],
    };
    let len = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt();
    if len > 1e-12 {
        [out[0] / len, out[1] / len, out[2] / len]
    } else {
        v
    }
}
