//! 三角化結果 → 焊接後的網格。

/// 焊接後的三角網格（零件局部座標，mm）。
#[derive(Clone, Debug, Default)]
pub struct MeshData {
    pub verts: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    /// 每條邊剛好被兩個三角形共用（可判斷內外）。
    pub closed: bool,
}

impl MeshData {
    /// 由三角形湯（每三角形 9 個 f32）建立。
    pub fn from_soup(soup: &[f32]) -> Self {
        if soup.len() < 9 {
            return Self::default();
        }
        let w = geom::stl::weld_mesh(soup, 1e-7);
        let verts = w
            .positions
            .chunks_exact(3)
            .map(|p| [p[0] as f64, p[1] as f64, p[2] as f64])
            .collect();
        let tris: Vec<[u32; 3]> = w
            .indices
            .chunks_exact(3)
            .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
            .map(|t| [t[0], t[1], t[2]])
            .collect();
        let flat: Vec<u32> = tris.iter().flatten().copied().collect();
        let closed = !tris.is_empty() && geom::stl::open_edge_count(&flat) == 0;
        Self {
            verts,
            tris,
            closed,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }
}
