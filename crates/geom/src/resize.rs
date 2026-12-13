//! 智慧縮放的尺寸數學：在物體局部座標（不含縮放）的外框上逐軸改尺寸，
//! 累積成「倍率＋位移」。行為同 V16 `appScale.ts`。

use crate::{BBox, Vec3};

/// 對原外框的累積修改：局部座標 `x' = factor * x + offset`（逐軸）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    base: BBox,
    factor: Vec3,
    offset: Vec3,
}

impl Resize {
    pub fn new(base: BBox) -> Self {
        Self { base, factor: [1.0; 3], offset: [0.0; 3] }
    }

    pub fn base(&self) -> BBox {
        self.base
    }

    pub fn factor(&self) -> Vec3 {
        self.factor
    }

    pub fn offset(&self) -> Vec3 {
        self.offset
    }

    pub fn current(&self) -> BBox {
        let at = |v: &Vec3| [0, 1, 2].map(|a| self.factor[a] * v[a] + self.offset[a]);
        BBox { min: at(&self.base.min), max: at(&self.base.max) }
    }

    pub fn size(&self, axis: usize) -> f64 {
        let b = self.current();
        b.max[axis] - b.min[axis]
    }

    /// 打數字改尺寸：X／Y 以中心為固定點，Z 以底面為固定點。
    pub fn set_size(&mut self, axis: usize, size: f64) -> bool {
        let b = self.current();
        let anchor = if axis == 2 { b.min[2] } else { (b.min[axis] + b.max[axis]) * 0.5 };
        self.scale_about(axis, size, anchor)
    }

    /// 拖拉正向箭頭改尺寸：對面（min 面）固定。
    pub fn drag_size(&mut self, axis: usize, size: f64) -> bool {
        self.drag_size_side(axis, size, true)
    }

    /// 拖拉任一側箭頭改尺寸：拖哪邊動哪邊、對邊固定。
    /// `positive` 是 max 面箭頭（min 面固定），`false` 是 min 面箭頭
    /// （max 面固定，往負向拖尺寸變大、往內拖變小）。
    pub fn drag_size_side(&mut self, axis: usize, size: f64, positive: bool) -> bool {
        let b = self.current();
        let anchor = if positive { b.min[axis] } else { b.max[axis] };
        self.scale_about(axis, size, anchor)
    }

    fn scale_about(&mut self, axis: usize, size: f64, anchor: f64) -> bool {
        let cur = self.size(axis);
        if !(size > 0.0 && size.is_finite() && cur > 1e-9) {
            return false;
        }
        let k = size / cur;
        self.factor[axis] *= k;
        self.offset[axis] = anchor + k * (self.offset[axis] - anchor);
        true
    }

    pub fn is_identity(&self) -> bool {
        self.factor.iter().all(|f| (f - 1.0).abs() < 1e-9) && self.offset.iter().all(|o| o.abs() < 1e-9)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_and_dragged_sizes_keep_their_anchor() {
        let mut r = Resize::new(BBox { min: [-20.0, -10.0, 0.0], max: [20.0, 10.0, 30.0] });
        assert!(r.is_identity());
        assert!(r.set_size(0, 50.0));
        assert_eq!((r.current().min[0], r.current().max[0]), (-25.0, 25.0));
        assert!(r.set_size(2, 60.0));
        assert_eq!((r.current().min[2], r.current().max[2]), (0.0, 60.0));
        // 拖拉：對面固定
        assert!(r.drag_size(1, 30.0));
        assert_eq!((r.current().min[1], r.current().max[1]), (-10.0, 20.0));
        assert_eq!(r.factor(), [1.25, 1.5, 2.0]);
        assert_eq!(r.offset(), [0.0, 5.0, 0.0]);
        // 尺寸改回原值但固定點不同：只剩位移，不是「沒有改變」
        assert!(r.set_size(0, 40.0) && r.set_size(2, 30.0) && r.set_size(1, 20.0));
        assert!(!r.is_identity());
        assert!(!r.set_size(0, 0.0) && !r.set_size(0, f64::NAN));
    }

    #[test]
    fn dragged_negative_side_keeps_positive_face_fixed() {
        // 四邊箭頭的負向兩支：拖左邊動左邊、右邊固定；拖下邊動下邊、上邊固定。
        let mut r = Resize::new(BBox { min: [-20.0, -10.0, 0.0], max: [20.0, 10.0, 30.0] });
        assert!(r.drag_size_side(0, 50.0, false));
        assert_eq!((r.current().min[0], r.current().max[0]), (-30.0, 20.0));
        assert!(r.drag_size_side(1, 30.0, false));
        assert_eq!((r.current().min[1], r.current().max[1]), (-20.0, 10.0));
        // factor 50/40、30/20；offset = anchor + k*(0-anchor)：20-25、10-15。
        assert_eq!(r.factor(), [1.25, 1.5, 1.0]);
        assert_eq!(r.offset(), [-5.0, -5.0, 0.0]);
        // 再拖正向回來：min 面固定，只剩位移。
        assert!(r.drag_size_side(0, 40.0, true));
        assert_eq!((r.current().min[0], r.current().max[0]), (-30.0, 10.0));
        assert!(!r.drag_size_side(0, 0.0, false));
    }
}
