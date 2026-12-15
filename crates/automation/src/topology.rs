//! 面與邊的幾何資訊（純計算）。從 `DisplayMesh` 加上世界矩陣算出來，不呼叫幾何核心。
//! 面和邊的編號就是 `faces`、`edge_ranges` 的索引，和桌面程式點選一致，所以不重新排序。

use geom::{BBox, DisplayMesh, FaceRange};
use glam::{DMat3, DMat4, DVec3};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct FaceInfo {
    pub index: usize,
    pub area: f64,
    pub center: [f64; 3],
    pub normal: [f64; 3],
    pub planar: bool,
}

#[derive(Debug, Serialize)]
pub struct EdgeInfo {
    pub index: usize,
    pub length: f64,
    pub start: [f64; 3],
    pub end: [f64; 3],
    pub mid: [f64; 3],
    pub closed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<[f64; 3]>,
}

/// 輸出用的四捨五入到小數點後 6 位；把 `-0.0` 變成 `0.0`，免得 JSON 出現 `-0.0`。
pub fn round6(v: f64) -> f64 {
    let r = (v * 1e6).round() / 1e6;
    if r == 0.0 { 0.0 } else { r }
}

fn r3(v: DVec3) -> [f64; 3] {
    [round6(v.x), round6(v.y), round6(v.z)]
}

/// 讀一個點（`data[k..k+3]`）並轉到世界座標；索引超出範圍回傳 `None`，不 panic。
fn point(data: &[f32], k: usize, world: &DMat4) -> Option<DVec3> {
    let x = *data.get(k)? as f64;
    let y = *data.get(k + 1)? as f64;
    let z = *data.get(k + 2)? as f64;
    Some(world.transform_point3(DVec3::new(x, y, z)))
}

/// 第 `s` 個三角形的三個世界頂點。
fn triangle(mesh: &DisplayMesh, world: &DMat4, s: usize) -> Option<(DVec3, DVec3, DVec3)> {
    let base = s * 3;
    let v = |k: usize| -> Option<DVec3> {
        let vi = *mesh.indices.get(base + k)? as usize;
        point(&mesh.positions, vi * 3, world)
    };
    Some((v(0)?, v(1)?, v(2)?))
}

pub fn faces(mesh: &DisplayMesh, world: &DMat4) -> Vec<FaceInfo> {
    mesh.faces
        .iter()
        .enumerate()
        .map(|(index, r)| face_info(mesh, world, index, *r))
        .collect()
}

fn face_info(mesh: &DisplayMesh, world: &DMat4, index: usize, r: FaceRange) -> FaceInfo {
    let mut area = 0.0;
    let mut weighted_center = DVec3::ZERO;
    let mut normal_sum = DVec3::ZERO;
    // 各三角形的單位法向（面積近 0 的略過），用來判斷是不是平面
    let mut tri_normals: Vec<DVec3> = Vec::new();

    for t in 0..r.count as usize {
        let Some((a, b, c)) = triangle(mesh, world, r.start as usize + t) else { continue };
        let n2 = (b - a).cross(c - a); // 長度是三角形面積的兩倍
        let tri_area = n2.length() * 0.5;
        area += tri_area;
        weighted_center += (a + b + c) / 3.0 * tri_area;
        normal_sum += n2;
        if tri_area > 1e-12 {
            tri_normals.push(n2.normalize());
        }
    }

    let center = if area > 0.0 { weighted_center / area } else { DVec3::ZERO };
    let raw = normal_sum.normalize_or_zero();
    // 鏡射（行列式為負）時三角形的叉積方向會整個翻過來，要反向才是實際朝外的法向
    let sign = if world.determinant() < 0.0 { -1.0 } else { 1.0 };
    let normal = raw * sign;
    let planar = !tri_normals.is_empty()
        && raw != DVec3::ZERO
        && tri_normals.iter().all(|n| n.dot(raw) >= 0.9999);

    FaceInfo {
        index,
        area: round6(area),
        center: r3(center),
        normal: r3(normal),
        planar,
    }
}

