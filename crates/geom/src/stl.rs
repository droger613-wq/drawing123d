//! 純 Rust STL 讀寫、快速頂點焊接、顯示網格建構（平滑法向與銳邊）與水密檢查。
use crate::{BBox, DisplayMesh, FaceRange, LengthUnit, WeldedMesh};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct WatertightReport {
    pub triangles: usize,
    pub vertices: usize,
    pub boundary_edges: usize,
    pub non_manifold_edges: usize,
    pub bad_orientation: usize,
    pub degenerate: usize,
    pub watertight: bool,
    pub signed_volume: f64,
}

/// 解析二進位或 ASCII STL，回傳每 9 個 f32 一個三角形的陣列。
pub fn parse_stl_any(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() >= 84 {
        let n = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
        if 84usize.saturating_add(n.saturating_mul(50)) == bytes.len() {
            let mut out = Vec::with_capacity(n * 9);
            let mut off = 84;
            for _ in 0..n {
                off += 12; // 略過 facet normal
                for _ in 0..9 {
                    out.push(f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()));
                    off += 4;
                }
                off += 2; // attribute byte count
            }
            return Ok(out);
        }
    }
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim_start();
    if !trimmed
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("solid"))
        || !text.contains("vertex")
    {
        return Err("不是有效的 STL 檔案（長度與格式都不符）".into());
    }
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim_start();
        if let Some(rest) = l.strip_prefix("vertex") {
            let mut it = rest.split_whitespace();
            if let (Some(x), Some(y), Some(z)) = (it.next(), it.next(), it.next())
                && let (Ok(fx), Ok(fy), Ok(fz)) =
                    (x.parse::<f32>(), y.parse::<f32>(), z.parse::<f32>())
            {
                out.extend_from_slice(&[fx, fy, fz]);
            }
        }
    }
    if out.is_empty() || !out.len().is_multiple_of(9) {
        return Err("ASCII STL 的頂點數不是 3 的倍數".into());
    }
    Ok(out)
}

/// 以空間網格量化焊接重複頂點（純 Rust 雜湊表，無字串分配）。
pub fn weld_mesh(tris: &[f32], rel_tol: f64) -> WeldedMesh {
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];
    for p in tris.chunks_exact(3) {
        for c in 0..3 {
            let v = p[c] as f64;
            mn[c] = mn[c].min(v);
            mx[c] = mx[c].max(v);
        }
    }
    let diag = ((mx[0] - mn[0]).powi(2) + (mx[1] - mn[1]).powi(2) + (mx[2] - mn[2]).powi(2))
        .sqrt()
        .max(1.0);
    let tol = (diag * rel_tol).max(1e-9);
    let inv = 1.0 / tol;

    let mut map: HashMap<[i64; 3], u32> = HashMap::with_capacity(tris.len() / 6);
    let mut positions = Vec::with_capacity(tris.len() / 2);
    let mut indices = Vec::with_capacity(tris.len() / 3);

    let mut intern = |x: f32, y: f32, z: f32| -> u32 {
        let key = [
            (x as f64 * inv).round() as i64,
            (y as f64 * inv).round() as i64,
            (z as f64 * inv).round() as i64,
        ];
        *map.entry(key).or_insert_with(|| {
            let id = (positions.len() / 3) as u32;
            positions.extend_from_slice(&[x, y, z]);
            id
        })
    };

    for t in tris.chunks_exact(9) {
        let a = intern(t[0], t[1], t[2]);
        let b = intern(t[3], t[4], t[5]);
        let c = intern(t[6], t[7], t[8]);
        if a == b || b == c || a == c {
            continue;
        }
        indices.extend_from_slice(&[a, b, c]);
    }
    WeldedMesh { positions, indices }
}

