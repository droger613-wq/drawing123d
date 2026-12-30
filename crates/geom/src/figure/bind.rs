//! 替做好的骨架算每個頂點跟著哪些骨頭。
//!
//! 先挑最近的骨頭：骨頭要在表面的裡側才算近，貼著身體的手臂才不會黏到腰上；
//! 再沿著表面抹開，關節才彎得圓。

use super::body::{Body, Role};
use super::{Skin, VERTEX_BONES, VertexBones, Weights, short};
use crate::{Vec3, WeldedMesh};
use glam::{DMat4, DVec3};
use std::collections::HashMap;

const BONES: usize = Role::ALL.len();
type Row = [f32; BONES];
/// 關節兩側抹開多寬、多小的零件（眼睛、鈕扣）整個跟著同一組骨頭：身高的比例。
const BLEND: f64 = 0.03;
const SMALL: f64 = 0.1;

fn binds(body: &Body) -> Vec<(u16, [f32; 12])> {
    let one = |(i, (_, at, _)): (usize, (Role, DVec3, DVec3))| (i as u16, short(DMat4::from_translation(-at)));
    body.segments().into_iter().enumerate().map(one).collect()
}

/// 離每根骨頭多遠；`normal` 是表面朝外的方向，沒有就是零向量。
fn costs(body: &Body, at: DVec3, normal: DVec3) -> [f64; BONES] {
    body.segments().map(|(role, a, b)| {
        let ab = b - a;
        let f = if ab.length_squared() > 1e-9 { ((at - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
        let out = at - (a + ab * f);
        let inside = -out.normalize_or_zero().dot(normal);
        out.length() / role.thickness() * (1.0 + 4.0 * inside.max(0.0))
    })
}

fn nearest(costs: &[f64; BONES]) -> usize {
    (0..BONES).min_by(|a, b| costs[*a].total_cmp(&costs[*b])).unwrap_or(0)
}

/// 硬的零件（不是網格）整個跟著最近的骨頭；`at` 是它的中心。
pub fn bind_whole(body: &Body, at: Vec3) -> Skin {
    bind_to(body, Role::ALL[nearest(&costs(body, at.into(), DVec3::ZERO))])
}

/// 整個跟著指定的骨頭。
pub fn bind_to(body: &Body, role: Role) -> Skin {
    Skin { bones: vec![binds(body)[role as usize]], weights: None }
}

/// 位置相同的頂點算同一個，回傳每個頂點的編號與每個編號的位置。
fn merged(points: &[DVec3]) -> (Vec<usize>, Vec<DVec3>) {
    let mut known: HashMap<[i64; 3], usize> = HashMap::new();
    let mut at = Vec::new();
    let index = points.iter().map(|p| {
        let key = p.to_array().map(|v| (v * 1000.0).round() as i64);
        *known.entry(key).or_insert_with(|| {
            at.push(*p);
            at.len() - 1
        })
    });
    let index = index.collect();
    (index, at)
}

/// 每個點的鄰居與朝外的方向。
struct Surface {
    near: Vec<Vec<usize>>,
    normal: Vec<DVec3>,
    edge: f64,
}

impl Surface {
    fn new(at: &[DVec3], tris: &[[usize; 3]]) -> Self {
        let (mut near, mut normal) = (vec![Vec::new(); at.len()], vec![DVec3::ZERO; at.len()]);
        let (mut long, mut count) = (0.0, 0.0_f64);
        for t in tris {
            let n = (at[t[1]] - at[t[0]]).cross(at[t[2]] - at[t[0]]);
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                normal[a] += n;
                near[a].push(b);
                near[b].push(a);
                long += at[a].distance(at[b]);
                count += 1.0;
            }
        }
        for list in &mut near {
            list.sort_unstable();
            list.dedup();
        }
        normal.iter_mut().for_each(|n| *n = n.normalize_or_zero());
        Self { near, normal, edge: long / count.max(1.0) }
    }

    /// 連在一起的一塊一塊。
    fn pieces(&self) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.near.len()];
        let mut out = Vec::new();
        for start in 0..self.near.len() {
            let mut piece = Vec::new();
            let mut todo = vec![start];
            while let Some(i) = todo.pop() {
                if !std::mem::replace(&mut seen[i], true) {
                    piece.push(i);
                    todo.extend(self.near[i].iter().filter(|n| !seen[**n]));
                }
            }
            if !piece.is_empty() {
                out.push(piece);
            }
        }
        out
    }

    /// 每個點和鄰居平均。
    fn soften(&self, rows: &[Row]) -> Vec<Row> {
        let mix = |i: usize| {
            let near = &self.near[i];
            if near.is_empty() {
                return rows[i];
            }
            let share = 0.5 / near.len() as f32;
            std::array::from_fn(|b| rows[i][b] * 0.5 + near.iter().map(|n| rows[*n][b]).sum::<f32>() * share)
        };
        (0..rows.len()).map(mix).collect()
    }
}

fn strongest(row: &Row) -> VertexBones {
    let mut all: Vec<(u16, f32)> = row.iter().enumerate().map(|(b, w)| (b as u16, *w)).collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    let sum: f32 = all[..VERTEX_BONES].iter().map(|(_, w)| w).sum();
    std::array::from_fn(|k| (all[k].0, all[k].1 / sum))
}

/// 網格的每個頂點跟著哪些骨頭；`place` 把網格座標換到群組座標。
pub fn bind_mesh(body: &Body, mesh: &WeldedMesh, hash: &str, place: DMat4) -> Skin {
    let point = |p: &[f32]| place.transform_point3(DVec3::new(p[0].into(), p[1].into(), p[2].into()));
    let points: Vec<DVec3> = mesh.positions.chunks_exact(3).map(point).collect();
    let (index, at) = merged(&points);
    let flip = place.determinant() < 0.0;
    let tri = |t: &[u32]| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| index[i as usize]);
        if flip { [a, c, b] } else { [a, b, c] }
    };
    let tris: Vec<[usize; 3]> = mesh.indices.chunks_exact(3).map(tri).collect();
    let surface = Surface::new(&at, &tris);
    let first = |(p, n): (&DVec3, &DVec3)| {
        let mut row = [0.0; BONES];
        row[nearest(&costs(body, *p, *n))] = 1.0;
        row
    };
    let mut rows: Vec<Row> = at.iter().zip(&surface.normal).map(first).collect();
    let tall = body.points[Role::ALL.len()][2] - body.points[11][2].min(body.points[14][2]);
    let rounds = (BLEND * tall.abs() / surface.edge.max(1e-6)).powi(2).ceil().clamp(1.0, 60.0) as usize;
    for _ in 0..rounds {
        rows = surface.soften(&rows);
    }
    for piece in surface.pieces() {
        let (lo, hi) = piece.iter().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), i| (lo.min(at[*i]), hi.max(at[*i])));
        if (hi - lo).max_element() < SMALL * tall.abs() {
            let mean: Row = std::array::from_fn(|b| piece.iter().map(|i| rows[*i][b]).sum::<f32>() / piece.len() as f32);
            piece.iter().for_each(|i| rows[*i] = mean);
        }
    }
    let vertices: Vec<VertexBones> = index.iter().map(|i| strongest(&rows[*i])).collect();
    Skin { bones: binds(body), weights: Some(Weights::new(hash.into(), &vertices)) }
}

#[cfg(test)]
#[path = "bind_tests.rs"]
mod tests;
