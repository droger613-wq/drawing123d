use super::*;

/// 半徑 10 的球上三個點；三角形很大，推回去會稍微超過球面（4% 以內）。
fn cap() -> ([P3; 3], [P3; 3]) {
    let n = [[0.0, 0.0, 1.0], [0.4, 0.0, 0.9], [0.0, 0.4, 0.9]].map(norm);
    (n.map(|v| mul(v, 10.0)), n)
}

#[test]
fn 球面的點推回球面上而且方向朝外() {
    let (v, n) = cap();
    let normals = normals(&v, n).unwrap();
    let mid = mul(add(add(v[0], v[1]), v[2]), 1.0 / 3.0);
    let (dir, lifted) = curve(&v, &normals, mid, 1.0);
    assert!(dot(dir, norm(mid)) > 0.9999, "{dir:?}");
    let (before, after) = (dot(mid, mid).sqrt(), dot(lifted, lifted).sqrt());
    assert!(after > before + 0.05 && after < 10.4, "{before} → {after}");
    let (back, _) = curve(&v, &normals, mid, -1.0);
    assert!(dot(back, dir) < -0.9999);
    let (corner, _) = curve(&v, &normals, v[1], 1.0);
    assert!(dot(corner, n[1]) > 0.9999, "頂點上就是頂點的方向");
}

#[test]
fn 平的或資料不對的照小平面算() {
    let v = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let up = [0.0, 0.0, 1.0];
    assert!(normals(&v, [up; 3]).is_none());
    assert!(normals(&v, [up, up, [0.0, 0.0, -1.0]]).is_none());
    assert!(normals(&v, [up, up, [0.0; 3]]).is_none());
    assert!(normals(&v, [up, up, [f64::NAN; 3]]).is_none());
    assert!(normals(&v, [up, up, [0.3, 0.0, 1.0]]).is_some());
}

#[test]
fn 方向翻回正確的一側() {
    let up = [0.0, 0.0, 1.0];
    assert!(outward([0.6, 0.0, -0.8], up)[2] > 0.7);
    assert_eq!(outward([0.6, 0.0, 0.8], up), [0.6, 0.0, 0.8]);
    assert!(dot(toward([1.0, 0.0, 0.0], up), up) > 0.0);
}
