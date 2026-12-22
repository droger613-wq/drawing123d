//! 3D 網格上的相切鏈。

use super::*;

/// 沿著相切（平順延續）的相鄰 B-rep 邊擴展（對齊 V16 `chains.ts`）。
pub fn tangent_edge_chain(mesh: &DisplayMesh, start: u32, tol: f32) -> Vec<u32> {
    let n = mesh.edge_ranges.len();
    if start as usize >= n {
        return Vec::new();
    }
    let at = |idx: usize| -> [f32; 3] { [mesh.edges[idx], mesh.edges[idx + 1], mesh.edges[idx + 2]] };
    let sub3 = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let len3 = |a: [f32; 3]| (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    let nrm3 = |a: [f32; 3]| {
        let l = len3(a);
        if l > 1e-9 { [a[0] / l, a[1] / l, a[2] / l] } else { [0.0, 0.0, 0.0] }
    };
    let dot3 = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

    let ends: Vec<Option<([ [f32; 3]; 2 ], [ [f32; 3]; 2 ])>> = (0..n)
        .map(|i| {
            let r = mesh.edge_ranges[i];
            if r.count < 1 {
                return None;
            }
            let s0 = r.start as usize * 6;
            let s1 = (r.start + r.count - 1) as usize * 6;
            if s1 + 5 >= mesh.edges.len() {
                return None;
            }
            let (a0, a1) = (at(s0), at(s0 + 3));
            let (b0, b1) = (at(s1), at(s1 + 3));
            let mut ta = nrm3(sub3(a1, a0));
            let mut tb = nrm3(sub3(b0, b1));
            if r.count >= 2 && s0 + 11 < mesh.edges.len() && s1 >= 6 {
                let a2 = at(s0 + 9);
                let bm = at(s1 - 6);
                let d2a = nrm3(sub3(a2, a1));
                let d2b = nrm3(sub3(bm, b0));
                ta = nrm3([1.5 * ta[0] - 0.5 * d2a[0], 1.5 * ta[1] - 0.5 * d2a[1], 1.5 * ta[2] - 0.5 * d2a[2]]);
                tb = nrm3([1.5 * tb[0] - 0.5 * d2b[0], 1.5 * tb[1] - 0.5 * d2b[1], 1.5 * tb[2] - 0.5 * d2b[2]]);
            }
            Some(([a0, b1], [ta, tb]))
        })
        .collect();

    let mut out = HashSet::new();
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    out.insert(start);
    ordered.push(start);
    queue.push_back(start);
    let cos_tol = (4.0f32.to_radians()).cos();

    while let Some(e) = queue.pop_front() {
        let Some((ep, et)) = ends[e as usize] else {
            continue;
        };
        for k in 0..2 {
            for j in 0..n {
                let ju = j as u32;
                if out.contains(&ju) {
                    continue;
                }
                let Some((fp, ft)) = ends[j] else {
                    continue;
                };
                for m in 0..2 {
                    if len3(sub3(ep[k], fp[m])) <= tol && dot3(et[k], ft[m]) < -cos_tol {
                        out.insert(ju);
                        ordered.push(ju);
                        queue.push_back(ju);
                    }
                }
            }
        }
    }
    ordered
}

/// 沿著相切（法向連續）的相鄰 B-rep 面擴展（對齊 V16 `chains.ts`）。
pub fn tangent_face_chain(mesh: &DisplayMesh, start: u32, tol: f32) -> Vec<u32> {
    let nf = mesh.faces.len();
    if start as usize >= nf {
        return Vec::new();
    }
    let q = |v: f32| (v / tol).round() as i64;
    let face_verts: Vec<HashMap<(i64, i64, i64), [f32; 3]>> = mesh
        .faces
        .iter()
        .map(|f| {
            let mut m = HashMap::new();
            for t in f.start..(f.start + f.count) {
                for j in 0..3 {
                    let vi = mesh.indices[t as usize * 3 + j] as usize * 3;
                    let key = (q(mesh.positions[vi]), q(mesh.positions[vi + 1]), q(mesh.positions[vi + 2]));
                    m.insert(key, [mesh.normals[vi], mesh.normals[vi + 1], mesh.normals[vi + 2]]);
                }
            }
            m
        })
        .collect();

    let mut out = HashSet::new();
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    out.insert(start);
    ordered.push(start);
    queue.push_back(start);

    while let Some(f) = queue.pop_front() {
        let a = &face_verts[f as usize];
        for g in 0..nf {
            let gu = g as u32;
            if out.contains(&gu) {
                continue;
            }
            let mut shared = 0usize;
            let mut smooth = true;
            for (k, na) in a {
                if let Some(nb) = face_verts[g].get(k) {
                    shared += 1;
                    let d = na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2];
                    if d < 0.998 {
                        smooth = false;
                        break;
                    }
                }
            }
            if shared >= 2 && smooth {
                out.insert(gu);
                ordered.push(gu);
                queue.push_back(gu);
            }
        }
    }
    ordered
}

/// 排序並去重索引起來給特徵使用。
pub fn sorted_unique_u32(mut vals: Vec<u32>) -> Vec<u32> {
    vals.sort_unstable();
    vals.dedup();
    vals
}
