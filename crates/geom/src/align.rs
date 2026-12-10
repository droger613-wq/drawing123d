//! 多物件對齊（Align）的純數學，行為對齊 V16 `alignMath.ts`。

use crate::{BBox, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignMode {
    Min,
    Center,
    Max,
}

impl AlignMode {
    pub const ALL: [Self; 3] = [Self::Min, Self::Center, Self::Max];

    pub fn coord(self, b: &BBox, axis: usize) -> f64 {
        match self {
            Self::Min => b.min[axis],
            Self::Center => (b.min[axis] + b.max[axis]) * 0.5,
            Self::Max => b.max[axis],
        }
    }
}

/// 某軸（0＝X、1＝Y、2＝Z）上的對齊方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlignHandle {
    pub axis: usize,
    pub mode: AlignMode,
}

impl AlignHandle {
    pub fn all() -> impl Iterator<Item = Self> {
        (0..3).flat_map(|axis| AlignMode::ALL.map(|mode| Self { axis, mode }))
    }

    pub fn label(self) -> &'static str {
        use AlignMode::{Center, Max, Min};
        match (self.axis, self.mode) {
            (0, Min) => "X 軸：靠左對齊",
            (0, Center) => "X 軸：置中對齊",
            (0, Max) => "X 軸：靠右對齊",
            (1, Min) => "Y 軸：靠前對齊",
            (1, Center) => "Y 軸：置中對齊",
            (1, Max) => "Y 軸：靠後對齊",
            (_, Min) => "Z 軸：靠下對齊（底部）",
            (_, Center) => "Z 軸：置中對齊",
            (_, Max) => "Z 軸：靠上對齊（頂部）",
        }
    }
}

pub fn combined_box<'a>(boxes: impl IntoIterator<Item = &'a BBox>) -> Option<BBox> {
    boxes.into_iter().copied().reduce(|mut total, b| {
        for a in 0..3 {
            total.min[a] = total.min[a].min(b.min[a]);
            total.max[a] = total.max[a].max(b.max[a]);
        }
        total
    })
}

/// 每個外框沿指定軸對齊到整體外框所需的世界平移量（順序同輸入）。
pub fn align_deltas(boxes: &[BBox], handle: AlignHandle) -> Vec<Vec3> {
    let Some(total) = combined_box(boxes) else { return Vec::new() };
    let axis = handle.axis.min(2);
    let target = handle.mode.coord(&total, axis);
    boxes
        .iter()
        .map(|b| {
            let d = target - handle.mode.coord(b, axis);
            let mut v = [0.0; 3];
            v[axis] = if d.abs() < 1e-9 { 0.0 } else { d };
            v
        })
        .collect()
}

pub fn is_aligned(boxes: &[BBox], handle: AlignHandle) -> bool {
    boxes.len() < 2 || align_deltas(boxes, handle).iter().all(|d| d.iter().all(|v| v.abs() <= 1e-4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_to_combined_box() {
        let boxes = [
            BBox { min: [0.0, 0.0, 0.0], max: [10.0, 10.0, 10.0] },
            BBox { min: [30.0, 4.0, 0.0], max: [50.0, 8.0, 4.0] },
        ];
        let h = |axis, mode| AlignHandle { axis, mode };
        assert_eq!(align_deltas(&boxes, h(0, AlignMode::Min)), vec![[0.0; 3], [-30.0, 0.0, 0.0]]);
        assert_eq!(align_deltas(&boxes, h(0, AlignMode::Center)), vec![[20.0, 0.0, 0.0], [-15.0, 0.0, 0.0]]);
        assert_eq!(align_deltas(&boxes, h(2, AlignMode::Max)), vec![[0.0; 3], [0.0, 0.0, 6.0]]);
        assert!(is_aligned(&boxes, h(2, AlignMode::Min)));
        assert!(!is_aligned(&boxes, h(1, AlignMode::Center)));
        assert_eq!(AlignHandle::all().count(), 9);
    }
}
