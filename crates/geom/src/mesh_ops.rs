//! 網格造型運算（0.38.0）：QEM 簡化、抽殼、倒角、Loop 細分與焊接。
//!
//! 全部自寫實作，只依賴標準函式庫與 [`crate::WeldedMesh`]
//! （僅位置＋索引，沒有 UV／法線可保留，運算後一律重新推導）。
//! 座標單位沿用呼叫端的模型單位（通常是 mm），內部以 f64 計算。
//!
//! 已知限制：
//! - 簡化與細分不保留銳邊／摺痕（crease），尖角會被磨圓；
//!   簡化只特別保護邊界頂點（見 [`decimate_qem`]）。
//! - 倒角以「每個三角形內縮」為基礎，共平面四邊形的對角線
//!   也會出現倒角溝槽。
//! - 抽殼沿平均頂點法線偏移，尖角處的實際垂直壁厚會小於
//!   指定厚度；厚度過大導致內壁翻轉時回錯誤而不是產生壞網格。

mod bevel;
mod decimate;
mod shell;
mod subsurf;
mod weld;

pub use bevel::bevel_mesh;
pub use decimate::decimate_qem;
pub use shell::shell_mesh;
pub use subsurf::subsurf_mesh;
pub use weld::weld;

use crate::WeldedMesh;
use std::collections::BTreeMap;

type V3 = [f64; 3];

fn v_add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn v_sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn v_scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn v_dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn v_cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn v_len(a: V3) -> f64 {
    v_dot(a, a).sqrt()
}

fn v_dist(a: V3, b: V3) -> f64 {
    v_len(v_sub(a, b))
}

/// 解析並清理輸入網格：檢查長度／索引範圍／有限值，
/// 丟棄重複索引的退化面，並壓縮未被任何面引用的頂點
/// （保留原始順序）。
struct Parsed {
    pos: Vec<V3>,
    faces: Vec<[u32; 3]>,
}

fn parse(mesh: &WeldedMesh) -> Result<Parsed, String> {
    if mesh.positions.len() % 3 != 0 {
        return Err("網格位置資料長度不是 3 的倍數".into());
    }
    if mesh.indices.len() % 3 != 0 {
        return Err("網格索引資料長度不是 3 的倍數".into());
    }
    let mut pos: Vec<V3> = Vec::with_capacity(mesh.positions.len() / 3);
    for c in mesh.positions.chunks_exact(3) {
        let p = [c[0] as f64, c[1] as f64, c[2] as f64];
        if !p.iter().all(|v| v.is_finite()) {
            return Err("網格含有非有限座標".into());
        }
        pos.push(p);
    }
    let mut faces: Vec<[u32; 3]> = Vec::with_capacity(mesh.indices.len() / 3);
    for c in mesh.indices.chunks_exact(3) {
        let f = [c[0], c[1], c[2]];
        if f.iter().any(|&i| i as usize >= pos.len()) {
            return Err("網格索引超出頂點範圍".into());
        }
        if f[0] == f[1] || f[1] == f[2] || f[2] == f[0] {
            continue;
        }
        faces.push(f);
    }
    if faces.is_empty() {
        return Err("網格沒有有效的三角形面".into());
    }
    let mut remap: Vec<Option<u32>> = vec![None; pos.len()];
    let mut used: Vec<bool> = vec![false; pos.len()];
    for f in &faces {
        for &i in f {
            used[i as usize] = true;
        }
    }
    let mut new_pos: Vec<V3> = Vec::new();
    for (i, p) in pos.iter().enumerate() {
        if used[i] {
            remap[i] = Some(new_pos.len() as u32);
            new_pos.push(*p);
        }
    }
    let faces = faces
        .iter()
        .map(|f| {
            [
                remap[f[0] as usize].unwrap(),
                remap[f[1] as usize].unwrap(),
                remap[f[2] as usize].unwrap(),
            ]
        })
        .collect();
    Ok(Parsed {
        pos: new_pos,
        faces,
    })
}

/// 由 f64 位置與面組裝輸出網格（丟退化面、壓縮未引用頂點）。
fn build(pos: &[V3], faces: &[[u32; 3]]) -> Result<WeldedMesh, String> {
    let faces: Vec<[u32; 3]> = faces
        .iter()
        .copied()
        .filter(|f| f[0] != f[1] && f[1] != f[2] && f[2] != f[0])
        .collect();
    if faces.is_empty() {
        return Ok(WeldedMesh {
            positions: Vec::new(),
            indices: Vec::new(),
        });
    }
    let mut used: Vec<bool> = vec![false; pos.len()];
    for f in &faces {
        for &i in f {
            if i as usize >= pos.len() {
                return Err("內部錯誤：面索引超出頂點範圍".into());
            }
            used[i as usize] = true;
        }
    }
    let mut remap: Vec<Option<u32>> = vec![None; pos.len()];
    let mut positions: Vec<f32> = Vec::new();
    for (i, p) in pos.iter().enumerate() {
        if used[i] {
            let id = u32::try_from(positions.len() / 3)
                .map_err(|_| "網格頂點數超過 u32 索引上限".to_string())?;
            remap[i] = Some(id);
            for &v in p {
                let v32 = v as f32;
                if !v32.is_finite() && v != 0.0 {
                    return Err("座標超出 f32 可表示範圍".into());
                }
                positions.push(v32);
            }
        }
    }
    let mut indices: Vec<u32> = Vec::with_capacity(faces.len() * 3);
    for f in &faces {
        for &i in f {
            indices.push(remap[i as usize].unwrap());
        }
    }
    Ok(WeldedMesh { positions, indices })
}

fn bbox(pos: &[V3]) -> (V3, V3) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in pos {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    (min, max)
}

fn bbox_diag(pos: &[V3]) -> f64 {
    if pos.is_empty() {
        return 0.0;
    }
    let (min, max) = bbox(pos);
    v_dist(min, max)
}

fn face_cross(pos: &[V3], f: [u32; 3]) -> V3 {
    let a = pos[f[0] as usize];
    let b = pos[f[1] as usize];
    let c = pos[f[2] as usize];
    v_cross(v_sub(b, a), v_sub(c, a))
}

fn sorted_edge(a: u32, b: u32) -> (u32, u32) {
    if a < b { (a, b) } else { (b, a) }
}

/// 無向邊 -> 使用它的面清單（面索引、該面中的有向邊起訖）。
type EdgeUses = BTreeMap<(u32, u32), Vec<(usize, u32, u32)>>;

fn edge_uses(faces: &[[u32; 3]]) -> EdgeUses {
    let mut map: EdgeUses = BTreeMap::new();
    for (fi, f) in faces.iter().enumerate() {
        for k in 0..3 {
            let a = f[k];
            let b = f[(k + 1) % 3];
            map.entry(sorted_edge(a, b)).or_default().push((fi, a, b));
        }
    }
    map
}

#[cfg(test)]
mod tests;
