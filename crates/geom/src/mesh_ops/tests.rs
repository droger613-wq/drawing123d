use super::*;

/// 10×10×10 立方體，8 頂點、12 面，外向法線。
fn cube() -> WeldedMesh {
    WeldedMesh {
        positions: vec![
            0.0, 0.0, 0.0, // 0
            10.0, 0.0, 0.0, // 1
            10.0, 10.0, 0.0, // 2
            0.0, 10.0, 0.0, // 3
            0.0, 0.0, 10.0, // 4
            10.0, 0.0, 10.0, // 5
            10.0, 10.0, 10.0, // 6
            0.0, 10.0, 10.0, // 7
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, // 底 -Z
            4, 5, 6, 4, 6, 7, // 頂 +Z
            0, 1, 5, 0, 5, 4, // 前 -Y
            3, 7, 6, 3, 6, 2, // 後 +Y
            0, 4, 7, 0, 7, 3, // 左 -X
            1, 2, 6, 1, 6, 5, // 右 +X
        ],
    }
}

fn face_count(m: &WeldedMesh) -> usize {
    m.indices.len() / 3
}

fn signed_volume(m: &WeldedMesh) -> f64 {
    let p = |i: u32| -> V3 {
        let i = i as usize * 3;
        [
            m.positions[i] as f64,
            m.positions[i + 1] as f64,
            m.positions[i + 2] as f64,
        ]
    };
    m.indices
        .chunks_exact(3)
        .map(|f| v_dot(p(f[0]), v_cross(p(f[1]), p(f[2]))) / 6.0)
        .sum()
}

/// 水密檢查：每條無向邊恰被兩個面以相反方向使用。
fn assert_watertight(m: &WeldedMesh) {
    let faces: Vec<[u32; 3]> = m
        .indices
        .chunks_exact(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    for (edge, list) in edge_uses(&faces) {
        assert_eq!(list.len(), 2, "邊 {edge:?} 被 {} 個面使用", list.len());
        assert_eq!(
            (list[0].1, list[0].2),
            (list[1].2, list[1].1),
            "邊 {edge:?} 兩側方向未相反"
        );
    }
}

#[test]
fn weld_dedupes_soup() {
    let c = cube();
    // 展開成三角形湯：每面獨立頂點，共 36 個。
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for &i in &c.indices {
        let i = i as usize * 3;
        positions.extend_from_slice(&c.positions[i..i + 3]);
        indices.push((positions.len() / 3 - 1) as u32);
    }
    assert_eq!(positions.len() / 3, 36);
    let w = weld(&positions, &indices);
    assert_eq!(w.positions.len() / 3, 8);
    assert_eq!(face_count(&w), 12);
    assert_watertight(&w);
    assert!((signed_volume(&w) - 1000.0).abs() < 1e-3);
}

#[test]
fn decimate_cube_reduces_faces() {
    let out = decimate_qem(&cube(), 6).unwrap();
    assert!(
        face_count(&out) < 12,
        "面數應下降，得到 {}",
        face_count(&out)
    );
    assert!(face_count(&out) >= 4);
    assert_watertight(&out);
    assert!(decimate_qem(&cube(), 0).is_err());
    // 目標不小於現有面數：原樣回傳。
    assert_eq!(face_count(&decimate_qem(&cube(), 12).unwrap()), 12);
}

#[test]
fn decimate_smooth_mesh_and_boundary() {
    // 細分兩層的立方體（192 面）簡化到 96 面。
    let smooth = subsurf_mesh(&cube(), 2).unwrap();
    assert_eq!(face_count(&smooth), 192);
    let out = decimate_qem(&smooth, 96).unwrap();
    assert!(
        face_count(&out) <= 100 && face_count(&out) < 192,
        "得到 {} 面",
        face_count(&out)
    );
    assert_watertight(&out);

    // 開放平面格線：簡化後邊界範圍應保留。
    let n = 5usize;
    let mut positions = Vec::new();
    for y in 0..n {
        for x in 0..n {
            positions.extend_from_slice(&[x as f32 * 10.0, y as f32 * 10.0, 0.0]);
        }
    }
    let mut indices = Vec::new();
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let a = (y * n + x) as u32;
            let b = a + 1;
            let c = a + n as u32;
            let d = c + 1;
            indices.extend_from_slice(&[a, b, d, a, d, c]);
        }
    }
    let grid = WeldedMesh { positions, indices };
    assert_eq!(face_count(&grid), 32);
    let out = decimate_qem(&grid, 16).unwrap();
    assert!(face_count(&out) < 32);
    let xs: Vec<f32> = out.positions.iter().step_by(3).copied().collect();
    let ys: Vec<f32> = out.positions.iter().skip(1).step_by(3).copied().collect();
    assert_eq!(xs.iter().copied().fold(f32::INFINITY, f32::min), 0.0);
    assert_eq!(xs.iter().copied().fold(f32::NEG_INFINITY, f32::max), 40.0);
    assert_eq!(ys.iter().copied().fold(f32::INFINITY, f32::min), 0.0);
    assert_eq!(ys.iter().copied().fold(f32::NEG_INFINITY, f32::max), 40.0);
}

#[test]
fn shell_cube_volume_and_faces() {
    let closed = shell_mesh(&cube(), 1.0, false).unwrap();
    assert_eq!(face_count(&closed), 24);
    let vol = signed_volume(&closed);
    assert!(vol > 0.0 && vol < 1000.0, "抽殼體積應變小，得到 {vol}");

    let open = shell_mesh(&cube(), 1.0, true).unwrap();
    // 外壁 10 + 內壁 10 + rim 4 邊×2 = 28 面。
    assert_eq!(face_count(&open), 28);
    let vol = signed_volume(&open);
    assert!(vol > 0.0 && vol < 1000.0, "開口抽殼體積應變小，得到 {vol}");
    assert_watertight(&open);
    let max_z = open
        .positions
        .iter()
        .skip(2)
        .step_by(3)
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    assert!((max_z - 10.0).abs() < 1e-4);

    assert!(shell_mesh(&cube(), 0.0, false).is_err());
    assert!(shell_mesh(&cube(), 5.0, false).is_err());
}

#[test]
fn bevel_cube_watertight() {
    let out = bevel_mesh(&cube(), 1.0).unwrap();
    assert!(
        face_count(&out) > 12,
        "面數應增加，得到 {}",
        face_count(&out)
    );
    assert_watertight(&out);
    let vol = signed_volume(&out);
    assert!(vol > 0.0 && vol < 1000.0, "倒角體積應略小，得到 {vol}");
    // 寬度夾限：超大寬度也不翻轉、仍水密。
    let wide = bevel_mesh(&cube(), 100.0).unwrap();
    assert_watertight(&wide);
    assert!(signed_volume(&wide) > 0.0);
    assert!(bevel_mesh(&cube(), 0.0).is_err());
    // 開放網格不可倒角。
    let mut open = cube();
    open.indices.truncate(30);
    assert!(bevel_mesh(&open, 1.0).is_err());
}

#[test]
fn subsurf_cube_quadruples_faces() {
    let one = subsurf_mesh(&cube(), 1).unwrap();
    assert_eq!(face_count(&one), 48);
    assert_watertight(&one);
    let two = subsurf_mesh(&cube(), 2).unwrap();
    assert_eq!(face_count(&two), 192);
    let three = subsurf_mesh(&cube(), 3).unwrap();
    assert_eq!(face_count(&three), 768);
    assert!(subsurf_mesh(&cube(), 0).is_err());
    assert!(subsurf_mesh(&cube(), 4).is_err());
}
