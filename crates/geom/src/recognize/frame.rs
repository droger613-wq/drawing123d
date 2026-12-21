//! 右手剛體座標系：偵測在局部座標進行，再轉回原網格座標。

use super::math::{dot3, sub3};
use crate::Vec3;

/// 右手剛體座標系：局部 → 原網格座標。
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub origin: Vec3,
    pub x: Vec3,
    pub y: Vec3,
    pub z: Vec3,
}

impl Frame {
    pub fn to_local(&self, p: Vec3) -> Vec3 {
        let d = sub3(p, self.origin);
        [dot3(d, self.x), dot3(d, self.y), dot3(d, self.z)]
    }

    /// column-major 4x4（把局部建構的實體轉回原網格座標）。
    pub fn to_world_matrix(&self) -> [f64; 16] {
        let (x, y, z, o) = (self.x, self.y, self.z, self.origin);
        [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, o[0], o[1], o[2], 1.0]
    }
}
