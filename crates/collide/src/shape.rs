//! 碰撞形狀：由焊接網格依策略建立 Parry 形狀，縮放在建立時套入頂點。

use crate::mesh::MeshData;
use parry3d_f64::math::{Pose, Vector as V};
use parry3d_f64::shape::{SharedShape, TriMesh, TriMeshFlags};
use serde::{Deserialize, Serialize};

/// 碰撞形狀策略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeMode {
    /// 三角網格（預設）：照三角化外形，孔、槽與薄壁不會被填滿。
    /// 封閉網格另以頂點內外測試判斷起始重疊與完全包覆。
    #[default]
    Mesh,
    /// 單一凸包：最快，但會填滿孔與槽，可能誤報。
    Hull,
    /// 多個凸形組合（體素分解）：可表示部分凹形，細小間隙仍可能被填滿。
    Convex,
}

impl ShapeMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "mesh" => Some(Self::Mesh),
            "hull" => Some(Self::Hull),
            "convex" => Some(Self::Convex),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Mesh => "mesh",
            Self::Hull => "hull",
            Self::Convex => "convex",
        }
    }
}

/// 建立好的碰撞形狀（已套用縮放，原點為零件局部原點）。
pub struct BodyShape {
    pub shape: SharedShape,
    pub mode: ShapeMode,
    pub closed: bool,
    /// 局部外框的 8 個角點（細分誤差與掃過範圍用）。
    pub corners: [V; 8],
    /// 內外測試的取樣頂點（局部座標）。
    pub samples: Vec<V>,
    pub triangles: usize,
}

impl BodyShape {
    /// 世界座標點 `p` 在形狀內部的深度（mm）；外部或無法判斷時為 `None`。
    pub fn depth_inside(&self, pose: &Pose, p: V) -> Option<f64> {
        if self.mode == ShapeMode::Mesh && !self.closed {
            return None;
        }
        let proj = self.shape.project_point(pose, p, true);
        if !proj.is_inside {
            return None;
        }
        // 實心投影在內部時回傳原點；改用表面投影求深度
        let surf = self.shape.project_point(pose, p, false);
        Some((surf.point - p).length())
    }
}

/// 依策略建立形狀；`scale` 為零件局部軸的縮放（可為負，表示鏡射）。
pub fn build(mesh: &MeshData, scale: [f64; 3], mode: ShapeMode) -> Result<BodyShape, String> {
    if mesh.is_empty() {
        return Err("空白網格".into());
    }
    let verts: Vec<V> = mesh
        .verts
        .iter()
        .map(|p| V::new(p[0] * scale[0], p[1] * scale[1], p[2] * scale[2]))
        .collect();
    let mirrored = scale[0] * scale[1] * scale[2] < 0.0;
    let idx: Vec<[u32; 3]> = mesh
        .tris
        .iter()
        .map(|t| if mirrored { [t[0], t[2], t[1]] } else { *t })
        .collect();
    let triangles = idx.len();
    let shape = match mode {
        ShapeMode::Mesh => {
            let flags = if mesh.closed {
                TriMeshFlags::ORIENTED
            } else {
                TriMeshFlags::empty()
            };
            let tm = TriMesh::with_flags(verts.clone(), idx.clone(), flags)
                .map_err(|e| format!("三角網格建立失敗：{e:?}"))?;
            SharedShape::new(tm)
        }
        ShapeMode::Hull => {
            SharedShape::convex_hull(&verts).ok_or_else(|| "凸包建立失敗".to_owned())?
        }
        ShapeMode::Convex => SharedShape::convex_decomposition(&verts, &idx),
    };
    let aabb = shape.compute_local_aabb();
    let corners = aabb.vertices();
    let samples = surface_samples(&verts, &idx, &aabb);
    Ok(BodyShape {
        shape,
        mode,
        closed: mesh.closed,
        corners,
        samples,
        triangles,
    })
}

/// 起始重疊判斷用的表面取樣點：頂點加上每個三角形依大小細分的格點。
/// 只用頂點時，邊對齊的方塊重疊或十字交叉都找不到深入的點。
fn surface_samples(verts: &[V], idx: &[[u32; 3]], aabb: &parry3d_f64::bounding_volume::Aabb) -> Vec<V> {
    const CAP: usize = 20_000;
    let diag = (aabb.maxs - aabb.mins).length().max(1e-9);
    let mut spacing = diag / 32.0;
    loop {
        let mut n = verts.len();
        for t in idx {
            let k = tri_divs(verts, t, spacing);
            n += (k + 1) * (k + 2) / 2;
        }
        if n <= CAP || spacing > diag {
            break;
        }
        spacing *= 1.5;
    }
    let mut out: Vec<V> = verts.to_vec();
    for t in idx {
        let k = tri_divs(verts, t, spacing);
        let [a, b, c] = t.map(|i| verts[i as usize]);
        for i in 0..=k {
            for j in 0..=(k - i) {
                let (u, v) = (i as f64 / k as f64, j as f64 / k as f64);
                out.push(a + (b - a) * u + (c - a) * v);
            }
        }
    }
    if out.len() > CAP {
        let step = out.len().div_ceil(CAP);
        out = out.into_iter().step_by(step).collect();
    }
    out
}

fn tri_divs(verts: &[V], t: &[u32; 3], spacing: f64) -> usize {
    let [a, b, c] = t.map(|i| verts[i as usize]);
    let l = (b - a).length().max((c - b).length()).max((a - c).length());
    ((l / spacing).ceil() as usize).clamp(1, 64)
}
