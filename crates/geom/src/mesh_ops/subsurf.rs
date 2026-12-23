//! Loop 細分。

use super::{V3, build, edge_uses, parse, sorted_edge, v_add, v_scale};
use crate::WeldedMesh;
use std::collections::{BTreeMap, BTreeSet};

/// Loop 細分 `levels` 層（1..=3），每層面數變 4 倍。
///
/// - 邊點：內部邊用 3/8·(a+b) + 1/8·(對頂點和)，
///   邊界邊（或非流形邊）取中點。
/// - 舊頂點：內部用 Loop β 權重（Warren 公式）；
///   邊界頂點（恰兩條邊界邊）用 3/4·v + 1/8·(兩邊界鄰居和)；
///   邊界鄰居數異常（尖角／非流形）時保持原位。
/// - 不保留銳邊：立方體細分後會縮小並磨圓。
/// - 結果面數上限 2000 萬，超過回錯誤避免記憶體爆炸。
pub fn subsurf_mesh(mesh: &WeldedMesh, levels: u32) -> Result<WeldedMesh, String> {
    if !(1..=3).contains(&levels) {
        return Err("細分層數必須介於 1 到 3".into());
    }
    let parsed = parse(mesh)?;
    let factor = 4usize.pow(levels);
    if parsed
        .faces
        .len()
        .checked_mul(factor)
        .is_none_or(|n| n > 20_000_000)
    {
        return Err("細分後面數過多（上限 2000 萬面）".into());
    }
    let mut pos = parsed.pos;
    let mut faces = parsed.faces;
    for _ in 0..levels {
        let (p, f) = subdivide_once(&pos, &faces);
        pos = p;
        faces = f;
    }
    build(&pos, &faces)
}

fn subdivide_once(pos: &[V3], faces: &[[u32; 3]]) -> (Vec<V3>, Vec<[u32; 3]>) {
    let uses = edge_uses(faces);
    let mut new_pos: Vec<V3> = pos.to_vec();
    let mut edge_point: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    // 邊點（以原位置計算，舊頂點更新在後）。
    for ((a, b), list) in &uses {
        let pa = pos[*a as usize];
        let pb = pos[*b as usize];
        let point = if list.len() == 2 {
            let opposite = |face: usize| -> V3 {
                let f = faces[face];
                let v = f.iter().copied().find(|&i| i != *a && i != *b).unwrap();
                pos[v as usize]
            };
            let c = opposite(list[0].0);
            let d = opposite(list[1].0);
            v_add(
                v_scale(v_add(pa, pb), 3.0 / 8.0),
                v_scale(v_add(c, d), 1.0 / 8.0),
            )
        } else {
            v_scale(v_add(pa, pb), 0.5)
        };
        edge_point.insert((*a, *b), new_pos.len() as u32);
        new_pos.push(point);
    }
    // 鄰居與邊界鄰居。
    let mut neighbors: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); pos.len()];
    let mut boundary_neighbors: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); pos.len()];
    for ((a, b), list) in &uses {
        neighbors[*a as usize].insert(*b);
        neighbors[*b as usize].insert(*a);
        if list.len() == 1 {
            boundary_neighbors[*a as usize].insert(*b);
            boundary_neighbors[*b as usize].insert(*a);
        }
    }
    for v in 0..pos.len() {
        let bn = &boundary_neighbors[v];
        new_pos[v] = if bn.len() == 2 {
            let sum = bn
                .iter()
                .fold([0.0; 3], |acc, &n| v_add(acc, pos[n as usize]));
            v_add(v_scale(pos[v], 3.0 / 4.0), v_scale(sum, 1.0 / 8.0))
        } else if !bn.is_empty() {
            pos[v] // 尖角／非流形邊界點保持原位
        } else {
            let n = neighbors[v].len();
            if n == 0 {
                pos[v]
            } else {
                let nf = n as f64;
                let inner = 3.0 / 8.0 + 0.25 * (2.0 * std::f64::consts::PI / nf).cos();
                let beta = (5.0 / 8.0 - inner * inner) / nf;
                let sum = neighbors[v]
                    .iter()
                    .fold([0.0; 3], |acc, &nb| v_add(acc, pos[nb as usize]));
                v_add(v_scale(pos[v], 1.0 - nf * beta), v_scale(sum, beta))
            }
        };
    }
    let mut new_faces: Vec<[u32; 3]> = Vec::with_capacity(faces.len() * 4);
    for f in faces {
        let (a, b, c) = (f[0], f[1], f[2]);
        let ab = edge_point[&sorted_edge(a, b)];
        let bc = edge_point[&sorted_edge(b, c)];
        let ca = edge_point[&sorted_edge(c, a)];
        new_faces.push([a, ab, ca]);
        new_faces.push([ab, b, bc]);
        new_faces.push([ca, bc, c]);
        new_faces.push([ab, bc, ca]);
    }
    (new_pos, new_faces)
}