pub fn edges(mesh: &DisplayMesh, world: &DMat4) -> Vec<EdgeInfo> {
    mesh.edge_ranges
        .iter()
        .enumerate()
        .map(|(index, r)| edge_info(mesh, world, index, *r))
        .collect()
}

fn edge_info(mesh: &DisplayMesh, world: &DMat4, index: usize, r: FaceRange) -> EdgeInfo {
    // 每段 6 個數：起點 xyz、終點 xyz。超出範圍的段略過。
    let mut segs: Vec<(DVec3, DVec3)> = Vec::new();
    for s in 0..r.count as usize {
        let k = (r.start as usize + s) * 6;
        if let (Some(a), Some(b)) = (point(&mesh.edges, k, world), point(&mesh.edges, k + 3, world)) {
            segs.push((a, b));
        }
    }

    let length: f64 = segs.iter().map(|(a, b)| (*b - *a).length()).sum();
    let start = segs.first().map(|s| s.0).unwrap_or(DVec3::ZERO);
    let end = segs.last().map(|s| s.1).unwrap_or(DVec3::ZERO);
    let closed = !segs.is_empty() && (start - end).length() < 1e-4 * (1.0 + length);

    // 沿折線走到一半長度的位置，在落點的那一段內插
    let half = length / 2.0;
    let mut acc = 0.0;
    let mut mid = start;
    for (a, b) in &segs {
        let l = (*b - *a).length();
        if l > 0.0 && acc + l >= half {
            mid = *a + (*b - *a) * ((half - acc) / l);
            break;
        }
        acc += l;
    }

    // 不封閉的直線型：每一段方向都和首尾連線一致才給方向
    let dir = if closed || segs.is_empty() {
        None
    } else {
        let d = (end - start).normalize_or_zero();
        let straight = segs
            .iter()
            .map(|(a, b)| (*b - *a).normalize_or_zero())
            .filter(|u| *u != DVec3::ZERO)
            .all(|u| u.dot(d) >= 0.9999);
        if d != DVec3::ZERO && straight { Some(r3(d)) } else { None }
    };

    EdgeInfo {
        index,
        length: round6(length),
        start: r3(start),
        end: r3(end),
        mid: r3(mid),
        closed,
        dir,
    }
}

/// 所有頂點轉到世界座標後的外框。沒有頂點時回傳全 0。
pub fn world_bbox(mesh: &DisplayMesh, world: &DMat4) -> BBox {
    let pts: Vec<DVec3> = (0..mesh.positions.len() / 3)
        .filter_map(|v| point(&mesh.positions, v * 3, world))
        .collect();
    if pts.is_empty() {
        return BBox::default();
    }
    let mut min = pts[0];
    let mut max = pts[0];
    for p in &pts[1..] {
        min = min.min(*p);
        max = max.max(*p);
    }
    BBox { min: r3(min), max: r3(max) }
}

