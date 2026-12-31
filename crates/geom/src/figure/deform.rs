//! 把畫面上的網格彎成某個姿勢。

use super::{Skin, VertexBones, Weights};
use crate::{BBox, DisplayMesh, WeldedMesh};
use glam::{DMat3, DMat4, DVec3};
use std::collections::HashMap;

/// 畫面網格的每個點跟著哪些骨頭；同一個網格只要算一次。
pub struct Worn {
    skin: Skin,
    /// 網格座標換到人物座標。
    place: DMat4,
    /// `None` 是整個跟著第一根骨頭。
    points: Option<Vec<VertexBones>>,
    edges: Vec<VertexBones>,
}

/// 整個跟著第一根骨頭。
pub(crate) const WHOLE: VertexBones = [(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];

fn bits(p: &[f32]) -> [u32; 3] {
    // 加 0 讓 -0 和 0 相同
    [p[0], p[1], p[2]].map(|v| (v + 0.0).to_bits())
}

/// 從頂點的位置查它跟著哪些骨頭。
#[derive(Clone, Debug)]
pub struct VertexMap(HashMap<[u32; 3], VertexBones>);

impl VertexMap {
    /// `mesh` 和 `hash` 是比重對應的網格；對不上時是 `None`。
    pub fn new(skin: &Skin, mesh: &WeldedMesh, hash: &str) -> Option<Self> {
        let read = |w: &Weights| w.vertices().ok().filter(|v| w.mesh == hash && v.len() * 3 == mesh.positions.len());
        let all = skin.weights.as_ref().and_then(read)?;
        Some(Self(mesh.positions.chunks_exact(3).map(bits).zip(all).collect()))
    }

    /// 查不到的點跟著第一根骨頭。
    pub fn at(&self, p: &[f32]) -> VertexBones {
        self.0.get(&bits(p)).copied().unwrap_or(WHOLE)
    }
}

impl Worn {
    /// `source` 是比重對應的網格與它的 hash；對不上時整個跟著第一根骨頭。
    pub fn new(skin: &Skin, place: DMat4, shown: &DisplayMesh, source: Option<(&WeldedMesh, &str)>) -> Self {
        let mut out = Self { skin: skin.clone(), place, points: None, edges: Vec::new() };
        let Some(known) = source.and_then(|(mesh, hash)| VertexMap::new(skin, mesh, hash)) else { return out };
        let find = |p: &[f32]| known.at(p);
        out.points = Some(shown.positions.chunks_exact(3).map(find).collect());
        out.edges = shown.edges.chunks_exact(3).map(find).collect();
        out
    }

    /// 彎好的網格，座標和原來的網格相同；`placed` 來自 [`super::Rig::placed`]。
    pub fn bend(&self, shown: &DisplayMesh, placed: &[DMat4]) -> DisplayMesh {
        let back = self.place.inverse();
        let carry: Vec<DMat4> = self.skin.carry(placed).into_iter().map(|m| back * m * self.place).collect();
        let Some(points) = &self.points else {
            return shown.transformed(&carry.first().copied().unwrap_or(DMat4::IDENTITY).to_cols_array());
        };
        let mixed: Vec<DMat4> = points.iter().map(|v| mix(&carry, v)).collect();
        let at = |m: &DMat4, p: &[f32]| m.transform_point3(vec(p)).to_array().map(|v| v as f32);
        let positions: Vec<f32> = mixed.iter().zip(shown.positions.chunks_exact(3)).flat_map(|(m, p)| at(m, p)).collect();
        let turn = |(m, n): (&DMat4, &[f32])| {
            let n = DMat3::from_mat4(*m).inverse().transpose() * vec(n);
            n.normalize_or_zero().to_array().map(|v| v as f32)
        };
        let edges = self.edges.iter().zip(shown.edges.chunks_exact(3)).flat_map(|(v, p)| at(&mix(&carry, v), p)).collect();
        DisplayMesh {
            normals: mixed.iter().zip(shown.normals.chunks_exact(3)).flat_map(turn).collect(),
            bbox: bounds(&positions),
            positions,
            edges,
            ..shown.clone()
        }
    }
}

fn vec(p: &[f32]) -> DVec3 {
    DVec3::new(p[0].into(), p[1].into(), p[2].into())
}

fn mix(carry: &[DMat4], to: &VertexBones) -> DMat4 {
    let one = |(b, w): &(u16, f32)| carry.get(usize::from(*b)).copied().unwrap_or(DMat4::IDENTITY) * f64::from(*w);
    to.iter().filter(|(_, w)| *w > 0.0).map(one).fold(DMat4::ZERO, |a, b| a + b)
}

fn bounds(points: &[f32]) -> BBox {
    let grow = |(lo, hi): (DVec3, DVec3), p: &[f32]| (lo.min(vec(p)), hi.max(vec(p)));
    let (lo, hi) = points.chunks_exact(3).fold((DVec3::INFINITY, DVec3::NEG_INFINITY), grow);
    if points.is_empty() { BBox::default() } else { BBox { min: lo.to_array(), max: hi.to_array() } }
}

#[cfg(test)]
#[path = "deform_tests.rs"]
mod tests;
