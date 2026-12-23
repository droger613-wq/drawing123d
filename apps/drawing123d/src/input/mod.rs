//! V16 樣式的操作方式：快速鍵、框選與沿格面拖移、先選工具再點目標、直接打數字、
//! 游標旁提示與 F1 操作說明。行為與文字對齊 V16 `app.ts`、`appSketch.ts`、`chrome.ts`。

//! context 模式（解耦 input 批）：六個子模組只碰 InputState＋
//! InputCore 唯讀快照，跨領域效果走 InputExit 出口由
//! app/input_ui adapter 依原順序執行；input 內不再 impl App，
//! 快捷鍵/拖曳/放置的判斷順序與 Undo 粒度不變。
//! 子模組依輸入種類分工（狀態／快速鍵／點選放置／拖拉／浮動回饋／說明），
//! 尺寸幾何獨立成 `dim` 方便單元測試。對外只重新匯出三個型別，
//! 其餘狀態欄位與 helper 以 `pub(super)` 限制在 input 模組內。
mod context;
mod dim;
mod drag;
mod help;
mod keymap;
mod overlays;
mod placement;
mod revolve_axis;
mod shortcuts;
mod state;

pub(crate) use context::{
    ArrangeKind, FeatureClickStep, FeatureCore, FeaturePickCore, FeatureTag, InputCore, InputCtx,
    InputExit, ShortcutStep, SketchCore, SketchPlaneStep, TextPlaceStep,
};
pub(crate) use keymap::{KeyAction, shortcut_label, with_shortcut};
pub(crate) use state::{Armed, InputState, SketchPlaneChoice};

#[cfg(test)]
mod tests {
    use super::dim::{length, typed_point};
    use super::revolve_axis::axis_in_sketch;
    use crate::sketch_ctrl::SketchTool;
    use glam::{DMat4, DVec3, Vec3};

    fn near(a: [f64; 2], b: [f64; 2]) {
        assert!(length(a, b) < 1e-9, "{a:?} != {b:?}");
    }

    #[test]
    fn axis_converts_to_sketch_local() {
        // 草圖平面平移到 (10, 20, 30)
        let w = DMat4::from_translation(DVec3::new(10.0, 20.0, 30.0));
        let ax =
            axis_in_sketch(w, Vec3::new(10.0, 20.0, 30.0), Vec3::new(10.0, 45.0, 30.0)).unwrap();
        assert_eq!((ax.p, ax.d), ([0.0; 3], [0.0, 25.0, 0.0]));
        assert!(axis_in_sketch(w, Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 9.0)).is_none());
    }

    #[test]
    fn typed_sketch_dimensions() {
        // 矩形：輸入值沿用滑鼠所在象限
        near(
            typed_point(
                SketchTool::Rect,
                &[[0.0, 0.0]],
                [-3.0, 4.0],
                [Some(30.0), Some(20.0)],
            ),
            [-30.0, 20.0],
        );
        near(
            typed_point(
                SketchTool::Rect,
                &[[0.0, 0.0]],
                [3.0, 4.0],
                [Some(30.0), None],
            ),
            [30.0, 4.0],
        );
        near(
            typed_point(
                SketchTool::Circle,
                &[[1.0, 1.0]],
                [4.0, 1.0],
                [Some(10.0), None],
            ),
            [11.0, 1.0],
        );
        near(
            typed_point(
                SketchTool::Polyline,
                &[[0.0, 0.0], [10.0, 0.0]],
                [12.0, 0.0],
                [Some(5.0), Some(90.0)],
            ),
            [10.0, 5.0],
        );
        near(
            typed_point(
                SketchTool::Ellipse,
                &[[0.0, 0.0], [10.0, 0.0]],
                [1.0, -2.0],
                [Some(4.0), None],
            ),
            [0.0, -4.0],
        );
        near(
            typed_point(
                SketchTool::ArcCenter,
                &[[0.0, 0.0], [5.0, 0.0]],
                [1.0, 1.0],
                [Some(90.0), None],
            ),
            [0.0, 5.0],
        );
    }
}