/// 體積乘上世界矩陣 3×3 部分的行列式絕對值（縮放與鏡射都會影響體積）。
pub fn world_volume(mesh: &DisplayMesh, world: &DMat4) -> f64 {
    round6(mesh.volume * DMat3::from_mat4(*world).determinant().abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// z=0 平面上 10×10 的正方形：兩個三角形組成一個面，四條邊各一段。
    fn square_mesh() -> DisplayMesh {
        DisplayMesh {
            positions: vec![0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0, 0.0, 10.0, 0.0],
            normals: vec![],
            uv: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
            faces: vec![FaceRange { start: 0, count: 2 }],
            edges: vec![
                0.0, 0.0, 0.0, 10.0, 0.0, 0.0, //
                10.0, 0.0, 0.0, 10.0, 10.0, 0.0, //
                10.0, 10.0, 0.0, 0.0, 10.0, 0.0, //
                0.0, 10.0, 0.0, 0.0, 0.0, 0.0,
            ],
            edge_ranges: (0..4).map(|i| FaceRange { start: i, count: 1 }).collect(),
            volume: 0.0,
            bbox: BBox::default(),
        }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn near3(a: [f64; 3], b: [f64; 3]) -> bool {
        near(a[0], b[0]) && near(a[1], b[1]) && near(a[2], b[2])
    }

    #[test]
    fn 正方形的面_面積_中心_法向_平面() {
        let f = &faces(&square_mesh(), &DMat4::IDENTITY)[0];
        assert!(near(f.area, 100.0));
        assert!(near3(f.center, [5.0, 5.0, 0.0]));
        assert!(near3(f.normal, [0.0, 0.0, 1.0]));
        assert!(f.planar);
    }

    #[test]
    fn 正方形的邊_長度與方向() {
        let e = &edges(&square_mesh(), &DMat4::IDENTITY)[0];
        assert!(near(e.length, 10.0));
        assert!(!e.closed);
        assert!(e.dir.is_some());
        assert!(near3(e.mid, [5.0, 0.0, 0.0]));
    }

    #[test]
    fn 放大兩倍_面積變四倍_邊長變兩倍() {
        let w = DMat4::from_scale(glam::DVec3::splat(2.0));
        let f = &faces(&square_mesh(), &w)[0];
        assert!(near(f.area, 400.0));
        let e = &edges(&square_mesh(), &w)[0];
        assert!(near(e.length, 20.0));
    }

    #[test]
    fn x_鏡射後法向仍朝實際的外側() {
        let w = DMat4::from_scale(glam::DVec3::new(-1.0, 1.0, 1.0));
        let f = &faces(&square_mesh(), &w)[0];
        assert!(near3(f.normal, [0.0, 0.0, 1.0]));
        assert!(near(f.area, 100.0));
    }

    #[test]
    fn 圓形折線_封閉_且沒有方向() {
        let n = 16;
        let mut edges_data = Vec::new();
        let pt = |k: usize| {
            let a = std::f64::consts::TAU * (k % n) as f64 / n as f64;
            [(5.0 * a.cos()) as f32, (5.0 * a.sin()) as f32, 0.0f32]
        };
        for k in 0..n {
            edges_data.extend_from_slice(&pt(k));
            edges_data.extend_from_slice(&pt(k + 1));
        }
        let mesh = DisplayMesh {
            positions: vec![],
            normals: vec![],
            uv: Vec::new(),
            indices: vec![],
            faces: vec![],
            edges: edges_data,
            edge_ranges: vec![FaceRange { start: 0, count: n as u32 }],
            volume: 0.0,
            bbox: BBox::default(),
        };
        let e = &edges(&mesh, &DMat4::IDENTITY)[0];
        assert!(e.closed);
        assert!(e.dir.is_none());
    }

    #[test]
    fn 索引超出範圍不會_panic() {
        let mesh = DisplayMesh {
            positions: vec![0.0, 0.0, 0.0],
            normals: vec![],
            uv: Vec::new(),
            indices: vec![0, 1, 2],
            faces: vec![FaceRange { start: 5, count: 3 }],
            edges: vec![0.0, 0.0, 0.0],
            edge_ranges: vec![FaceRange { start: 0, count: 4 }],
            volume: 1.0,
            bbox: BBox::default(),
        };
        let f = &faces(&mesh, &DMat4::IDENTITY)[0];
        assert!(near(f.area, 0.0));
        assert!(!f.planar);
        let e = &edges(&mesh, &DMat4::IDENTITY)[0];
        assert!(near(e.length, 0.0));
        assert!(!e.closed);
    }

    #[test]
    fn 世界外框與體積() {
        let w = DMat4::from_scale(glam::DVec3::splat(2.0));
        let mut mesh = square_mesh();
        mesh.volume = 1000.0;
        let b = world_bbox(&mesh, &w);
        assert!(near3(b.min, [0.0, 0.0, 0.0]));
        assert!(near3(b.max, [20.0, 20.0, 0.0]));
        assert!(near(world_volume(&mesh, &w), 8000.0));
    }

    #[test]
    fn round6_負零會變成正零() {
        assert!(round6(-0.0).is_sign_positive());
        assert!(near(round6(1.23456789), 1.234568));
    }
}
