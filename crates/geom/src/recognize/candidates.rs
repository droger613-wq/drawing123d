//! 曲面候選分塊：排除已確認的平面三角形，將剩餘曲面依共用邊平滑相接分群，供曲面分區使用。

use super::{basis_from_z, dot3, len3, sub3, Tri};
use crate::{Vec3, WeldedMesh};
use std::collections::{HashMap, HashSet};

const COS_PLANE: f64 = 0.99990;
const COS_SMOOTH: f64 = 0.81915; // cos(35°)

struct Group {
    tris: Vec<usize>,
    n: Vec3,
    o: Vec3,
    confirmed: bool,
}

/// 回傳每個三角形所屬的曲面候選分塊編號（-1＝平面，0 以上＝候選分塊編號）。
pub fn curved_candidates(mesh: &WeldedMesh) -> Vec<i32> {
    let nt = mesh.indices.len() / 3;
    let Some(m) = Tri::new(mesh) else {
        return vec![-1; nt];
    };
    if m.tris.len() < 4 {
        return vec![-1; nt];
    }

    let cos_cand = 25.0_f64.to_radians().cos();
    let tol_plane = (5e-4 * m.diag).max(2e-3);
    let nv = m.pos.len() as u64;

    let mut normals = vec![[0.0; 3]; nt];
    let mut areas = vec![0.0_f64; nt];
    let mut he: HashMap<u64, usize> = HashMap::with_capacity(nt * 3);
    for (t, tri) in m.tris.iter().enumerate() {
        if let Some((n, a)) = m.normal(tri) {
            normals[t] = n;
            areas[t] = a;
        }
        for k in 0..3 {
            let a = tri[k] as u64;
            let b = tri[(k + 1) % 3] as u64;
            he.insert(a * nv + b, t * 3 + k);
        }
    }

    let mut twin: Vec<Option<usize>> = vec![None; nt * 3];
    for (t, tri) in m.tris.iter().enumerate() {
        for k in 0..3 {
            let a = tri[k] as u64;
            let b = tri[(k + 1) % 3] as u64;
            twin[t * 3 + k] = he.get(&(b * nv + a)).copied();
        }
    }

    // 1. 共面群組（面積由大到小作為種子）
    let mut order: Vec<usize> = (0..nt).collect();
    order.sort_by(|&x, &y| areas[y].total_cmp(&areas[x]));

    let mut groups: Vec<Group> = Vec::new();
    let mut group_of = vec![-1i32; nt];
    for seed in order {
        if group_of[seed] >= 0 {
            continue;
        }
        let g_n = normals[seed];
        let g_o = m.pos[m.tris[seed][0]];
        let gid = groups.len() as i32;
        let mut tris = Vec::new();
        let mut stack = vec![seed];
        group_of[seed] = gid;
        while let Some(t) = stack.pop() {
            tris.push(t);
            for k in 0..3 {
                let Some(tw) = twin[t * 3 + k] else { continue };
                let t2 = tw / 3;
                if group_of[t2] >= 0 || dot3(normals[t2], g_n) < COS_PLANE {
                    continue;
                }
                let on_plane = m.tris[t2].iter().all(|&v| dot3(sub3(m.pos[v], g_o), g_n).abs() < tol_plane);
                if !on_plane {
                    continue;
                }
                group_of[t2] = gid;
                stack.push(t2);
            }
        }
        groups.push(Group { tris, n: g_n, o: g_o, confirmed: false });
    }

    // 2. 判定平面或曲面候選
    for gi in 0..groups.len() {
        let gid = gi as i32;
        let mut total_len = 0.0_f64;
        let mut smooth_len = 0.0_f64;
        let mut smooth_groups: Vec<i32> = Vec::new();
        let mut bnd_verts: HashSet<usize> = HashSet::new();

        for &t in &groups[gi].tris {
            for k in 0..3 {
                let a = m.tris[t][k];
                let b = m.tris[t][(k + 1) % 3];
                let edge_len = len3(sub3(m.pos[b], m.pos[a]));
                match twin[t * 3 + k] {
                    Some(tw) => {
                        let t2 = tw / 3;
                        let g2 = group_of[t2];
                        if g2 == gid {
                            continue;
                        }
                        total_len += edge_len;
                        if dot3(normals[t], normals[t2]) > COS_SMOOTH {
                            smooth_len += edge_len;
                            if !smooth_groups.contains(&g2) {
                                smooth_groups.push(g2);
                            }
                        }
                    }
                    None => {
                        total_len += edge_len;
                    }
                }
                bnd_verts.insert(a);
                bnd_verts.insert(b);
            }
        }

        if smooth_len <= 0.5 * total_len || smooth_groups.len() < 2 {
            groups[gi].confirmed = true;
            continue;
        }
        if groups[gi].tris.len() <= 2 {
            groups[gi].confirmed = false;
            continue;
        }

        let has_interior = groups[gi].tris.iter().any(|&t| m.tris[t].iter().any(|v| !bnd_verts.contains(v)));
        if has_interior {
            groups[gi].confirmed = true;
            continue;
        }

        let (u, v, _) = basis_from_z(groups[gi].n);
        let g_o = groups[gi].o;
        let (mut u0, mut u1, mut v0, mut v1, mut area) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, 0.0_f64);
        for &t in &groups[gi].tris {
            area += areas[t];
            for &idx in &m.tris[t] {
                let d = sub3(m.pos[idx], g_o);
                let du = dot3(d, u);
                let dv = dot3(d, v);
                u0 = u0.min(du);
                u1 = u1.max(du);
                v0 = v0.min(dv);
                v1 = v1.max(dv);
            }
        }
        let max_span = (u1 - u0).max(v1 - v0);
        let strip_w = (2.0 * area) / smooth_len.max(1e-9);
        groups[gi].confirmed = strip_w > 0.25 * max_span;
    }

    // 3. 候選三角形沿共用邊分塊（夾角 < 25° 才併在一起）
    let mut comp = vec![-1i32; nt];
    let mut next_id = 0i32;
    for seed in 0..nt {
        if groups[group_of[seed] as usize].confirmed || comp[seed] >= 0 {
            continue;
        }
        let cid = next_id;
        next_id += 1;
        comp[seed] = cid;
        let mut stack = vec![seed];
        while let Some(t) = stack.pop() {
            for k in 0..3 {
                let Some(tw) = twin[t * 3 + k] else { continue };
                let t2 = tw / 3;
                if groups[group_of[t2] as usize].confirmed || comp[t2] >= 0 {
                    continue;
                }
                if dot3(normals[t], normals[t2]) > cos_cand {
                    comp[t2] = cid;
                    stack.push(t2);
                }
            }
        }
    }
    comp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stl::weld_mesh;
    use std::f64::consts::TAU;

    #[test]
    fn box_has_no_curved_candidates() {
        let p = [
            [0.0f32, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
            [0.0, 0.0, 10.0],
            [10.0, 0.0, 10.0],
            [10.0, 10.0, 10.0],
            [0.0, 10.0, 10.0],
        ];
        let quads = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        let mut tris = Vec::new();
        for q in quads {
            tris.extend(p[q[0]]);
            tris.extend(p[q[1]]);
            tris.extend(p[q[2]]);
            tris.extend(p[q[0]]);
            tris.extend(p[q[2]]);
            tris.extend(p[q[3]]);
        }
        let mesh = weld_mesh(&tris, 1e-4);
        let c = curved_candidates(&mesh);
        assert_eq!(c.len(), 12);
        assert!(c.iter().all(|&v| v == -1));
    }

    #[test]
    fn cylinder_64_side_is_one_candidate_and_caps_are_planar() {
        const N: usize = 64;
        let r = 10.0_f64;
        let h = 20.0_f64;
        let pt = |i: usize, z: f64| {
            let a = (i % N) as f64 * TAU / N as f64;
            [(r * a.cos()) as f32, (r * a.sin()) as f32, z as f32]
        };
        let mut tris = Vec::new();
        let mut is_side = Vec::new();
        // 下蓋（前 N 個三角形）
        for i in 0..N {
            tris.extend([0.0f32, 0.0, 0.0]);
            tris.extend(pt(i + 1, 0.0));
            tris.extend(pt(i, 0.0));
            is_side.push(false);
        }
        // 側面（2N 個三角形）
        for i in 0..N {
            let (b0, b1, t0, t1) = (pt(i, 0.0), pt(i + 1, 0.0), pt(i, h), pt(i + 1, h));
            tris.extend(b0);
            tris.extend(b1);
            tris.extend(t1);
            is_side.push(true);
            tris.extend(b0);
            tris.extend(t1);
            tris.extend(t0);
            is_side.push(true);
        }
        // 上蓋（最後 N 個三角形）
        for i in 0..N {
            tris.extend([0.0f32, 0.0, h as f32]);
            tris.extend(pt(i, h));
            tris.extend(pt(i + 1, h));
            is_side.push(false);
        }

        let mesh = weld_mesh(&tris, 1e-4);
        let c = curved_candidates(&mesh);
        assert_eq!(c.len(), 4 * N);
        let side_id = c[N];
        assert!(side_id >= 0);
        for (idx, &cid) in c.iter().enumerate() {
            if is_side[idx] {
                assert_eq!(cid, side_id, "側面三角形 {idx} 分塊不一致");
            } else {
                assert_eq!(cid, -1, "端蓋三角形 {idx} 不應為曲面候選");
            }
        }
    }
}