pub fn mesh_volume(positions: &[f32], indices: &[u32]) -> f64 {
    let at = |i: u32| -> [f64; 3] {
        let k = i as usize * 3;
        [
            positions[k] as f64,
            positions[k + 1] as f64,
            positions[k + 2] as f64,
        ]
    };
    let sum: f64 = indices
        .chunks_exact(3)
        .map(|t| {
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum();
    sum.abs() / 6.0
}

/// 依三角形面積與平滑夾角建立可直接上傳 GPU 的顯示網格與銳邊線段。
pub fn mesh_display_data(m: &WeldedMesh, crease_deg: f32) -> DisplayMesh {
    mesh_display_data_uv(m, crease_deg, None)
}

/// 同 `mesh_display_data`，另帶焊接頂點 UV（每頂點 2 個 f32，0.3 階段 C）：
/// 展開到顯示頂點（每三角形三頂點），供 UV 貼圖渲染；長度不符時忽略。
pub fn mesh_display_data_uv(
    m: &WeldedMesh,
    crease_deg: f32,
    welded_uv: Option<&[f32]>,
) -> DisplayMesh {
    let p = &m.positions;
    let idx = &m.indices;
    let nt = idx.len() / 3;
    let nv = p.len() / 3;
    let mut fn_list = vec![0.0f32; nt * 3];
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];

    for (t, tri) in idx.chunks_exact(3).enumerate() {
        let (a, b, c) = (
            tri[0] as usize * 3,
            tri[1] as usize * 3,
            tri[2] as usize * 3,
        );
        let (ux, uy, uz) = (p[b] - p[a], p[b + 1] - p[a + 1], p[b + 2] - p[a + 2]);
        let (vx, vy, vz) = (p[c] - p[a], p[c + 1] - p[a + 1], p[c + 2] - p[a + 2]);
        let (mut nx, mut ny, mut nz) = (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
        let l = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-12);
        nx /= l;
        ny /= l;
        nz /= l;
        fn_list[t * 3] = nx;
        fn_list[t * 3 + 1] = ny;
        fn_list[t * 3 + 2] = nz;
    }
    for v in p.chunks_exact(3) {
        for c in 0..3 {
            mn[c] = mn[c].min(v[c] as f64);
            mx[c] = mx[c].max(v[c] as f64);
        }
    }
    if nv == 0 {
        mn = [0.0; 3];
        mx = [0.0; 3];
    }

    // 相鄰關係依位置判斷：GLB／SKP 會因 UV 不同把同一點拆成多個頂點，
    // 用頂點編號會把每條三角線都當成開放邊界，法向也無法平滑
    let same = position_ids(p);
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for (t, tri) in idx.chunks_exact(3).enumerate() {
        for &v in tri {
            adj[same[v as usize] as usize].push(t);
        }
    }

    let cos_thr = crease_deg.to_radians().cos();
    let mut positions = Vec::with_capacity(nt * 9);
    let mut normals = Vec::with_capacity(nt * 9);
    let welded_uv = welded_uv.filter(|uv| uv.len() >= nv * 2);
    let mut uv_out: Vec<f32> = Vec::with_capacity(if welded_uv.is_some() { nt * 6 } else { 0 });
    let mut out_indices = Vec::with_capacity(nt * 3);

    for (t, tri) in idx.chunks_exact(3).enumerate() {
        let (nx0, ny0, nz0) = (fn_list[t * 3], fn_list[t * 3 + 1], fn_list[t * 3 + 2]);
        for &vid in tri {
            let vi = vid as usize;
            positions.extend_from_slice(&p[vi * 3..vi * 3 + 3]);
            let (mut sx, mut sy, mut sz) = (0.0f32, 0.0f32, 0.0f32);
            for &t2 in &adj[same[vi] as usize] {
                let (nx1, ny1, nz1) = (fn_list[t2 * 3], fn_list[t2 * 3 + 1], fn_list[t2 * 3 + 2]);
                if nx0 * nx1 + ny0 * ny1 + nz0 * nz1 >= cos_thr {
                    sx += nx1;
                    sy += ny1;
                    sz += nz1;
                }
            }
            let l = (sx * sx + sy * sy + sz * sz).sqrt();
            if l > 1e-12 {
                normals.extend_from_slice(&[sx / l, sy / l, sz / l]);
            } else {
                normals.extend_from_slice(&[nx0, ny0, nz0]);
            }
            if let Some(uv) = welded_uv {
                uv_out.extend_from_slice(&uv[vi * 2..vi * 2 + 2]);
            }
            out_indices.push(out_indices.len() as u32);
        }
    }

    // 尖銳邊與開放邊界
    let mut edge_tris: HashMap<(u32, u32), Vec<usize>> = HashMap::with_capacity(nt * 2);
    for (t, tri) in idx.chunks_exact(3).enumerate() {
        for k in 0..3 {
            let a = same[tri[k] as usize];
            let b = same[tri[(k + 1) % 3] as usize];
            if a == b {
                continue; // 退化三角形的零長度邊
            }
            let key = if a < b { (a, b) } else { (b, a) };
            edge_tris.entry(key).or_default().push(t);
        }
    }
    let mut edges = Vec::new();
    for ((a, b), ts) in edge_tris {
        let sharp = ts.len() != 2 || {
            let (t0, t1) = (ts[0] * 3, ts[1] * 3);
            fn_list[t0] * fn_list[t1]
                + fn_list[t0 + 1] * fn_list[t1 + 1]
                + fn_list[t0 + 2] * fn_list[t1 + 2]
                < cos_thr
        };
        if sharp {
            edges.extend_from_slice(&p[a as usize * 3..a as usize * 3 + 3]);
            edges.extend_from_slice(&p[b as usize * 3..b as usize * 3 + 3]);
        }
    }
    let edge_count = (edges.len() / 6) as u32;
    let volume = mesh_volume(p, idx);

    DisplayMesh {
        positions,
        normals,
        uv: uv_out,
        indices: out_indices,
        faces: vec![FaceRange {
            start: 0,
            count: nt as u32,
        }],
        edges,
        edge_ranges: vec![FaceRange {
            start: 0,
            count: edge_count,
        }],
        volume,
        bbox: BBox { min: mn, max: mx },
    }
}

/// 每個頂點對應到「座標完全相同的第一個頂點」編號。
fn position_ids(positions: &[f32]) -> Vec<u32> {
    let mut first: HashMap<[u32; 3], u32> = HashMap::with_capacity(positions.len() / 3);
    positions
        .chunks_exact(3)
        .enumerate()
        // 加 0.0 讓 -0.0 與 0.0 視為相同
        .map(|(i, v)| *first.entry([v[0], v[1], v[2]].map(|x| (x + 0.0).to_bits())).or_insert(i as u32))
        .collect()
}

/// 只被一個方向使用的邊（開放邊）數量。
pub fn open_edge_count(indices: &[u32]) -> usize {
    let seen = edge_directions(indices);
    directed_edges(indices)
        .filter(|&(a, b)| seen[&undirected(a, b)] != 3)
        .count()
}

fn directed_edges(indices: &[u32]) -> impl Iterator<Item = (u32, u32)> + '_ {
    indices
        .chunks_exact(3)
        .flat_map(|t| (0..3).map(move |k| (t[k], t[(k + 1) % 3])))
}

