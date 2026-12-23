//! 量化焊接。

use super::v_dist;
use crate::WeldedMesh;
use std::collections::{BTreeMap, HashMap};

/// 量化焊接：把距離在容差內的重複頂點合併成一個。
///
/// 容差取包圍盒對角線的 1e-6（相對容差，避免小模型被誤合併、
/// 大模型合併不到）；以空間雜湊格搜尋鄰近代表點，所以跨格
/// 邊界的近點也能合併。保留首次出現的位置原值。
/// 索引越界或焊接後退化的面會被丟棄；若沒有任何有效面，
/// 回傳去重後的頂點與空索引（保留點雲）。
pub fn weld(positions: &[f32], indices: &[u32]) -> WeldedMesh {
    let verts: Vec<[f32; 3]> = positions
        .chunks_exact(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    // 容差由有限座標的包圍盒決定。
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in &verts {
        if p.iter().all(|v| v.is_finite()) {
            for k in 0..3 {
                min[k] = min[k].min(p[k] as f64);
                max[k] = max[k].max(p[k] as f64);
            }
        }
    }
    let diag = if min[0].is_finite() {
        v_dist(min, max)
    } else {
        0.0
    };
    let tol = if diag > 0.0 { diag * 1e-6 } else { 1e-9 };
    let cell = tol;

    let mut reps: Vec<[f32; 3]> = Vec::new();
    let mut grid: HashMap<(i64, i64, i64), Vec<u32>> = HashMap::new();
    let mut nonfinite: BTreeMap<[u32; 3], u32> = BTreeMap::new();
    let mut remap: Vec<u32> = Vec::with_capacity(verts.len());

    for p in &verts {
        if !p.iter().all(|v| v.is_finite()) {
            // 非有限座標只與位元完全相同者合併。
            let key = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
            let id = *nonfinite.entry(key).or_insert_with(|| {
                reps.push(*p);
                (reps.len() - 1) as u32
            });
            remap.push(id);
            continue;
        }
        let pf = [p[0] as f64, p[1] as f64, p[2] as f64];
        let c = [
            (pf[0] / cell).floor() as i64,
            (pf[1] / cell).floor() as i64,
            (pf[2] / cell).floor() as i64,
        ];
        let mut best: Option<(f64, u32)> = None;
        for dx in -1i64..=1 {
            for dy in -1i64..=1 {
                for dz in -1i64..=1 {
                    let (Some(cx), Some(cy), Some(cz)) = (
                        c[0].checked_add(dx),
                        c[1].checked_add(dy),
                        c[2].checked_add(dz),
                    ) else {
                        continue;
                    };
                    if let Some(ids) = grid.get(&(cx, cy, cz)) {
                        for &id in ids {
                            let q = reps[id as usize];
                            let d2 = (0..3)
                                .map(|k| {
                                    let d = pf[k] - q[k] as f64;
                                    d * d
                                })
                                .sum::<f64>();
                            if d2 <= tol * tol
                                && best.is_none_or(|(bd, bid)| d2 < bd || (d2 == bd && id < bid))
                            {
                                best = Some((d2, id));
                            }
                        }
                    }
                }
            }
        }
        if let Some((_, id)) = best {
            remap.push(id);
        } else {
            let id = reps.len() as u32;
            reps.push(*p);
            grid.entry((c[0], c[1], c[2])).or_default().push(id);
            remap.push(id);
        }
    }

    let mut faces: Vec<[u32; 3]> = Vec::new();
    for c in indices.chunks_exact(3) {
        if c.iter().any(|&i| i as usize >= verts.len()) {
            continue;
        }
        let f = [
            remap[c[0] as usize],
            remap[c[1] as usize],
            remap[c[2] as usize],
        ];
        if f[0] != f[1] && f[1] != f[2] && f[2] != f[0] {
            faces.push(f);
        }
    }
    if faces.is_empty() {
        let positions: Vec<f32> = reps.iter().flat_map(|p| p.iter().copied()).collect();
        return WeldedMesh {
            positions,
            indices: Vec::new(),
        };
    }
    // 壓縮未被面引用的代表點（保留首次出現順序）。
    let mut used: Vec<bool> = vec![false; reps.len()];
    for f in &faces {
        for &i in f {
            used[i as usize] = true;
        }
    }
    let mut compact: Vec<Option<u32>> = vec![None; reps.len()];
    let mut positions: Vec<f32> = Vec::new();
    for (i, p) in reps.iter().enumerate() {
        if used[i] {
            compact[i] = Some((positions.len() / 3) as u32);
            positions.extend_from_slice(p);
        }
    }
    let indices: Vec<u32> = faces
        .iter()
        .flat_map(|f| f.iter().map(|&i| compact[i as usize].unwrap()))
        .collect();
    WeldedMesh { positions, indices }
}
