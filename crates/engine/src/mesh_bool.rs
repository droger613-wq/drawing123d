//! 使用純 Rust 的 manifold-rust 進行水密三角網格布林（聯集／差集／交集）與網格修復。
use manifold_rust::manifold::Manifold;
use manifold_rust::types::{BooleanEngine, Error, MeshGL, OpType, WindingRule};

fn det3(m: &[f64; 16]) -> f64 {
    m[0] * (m[5] * m[10] - m[9] * m[6])
        - m[4] * (m[1] * m[10] - m[9] * m[2])
        + m[8] * (m[1] * m[6] - m[5] * m[2])
}

fn build_mesh_gl(positions: &[f32], indices: &[u32], matrix: &[f64; 16]) -> MeshGL {
    let nv = positions.len() / 3;
    let mut vert_properties = Vec::with_capacity(nv * 3);
    for c in positions.chunks_exact(3) {
        let (x, y, z) = (c[0] as f64, c[1] as f64, c[2] as f64);
        vert_properties.push((matrix[0] * x + matrix[4] * y + matrix[8] * z + matrix[12]) as f32);
        vert_properties.push((matrix[1] * x + matrix[5] * y + matrix[9] * z + matrix[13]) as f32);
        vert_properties.push((matrix[2] * x + matrix[6] * y + matrix[10] * z + matrix[14]) as f32);
    }
    let mut tri_verts = indices.to_vec();
    if det3(matrix) < 0.0 {
        for t in tri_verts.chunks_exact_mut(3) {
            t.swap(1, 2);
        }
    }
    MeshGL {
        num_prop: 3,
        vert_properties,
        tri_verts,
        ..Default::default()
    }
}

fn extract_mesh(m: &Manifold) -> Result<(Vec<f32>, Vec<u32>, f64), String> {
    if m.status() != Error::NoError || m.is_empty() {
        return Err(format!("網格運算失敗（{:?}）", m.status()));
    }
    let vol = m.volume();
    if !vol.is_finite() || vol <= 1e-9 {
        return Err("運算結果是空的（物體之間沒有重疊或已被完全減去）".into());
    }
    let gl = m.get_mesh_gl(-1);
    let stride = (gl.num_prop as usize).max(3);
    let positions = if stride == 3 {
        gl.vert_properties
    } else {
        gl.vert_properties.chunks_exact(stride).flat_map(|c| [c[0], c[1], c[2]]).collect()
    };
    if gl.tri_verts.is_empty() {
        return Err("運算結果沒有三角面".into());
    }
    Ok((positions, gl.tri_verts, vol))
}

pub fn manifold_from_mesh(positions: &[f32], indices: &[u32], matrix: &[f64; 16]) -> Result<Manifold, String> {
    let mut gl = build_mesh_gl(positions, indices, matrix);
    let m = Manifold::from_mesh_gl(&gl);
    if m.status() == Error::NoError && !m.is_empty() {
        return Ok(m);
    }
    if gl.merge() {
        let m2 = Manifold::from_mesh_gl(&gl);
        if m2.status() == Error::NoError && !m2.is_empty() {
            return Ok(m2);
        }
    }
    let soup = Manifold::from_mesh_gl_robust(&gl);
    if soup.status() == Error::NoError && !soup.is_empty() {
        let rebuilt = soup.rebuild_solid(WindingRule::Nonzero);
        if rebuilt.status() == Error::NoError && !rebuilt.is_empty() {
            return Ok(rebuilt);
        }
        return Ok(soup);
    }
    Err("輸入網格不是封閉水密體，無法進行快速網格運算（可先檢查破洞或轉成實體）".into())
}

pub fn mesh_boolean(op: u8, groups: &[Vec<Manifold>]) -> Result<(Vec<f32>, Vec<u32>, f64), String> {
    let kind = match op {
        0 => OpType::Add,
        1 => OpType::Subtract,
        2 => OpType::Intersect,
        _ => return Err("未知的布林運算".into()),
    };
    let mut group_acc = Vec::with_capacity(groups.len());
    for g in groups {
        let mut it = g.iter();
        let first = it.next().ok_or("沒有運算元")?.clone();
        let combined = it.fold(first, |acc, s| acc.boolean_with_engine(s, OpType::Add, BooleanEngine::Auto));
        group_acc.push(combined);
    }
    let mut it = group_acc.into_iter();
    let first = it.next().ok_or("沒有運算元")?;
    let res = it.fold(first, |acc, s| acc.boolean_with_engine(&s, kind, BooleanEngine::Auto));
    extract_mesh(&res)
}

pub fn mesh_repair(positions: &[f32], indices: &[u32]) -> Result<(Vec<f32>, Vec<u32>, f64), String> {
    const ID: [f64; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let mut gl = build_mesh_gl(positions, indices, &ID);
    let m = Manifold::from_mesh_gl(&gl);
    if m.status() == Error::NoError && !m.is_empty() {
        let oriented = m.repair_orientation();
        if oriented.status() == Error::NoError && !oriented.is_empty() {
            return extract_mesh(&oriented);
        }
    }
    gl.merge();
    let m2 = Manifold::from_mesh_gl(&gl);
    if m2.status() == Error::NoError && !m2.is_empty() {
        let oriented = m2.repair_orientation();
        if oriented.status() == Error::NoError && !oriented.is_empty() {
            return extract_mesh(&oriented);
        }
    }
    let soup = Manifold::from_mesh_gl_robust(&gl);
    if soup.status() == Error::NoError && !soup.is_empty() {
        let r1 = soup.rebuild_solid(WindingRule::Nonzero);
        if r1.status() == Error::NoError && !r1.is_empty() {
            return extract_mesh(&r1);
        }
        let r2 = soup.rebuild_solid(WindingRule::Positive);
        if r2.status() == Error::NoError && !r2.is_empty() {
            return extract_mesh(&r2);
        }
    }
    Err("網格存在無法自動閉合的破洞或非流形邊界，無法完成水密修復".into())
}
