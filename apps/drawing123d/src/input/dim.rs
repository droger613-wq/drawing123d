//! 草圖繪製中尺寸輸入的幾何：標籤、即時尺寸、依輸入值算放置點。

//! 純幾何、不碰 App：浮動尺寸欄（overlays）與快速鍵共用同一套換算，
//! 也因此能直接單元測試，不必起整個介面。
use crate::sketch_ctrl::SketchTool;

// ---------- 草圖尺寸輸入的幾何 ----------

/// 尺寸欄的標籤 key 與單位：標籤在畫面上顯示時才翻譯，單位（mm、°）不翻譯。
pub(super) fn dim_labels(tool: SketchTool, step: usize) -> &'static [(&'static str, &'static str)] {
    match (tool, step) {
        (SketchTool::Rect, 1) => &[
            ("panel.sketch.dim_width", "mm"),
            ("panel.sketch.dim_height", "mm"),
        ],
        (SketchTool::Circle, 1) | (SketchTool::Polygon, 1) | (SketchTool::ArcCenter, 1) => {
            &[("panel.sketch.dim_radius", "mm")]
        }
        (SketchTool::Ellipse, 1) => &[
            ("panel.sketch.dim_major_radius", "mm"),
            ("panel.sketch.dim_angle", "°"),
        ],
        (SketchTool::Ellipse, 2) => &[("panel.sketch.dim_minor_radius", "mm")],
        (SketchTool::ArcCenter, 2) => &[("panel.sketch.dim_angle", "°")],
        (SketchTool::Polyline, n) if n >= 1 => &[
            ("panel.sketch.dim_length", "mm"),
            ("panel.sketch.dim_angle", "°"),
        ],
        _ => &[],
    }
}

fn polar(c: [f64; 2], r: f64, a: f64) -> [f64; 2] {
    [c[0] + r * a.cos(), c[1] + r * a.sin()]
}

pub(super) fn length(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn angle(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[1] - a[1]).atan2(b[0] - a[0])
}

/// 橢圓第三點相對主軸的垂直距離（帶正負號）。
fn minor_offset(pts: &[[f64; 2]], cur: [f64; 2]) -> f64 {
    let rot = angle(pts[0], pts[1]);
    -(cur[0] - pts[0][0]) * rot.sin() + (cur[1] - pts[0][1]) * rot.cos()
}

/// 目前滑鼠位置對應的尺寸值。
pub(super) fn live_dims(tool: SketchTool, pts: &[[f64; 2]], cur: [f64; 2]) -> [f64; 2] {
    let first = pts[0];
    let last = pts[pts.len() - 1];
    match (tool, pts.len()) {
        (SketchTool::Rect, _) => [(cur[0] - first[0]).abs(), (cur[1] - first[1]).abs()],
        (SketchTool::Ellipse, 2) => [minor_offset(pts, cur).abs(), 0.0],
        (SketchTool::ArcCenter, 2) => [
            (angle(first, cur) - angle(first, last))
                .to_degrees()
                .rem_euclid(360.0),
            0.0,
        ],
        (SketchTool::Polyline, _) => [length(last, cur), angle(last, cur).to_degrees()],
        _ => [length(first, cur), angle(first, cur).to_degrees()],
    }
}

// 未輸入的維度沿用滑鼠位置、方向符號沿用滑鼠所在象限：
// 使用者只打一個數字時，圖形仍跟著滑鼠走，不會跳到預設方向。
/// 依輸入值（未輸入的沿用滑鼠位置）算出下一個放置點。
pub(super) fn typed_point(tool: SketchTool, pts: &[[f64; 2]], cur: [f64; 2], v: [Option<f64>; 2]) -> [f64; 2] {
    let first = pts[0];
    let last = pts[pts.len() - 1];
    let live = live_dims(tool, pts, cur);
    let size = |i: usize| v[i].filter(|x| *x > 0.0).unwrap_or(live[i]);
    let sign = |x: f64| if x < 0.0 { -1.0 } else { 1.0 };
    let heading = |from: [f64; 2]| {
        v[1].map(f64::to_radians)
            .unwrap_or_else(|| angle(from, cur))
    };
    match (tool, pts.len()) {
        (SketchTool::Rect, _) => [
            first[0] + sign(cur[0] - first[0]) * size(0),
            first[1] + sign(cur[1] - first[1]) * size(1),
        ],
        (SketchTool::Ellipse, 1) => polar(first, size(0), heading(first)),
        (SketchTool::Ellipse, _) => {
            let rot = angle(first, pts[1]);
            polar(
                first,
                size(0),
                rot + sign(minor_offset(pts, cur)) * std::f64::consts::FRAC_PI_2,
            )
        }
        (SketchTool::ArcCenter, 2) => {
            let deg = v[0].filter(|x| *x > 0.0).unwrap_or(live[0]);
            polar(
                first,
                length(first, last),
                angle(first, last) + deg.to_radians(),
            )
        }
        (SketchTool::Polyline, _) => polar(last, size(0), heading(last)),
        _ => polar(first, size(0), angle(first, cur)),
    }
}