fn undirected(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// 每條邊用過的方向：1＝小到大、2＝大到小、3＝兩個方向都有。
fn edge_directions(indices: &[u32]) -> HashMap<(u32, u32), u8> {
    let mut seen = HashMap::with_capacity(indices.len());
    for (a, b) in directed_edges(indices) {
        *seen.entry(undirected(a, b)).or_insert(0) |= if a < b { 1 } else { 2 };
    }
    seen
}

#[derive(Clone, Debug)]
pub struct HoleFill {
    pub mesh: WeldedMesh,
    /// 補起來的洞數。
    pub filled: usize,
    /// 仍然開放的邊數。
    pub remaining_open: usize,
}

/// 把開放邊串成的封閉迴圈用扇形三角形補起來（方向與鄰面一致），同 V16 `fillSmallHoles`。
/// 串不成單純迴圈時先移除碰到開放邊的三角形再補（最多重複三次）；超過 `MAX_LOOP` 條邊的大洞不處理。
pub fn fill_small_holes(m: &WeldedMesh) -> HoleFill {
    let mut cur = m.clone();
    let mut total = 0;
    for round in 0.. {
        let r = fill_once(&cur);
        total += r.filled;
        cur = r.mesh;
        if r.remaining_open == 0 || round == 3 {
            return HoleFill {
                mesh: cur,
                filled: total,
                remaining_open: r.remaining_open,
            };
        }
        let seen = edge_directions(&cur.indices);
        cur.indices = cur
            .indices
            .chunks_exact(3)
            .filter(|t| (0..3).all(|k| seen[&undirected(t[k], t[(k + 1) % 3])] == 3))
            .flatten()
            .copied()
            .collect();
    }
    unreachable!()
}

fn fill_once(m: &WeldedMesh) -> HoleFill {
    const MAX_LOOP: usize = 200;
    let seen = edge_directions(&m.indices);
    // 缺少的方向：原本只有 a→b，補面要走 b→a
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut starts = Vec::new();
    let mut open = 0;
    for (a, b) in directed_edges(&m.indices) {
        if seen[&undirected(a, b)] == 3 {
            continue;
        }
        open += 1;
        let list = next.entry(b).or_default();
        if list.is_empty() {
            starts.push(b);
        }
        list.push(a);
    }
    let mut added = Vec::new();
    let mut used = std::collections::HashSet::new();
    let (mut filled, mut remaining) = (0, 0);
    for start in starts {
        if used.contains(&start) {
            continue;
        }
        let mut ring = vec![start];
        let mut in_ring = std::collections::HashSet::from([start]);
        let mut cur = start;
        let closed = loop {
            let Some([nx]) = next.get(&cur).map(Vec::as_slice) else {
                break false;
            };
            let nx = *nx;
            if nx == start {
                break true;
            }
            if ring.len() > MAX_LOOP || !in_ring.insert(nx) {
                break false;
            }
            ring.push(nx);
            cur = nx;
        };
        used.extend(ring.iter().copied());
        if !closed || ring.len() < 3 {
            remaining += ring.len();
            continue;
        }
        for pair in ring[1..].windows(2) {
            added.extend_from_slice(&[ring[0], pair[0], pair[1]]);
        }
        filled += 1;
    }
    let mut mesh = m.clone();
    if filled == 0 {
        return HoleFill {
            mesh,
            filled,
            remaining_open: open,
        };
    }
    mesh.indices.extend(added);
    HoleFill {
        mesh,
        filled,
        remaining_open: remaining,
    }
}

/// STL 不宣告單位：匯出時把座標由內部 mm 縮放到目標單位（法向量只正規化、不縮放）。
/// `unit` 為 mm 時與 `write_binary_stl` 相同。
pub fn write_binary_stl_unit(tris: &[f32], unit: LengthUnit) -> Vec<u8> {
    if unit.is_mm() {
        return write_binary_stl(tris);
    }
    let k = (1.0 / unit.mm_per_unit()) as f32;
    let scaled: Vec<f32> = tris.iter().map(|v| v * k).collect();
    write_binary_stl(&scaled)
}

/// STL 匯入假設單位：把座標由假設單位換算成內部 mm（parse 後、weld 前呼叫）。
pub fn scale_tris_to_mm(tris: &mut [f32], assumed: LengthUnit) {
    if assumed.is_mm() {
        return;
    }
    let k = assumed.mm_per_unit() as f32;
    for v in tris.iter_mut() {
        *v *= k;
    }
}

pub fn write_binary_stl(tris: &[f32]) -> Vec<u8> {
    let n = tris.len() / 9;
    let mut out = Vec::with_capacity(84 + n * 50);
    let mut header = [0u8; 80];
    let title = b"Drawing123D V17 Binary STL";
    header[..title.len()].copy_from_slice(title);
    out.extend_from_slice(&header);
    out.extend_from_slice(&(n as u32).to_le_bytes());
    for t in tris.chunks_exact(9) {
        let (ux, uy, uz) = (t[3] - t[0], t[4] - t[1], t[5] - t[2]);
        let (vx, vy, vz) = (t[6] - t[0], t[7] - t[1], t[8] - t[2]);
        let (mut nx, mut ny, mut nz) = (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
        let l = (nx * nx + ny * ny + nz * nz).sqrt();
        if l > 1e-12 {
            nx /= l;
            ny /= l;
            nz /= l;
        }
        for v in [nx, ny, nz] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for &v in t {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out
}

pub fn check_watertight(tris: &[f32], tol: f32) -> WatertightReport {
    let inv = 1.0 / tol.max(1e-9);
    let mut vmap: HashMap<[i64; 3], u32> = HashMap::new();
    let mut ids = Vec::with_capacity(tris.len() / 3);
    for p in tris.chunks_exact(3) {
        let key = [
            (p[0] * inv).round() as i64,
            (p[1] * inv).round() as i64,
            (p[2] * inv).round() as i64,
        ];
        let next = vmap.len() as u32;
        let id = *vmap.entry(key).or_insert(next);
        ids.push(id);
    }
    let mut directed: HashMap<(u32, u32), usize> = HashMap::new();
    let mut degenerate = 0;
    let mut vol6 = 0.0f64;
    let nt = ids.len() / 3;
    for t in 0..nt {
        let (a, b, c) = (ids[t * 3], ids[t * 3 + 1], ids[t * 3 + 2]);
        if a == b || b == c || a == c {
            degenerate += 1;
            continue;
        }
        *directed.entry((a, b)).or_default() += 1;
        *directed.entry((b, c)).or_default() += 1;
        *directed.entry((c, a)).or_default() += 1;

        let p = |k: usize| -> [f64; 3] { [tris[k] as f64, tris[k + 1] as f64, tris[k + 2] as f64] };
        let (va, vb, vc) = (p(t * 9), p(t * 9 + 3), p(t * 9 + 6));
        vol6 += va[0] * (vb[1] * vc[2] - vb[2] * vc[1]) - va[1] * (vb[0] * vc[2] - vb[2] * vc[0])
            + va[2] * (vb[0] * vc[1] - vb[1] * vc[0]);
    }
    let mut boundary_edges = 0;
    let mut non_manifold_edges = 0;
    let mut bad_orientation = 0;
    for (&(a, b), &cnt) in &directed {
        if cnt > 1 {
            bad_orientation += 1;
        }
        let rev = directed.get(&(b, a)).copied().unwrap_or(0);
        if rev == 0 {
            boundary_edges += 1;
        } else if cnt + rev > 2 {
            non_manifold_edges += 1;
        }
    }
    let signed_volume = vol6 / 6.0;
    let watertight = nt > 0
        && degenerate == 0
        && boundary_edges == 0
        && non_manifold_edges == 0
        && bad_orientation == 0
        && signed_volume > 0.0;
    WatertightReport {
        triangles: nt,
        vertices: vmap.len(),
        boundary_edges,
        non_manifold_edges,
        bad_orientation,
        degenerate,
        watertight,
        signed_volume,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weld_and_watertight_cube() {
        let box_tris: [f32; 108] = [
            0.0, 0.0, 0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 0.0, 0.0, 0.0, 10.0, 10.0, 0.0, 10.0,
            0.0, 0.0, 0.0, 0.0, 10.0, 10.0, 0.0, 10.0, 10.0, 10.0, 10.0, 0.0, 0.0, 10.0, 10.0,
            10.0, 10.0, 0.0, 10.0, 10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 0.0, 10.0, 0.0, 0.0,
            0.0, 10.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 10.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0,
            10.0, 10.0, 0.0, 0.0, 10.0, 10.0, 10.0, 10.0, 10.0, 0.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 10.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 10.0, 0.0, 0.0, 10.0, 10.0,
            0.0, 10.0, 10.0, 10.0, 10.0, 0.0, 0.0, 10.0, 10.0, 10.0, 10.0, 0.0, 10.0,
        ];
        let stl = write_binary_stl(&box_tris);
        let parsed = parse_stl_any(&stl).unwrap();
        let rep = check_watertight(&parsed, 1e-4);
        assert!(rep.watertight);
        assert!((rep.signed_volume - 1000.0).abs() < 1e-3);

        let welded = weld_mesh(&parsed, 1e-6);
        assert_eq!(welded.positions.len(), 24);
        assert_eq!(welded.indices.len(), 36);
        let disp = mesh_display_data(&welded, 35.0);
        assert!((disp.volume - 1000.0).abs() < 1e-3);
        assert_eq!(disp.edge_ranges[0].count, 12);

        // 頂點全部拆開（GLB／SKP 帶 UV 接縫的網格）也只能畫出 12 條銳邊
        let split = WeldedMesh {
            positions: welded.indices.iter()
                .flat_map(|&i| welded.positions[i as usize * 3..i as usize * 3 + 3].to_vec())
                .collect(),
            indices: (0..welded.indices.len() as u32).collect(),
        };
        assert_eq!(mesh_display_data(&split, 35.0).edge_ranges[0].count, 12);
    }

    #[test]
    fn stl_unit_export_and_import_scale() {
        // 25.4mm 的邊以 in 匯出應為 1；以 m 匯出應為 0.0254
        let tri = [0.0f32, 0.0, 0.0, 25.4, 0.0, 0.0, 0.0, 25.4, 0.0];
        let parsed = parse_stl_any(&write_binary_stl_unit(&tri, LengthUnit::In)).unwrap();
        assert!((parsed[3] - 1.0).abs() < 1e-6, "{parsed:?}");
        let parsed = parse_stl_any(&write_binary_stl_unit(&tri, LengthUnit::M)).unwrap();
        assert!((parsed[3] - 0.0254).abs() < 1e-7, "{parsed:?}");
        // mm 匯出不縮放
        let parsed = parse_stl_any(&write_binary_stl_unit(&tri, LengthUnit::Mm)).unwrap();
        assert!((parsed[3] - 25.4).abs() < 1e-5);
        // 匯入假設 in：1 → 25.4mm；假設 mm 不變
        let mut t = vec![1.0f32, 2.0, 3.0];
        scale_tris_to_mm(&mut t, LengthUnit::In);
        assert!((t[0] - 25.4).abs() < 1e-5 && (t[2] - 76.2).abs() < 1e-4);
        scale_tris_to_mm(&mut t, LengthUnit::Mm);
        assert!((t[0] - 25.4).abs() < 1e-5);
    }

    #[test]
    fn small_holes_are_filled_with_matching_orientation() {
        // 缺一個三角形的四面體
        let m = WeldedMesh {
            positions: vec![
                0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0,
            ],
            indices: vec![0, 2, 1, 0, 1, 3, 0, 3, 2],
        };
        assert_eq!(open_edge_count(&m.indices), 3);
        let r = fill_small_holes(&m);
        assert_eq!(
            (r.filled, r.remaining_open, r.mesh.indices.len()),
            (1, 0, 12)
        );
        assert_eq!(open_edge_count(&r.mesh.indices), 0);
        assert!((mesh_volume(&r.mesh.positions, &r.mesh.indices) - 1000.0 / 6.0).abs() < 1e-6);
        let again = fill_small_holes(&r.mesh);
        assert_eq!((again.filled, again.mesh.indices.len()), (0, 12));
    }
}
