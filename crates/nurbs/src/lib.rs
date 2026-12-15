//! NURBS 曲面運算（curvo 封裝）。
//! 公開介面只使用 `geom` 的型別；curvo 與 nalgebra 只出現在本檔內。
//! 約定：曲面 u 沿斷面，v 沿前進方向（放樣、掃掠、旋轉都一樣）。
use curvo::prelude::*;
use geom::nurbs::{NurbsCurveData, NurbsSurfaceData, loop_normal};
use geom::{BBox, DisplayMesh, FaceRange, Vec3};
use nalgebra::{Matrix4, Point3, Point4, Vector3};

/// 實體顯示的法向公差（越小越細）。
pub const DISPLAY_TOLERANCE: f64 = 0.01;
/// 拖曳預覽用的粗公差，放開滑鼠後再換成 `DISPLAY_TOLERANCE`。
pub const PREVIEW_TOLERANCE: f64 = 0.05;

/// 邊界線的取樣數：沿 u 取 64 段、沿 v 取 32 段。
const EDGE_SEGS_U: usize = 64;
const EDGE_SEGS_V: usize = 32;

fn homogeneous(p: Vec3, w: f64) -> Point4<f64> {
    Point4::new(p[0] * w, p[1] * w, p[2] * w, w)
}

fn to_curve(c: &NurbsCurveData) -> Result<NurbsCurve3D<f64>, String> {
    c.validate()?;
    let pts: Vec<Point4<f64>> = c.points.iter().zip(&c.weights).map(|(p, w)| homogeneous(*p, *w)).collect();
    NurbsCurve3D::<f64>::try_new(c.degree as usize, pts, c.knots.clone()).map_err(|e| format!("曲線資料不正確：{e}"))
}

fn to_surface(s: &NurbsSurfaceData) -> Result<NurbsSurface3D<f64>, String> {
    // curvo 的 new 不做任何檢查，所以一定要先驗
    s.validate()?;
    let (nu, nv) = (s.count_u as usize, s.count_v as usize);
    let cps: Vec<Vec<Point4<f64>>> = (0..nu)
        .map(|i| (0..nv).map(|j| homogeneous(s.point(i, j), s.weights[i * nv + j])).collect())
        .collect();
    Ok(NurbsSurface3D::<f64>::new(s.degree_u as usize, s.degree_v as usize, s.knots_u.clone(), s.knots_v.clone(), cps))
}

fn from_surface(s: &NurbsSurface3D<f64>) -> Result<NurbsSurfaceData, String> {
    let cps = s.control_points();
    let (nu, nv) = (cps.len(), cps.first().map_or(0, Vec::len));
    let mut points = Vec::with_capacity(nu * nv);
    let mut weights = Vec::with_capacity(nu * nv);
    for row in cps {
        for p in row {
            let w = p[3];
            points.push([p[0] / w, p[1] / w, p[2] / w]);
            weights.push(w);
        }
    }
    let out = NurbsSurfaceData {
        degree_u: s.u_degree() as u32,
        degree_v: s.v_degree() as u32,
        knots_u: s.u_knots().to_vec(),
        knots_v: s.v_knots().to_vec(),
        count_u: nu as u32,
        count_v: nv as u32,
        points,
        weights,
    };
    out.validate()?;
    Ok(out)
}

/// 交換 u、v 兩個方向（次數、節點、控制點數、控制點排列）。
/// curvo 的旋轉曲面 u 是繞軸方向，和本專案的約定相反，所以旋轉後要套用。
fn transpose(s: NurbsSurfaceData) -> NurbsSurfaceData {
    let (cu, cv) = (s.count_u as usize, s.count_v as usize);
    let mut points = Vec::with_capacity(cu * cv);
    let mut weights = Vec::with_capacity(cu * cv);
    // 新的 (i, j) 來自舊的 (j, i)；新的 count_v 是 cu
    for i in 0..cv {
        for j in 0..cu {
            points.push(s.points[j * cv + i]);
            weights.push(s.weights[j * cv + i]);
        }
    }
    NurbsSurfaceData {
        degree_u: s.degree_v,
        degree_v: s.degree_u,
        knots_u: s.knots_v,
        knots_v: s.knots_u,
        count_u: s.count_v,
        count_v: s.count_u,
        points,
        weights,
    }
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn chord(c: &NurbsCurveData) -> Vec3 {
    let (a, b) = (c.points[0], c.points[c.points.len() - 1]);
    [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
}

fn dist(a: Vec3, b: Vec3) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// 放樣：依序通過各斷面。斷面方向不一致時，第 k 條會翻轉到和前一條同向；封閉斷面的起點也會轉到和前一條對齊，避免扭轉。
pub fn loft(sections: &[NurbsCurveData]) -> Result<NurbsSurfaceData, String> {
    if sections.len() < 2 {
        return Err("放樣需要至少兩個斷面".into());
    }
    let closed = sections[0].is_closed();
    if sections.iter().any(|s| s.is_closed() != closed) {
        return Err("斷面必須全部封閉或全部開放".into());
    }
    let mut aligned: Vec<NurbsCurveData> = Vec::with_capacity(sections.len());
    aligned.push(sections[0].clone());
    for s in &sections[1..] {
        let prev = &aligned[aligned.len() - 1];
        let flip = if closed {
            dot(loop_normal(&prev.points), loop_normal(&s.points)) < 0.0
        } else {
            dot(chord(prev), chord(s)) < 0.0
        };
        let oriented = if flip { s.reversed() } else { s.clone() };
        // 封閉斷面方向一致後，還要把起點轉到和前一條對齊的位置：矩形起點在左下角、圓預設起點在正東時，
        // 不處理的話四個角會對到錯的圓弧，曲面整個扭轉。開放斷面沒有起點問題
        let oriented = if closed { oriented.aligned_start_to(prev)? } else { oriented };
        aligned.push(oriented);
    }
    // 斷面次數不同時（例如圓弧二次、多邊形一次）先在 geom 升到同一次數。curvo 內建的升次會讓節點向量
    // 多出一個值，之後的節點排序檢查就失敗（「Knots to insert are not in order」），所以不交給它做
    let max_degree = aligned.iter().map(|s| s.degree).max().unwrap_or(1);
    let elevated = aligned.iter().map(|s| s.elevated(max_degree)).collect::<Result<Vec<_>, _>>()?;
    let degree_v = (sections.len() - 1).min(3);
    let curves = elevated.iter().map(to_curve).collect::<Result<Vec<_>, _>>()?;
    let surface = NurbsSurface3D::<f64>::try_loft(&curves, Some(degree_v)).map_err(|e| format!("放樣失敗：{e}"))?;
    from_surface(&surface)
}

/// 旋轉：斷面繞過 `center`、方向為 `axis` 的軸旋轉 `angle_deg` 度（0 < 角度 ≤ 360）。
pub fn revolve(profile: &NurbsCurveData, center: Vec3, axis: Vec3, angle_deg: f64) -> Result<NurbsSurfaceData, String> {
    if !(angle_deg > 0.0 && angle_deg <= 360.0) {
        return Err("旋轉角度必須大於 0 且不超過 360 度".into());
    }
    if dot(axis, axis).sqrt() <= 1e-9 {
        return Err("旋轉軸長度必須大於零".into());
    }
    let curve = to_curve(profile)?;
    let c = Point3::new(center[0], center[1], center[2]);
    let a = Vector3::new(axis[0], axis[1], axis[2]);
    let surface = NurbsSurface3D::<f64>::try_revolve(&curve, &c, &a, angle_deg.to_radians())
        .map_err(|e| format!("旋轉曲面失敗：{e}"))?;
    let out = from_surface(&surface).map_err(|e| format!("旋轉曲面失敗：{e}"))?;
    Ok(transpose(out))
}

/// 掃掠：斷面沿路徑移動。
///
/// curvo 的掃掠不會把斷面放到路徑起點，而是把斷面座標乘上路徑起點的框架（繞起點旋轉，
/// 見 `docs/nurbs-spike.md` 第 2 節）。這裡先把斷面換算到起點框架的座標，讓第一個斷面
/// 正好停在使用者畫的位置，之後的斷面依路徑的相對移動而移動。
pub fn sweep(profile: &NurbsCurveData, path: &NurbsCurveData) -> Result<NurbsSurfaceData, String> {
    let rail = to_curve(path)?;
    let len = rail.try_length().map_err(|e| format!("掃掠失敗：{e}"))?;
    if !(len > 1e-9) {
        return Err("掃掠路徑長度必須大於零".into());
    }
    let p = to_curve(profile)?;
    let (t0, _) = rail.knots_domain();
    let frames = rail.compute_frenet_frames(&[t0]);
    let start = frames.first().ok_or("掃掠失敗：無法計算路徑起點的框架")?;
    let inv: Matrix4<f64> = start.matrix().inverse().into();
    let local = p.transformed(&inv);
    let surface = NurbsSurface3D::<f64>::try_sweep(&local, &rail, None).map_err(|e| format!("掃掠失敗：{e}"))?;
    from_surface(&surface)
}

/// 網格化：`tolerance` 是法向公差（弧度換算後的 L2 容差）。
pub fn tessellate(surface: &NurbsSurfaceData, tolerance: f64) -> Result<DisplayMesh, String> {
    let s = to_surface(surface)?;
    // 只靠法向公差時，整圓這類首尾法向相同的面會完全不細分，所以要給最小細分數
    let opts: AdaptiveTessellationOptions<f64> = AdaptiveTessellationOptions::default()
        .with_norm_tolerance(tolerance)
        .with_min_divs_u((surface.count_u as usize * 2).clamp(16, 128))
        .with_min_divs_v((surface.count_v as usize * 2).clamp(4, 128));
    let t = s.tessellate(Some(opts));

    let pts = t.points();
    let nrm = t.normals();
    let mut positions: Vec<f32> = Vec::with_capacity(pts.len() * 3);
    let mut normals: Vec<f32> = Vec::with_capacity(pts.len() * 3);
    let mut bb_min = [f64::MAX; 3];
    let mut bb_max = [f64::MIN; 3];
    for (k, p) in pts.iter().enumerate() {
        let xyz = [p.x, p.y, p.z];
        if xyz.iter().any(|v| !v.is_finite()) {
            return Err("曲面網格化失敗".into());
        }
        for c in 0..3 {
            bb_min[c] = bb_min[c].min(xyz[c]);
            bb_max[c] = bb_max[c].max(xyz[c]);
            positions.push(xyz[c] as f32);
        }
        let n = nrm.get(k).map(|n| [n.x, n.y, n.z]).unwrap_or([0.0; 3]);
        let len = dot(n, n).sqrt();
        let n = if len.is_finite() && len > 1e-12 { [n[0] / len, n[1] / len, n[2] / len] } else { [0.0, 0.0, 1.0] };
        normals.extend(n.iter().map(|v| *v as f32));
    }
    let mut indices: Vec<u32> = Vec::with_capacity(t.faces().len() * 3);
    for f in t.faces() {
        indices.extend(f.iter().map(|&i| i as u32));
    }
    let tris = indices.len() / 3;
    if tris == 0 || positions.is_empty() {
        return Err("曲面網格化失敗".into());
    }

    let mut edges: Vec<f32> = Vec::new();
    let mut edge_ranges: Vec<FaceRange> = Vec::new();
    let (u0, u1) = surface.domain_u();
    let (v0, v1) = surface.domain_v();
    let mut boundaries: Vec<Vec<Vec3>> = Vec::with_capacity(4);
    let along_u = |v: f64| -> Vec<Vec3> {
        (0..=EDGE_SEGS_U).map(|k| surface.eval(u0 + (u1 - u0) * k as f64 / EDGE_SEGS_U as f64, v)).collect()
    };
    let along_v = |u: f64| -> Vec<Vec3> {
        (0..=EDGE_SEGS_V).map(|k| surface.eval(u, v0 + (v1 - v0) * k as f64 / EDGE_SEGS_V as f64)).collect()
    };
    boundaries.push(along_u(v0));
    if !surface.is_closed_v() {
        boundaries.push(along_u(v1));
    }
    boundaries.push(along_v(u0));
    if !surface.is_closed_u() {
        boundaries.push(along_v(u1));
    }
    for line in &boundaries {
        let start = (edges.len() / 6) as u32;
        let mut count = 0u32;
        for w in line.windows(2) {
            if dist(w[0], w[1]) <= 1e-12 {
                continue;
            }
            edges.extend(w[0].iter().map(|v| *v as f32));
            edges.extend(w[1].iter().map(|v| *v as f32));
            count += 1;
        }
        if count > 0 {
            edge_ranges.push(FaceRange { start, count });
        }
    }

    Ok(DisplayMesh {
        positions,
        normals,
        uv: Vec::new(),
        indices,
        faces: vec![FaceRange { start: 0, count: tris as u32 }],
        edges,
        edge_ranges,
        volume: 0.0,
        bbox: BBox { min: bb_min, max: bb_max },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::SketchEntity;

    fn line(a: [f64; 2], b: [f64; 2]) -> SketchEntity {
        SketchEntity::Line { id: "l".into(), a, b }
    }

    fn at_z(mut c: NurbsCurveData, z: f64) -> NurbsCurveData {
        for p in &mut c.points {
            p[2] = z;
        }
        c
    }

    /// 草圖 5 的三角形（局部座標，和 放樣TEST.d123 相同）
    fn triangle_at(z: f64) -> NurbsCurveData {
        let ents = [line([-10.0, 0.0], [-9.0, 3.0]), line([-9.0, 3.0], [-6.0, -2.0]), line([-6.0, -2.0], [-10.0, 0.0])];
        at_z(NurbsCurveData::from_profile_entities(&ents).unwrap(), z)
    }

    /// 草圖 1 的圓（半徑 4，中心在草圖原點）
    fn circle_at(z: f64) -> NurbsCurveData {
        at_z(NurbsCurveData::from_entity(&SketchEntity::Circle { id: "c".into(), c: [0.0, 0.0], r: 4.0 }).unwrap(), z)
    }

    /// 矩形 5×5（和 矩形面 1 相同）
    fn rect_at(z: f64) -> NurbsCurveData {
        let ents = [line([-2.5, -2.5], [2.5, -2.5]), line([2.5, -2.5], [2.5, 2.5]), line([2.5, 2.5], [-2.5, 2.5]), line([-2.5, 2.5], [-2.5, -2.5])];
        at_z(NurbsCurveData::from_profile_entities(&ents).unwrap(), z)
    }

    /// 放樣曲面在 v 這條邊上，每一點到 z 軸的距離都是 r（圓斷面）
    fn ring_radius_at(s: &NurbsSurfaceData, v: f64, r: f64) -> bool {
        let (u0, u1) = s.domain_u();
        (0..=40).all(|i| {
            let q = s.eval(u0 + (u1 - u0) * i as f64 / 40.0, v);
            ((q[0] * q[0] + q[1] * q[1]).sqrt() - r).abs() < 1e-6
        })
    }

    /// 放樣曲面在 v 這條邊上，每一點的 z 都是 z0（平面斷面）
    fn all_z_at(s: &NurbsSurfaceData, v: f64, z0: f64) -> bool {
        let (u0, u1) = s.domain_u();
        (0..=40).all(|i| (s.eval(u0 + (u1 - u0) * i as f64 / 40.0, v)[2] - z0).abs() < 1e-6)
    }

    #[test]
    fn loft_circle_and_triangle_in_either_order() {
        // 放樣TEST.d123 的紅圈組合：圓在前、三角形在前兩種順序都要成功
        for (first_is_circle, secs) in [(true, vec![circle_at(0.0), triangle_at(13.0)]), (false, vec![triangle_at(13.0), circle_at(0.0)])] {
            let s = loft(&secs).expect("圓與三角形放樣");
            s.validate().unwrap();
            assert_eq!(s.degree_u, 2, "圓是二次，三角形升到二次");
            assert_eq!(s.degree_v, 1, "兩張斷面沿 v 是一次");
            let (v0, v1) = s.domain_v();
            let (v_circle, v_tri) = if first_is_circle { (v0, v1) } else { (v1, v0) };
            assert!(ring_radius_at(&s, v_circle, 4.0), "圓的那一端要是半徑 4 的圓");
            assert!(all_z_at(&s, v_tri, 13.0), "三角形的那一端在 z = 13");
        }
    }

    #[test]
    fn loft_three_sections_of_mixed_kinds() {
        // 放樣成形不限兩張斷面：圓、三角形、矩形三張
        let secs = [circle_at(0.0), triangle_at(10.0), rect_at(20.0)];
        let s = loft(&secs).expect("三張斷面放樣");
        s.validate().unwrap();
        assert_eq!(s.count_v, 3);
        assert_eq!(s.degree_v, 2, "三張斷面沿 v 用二次插值");
        let (v0, v1) = s.domain_v();
        assert!(ring_radius_at(&s, v0, 4.0));
        assert!(all_z_at(&s, v1, 20.0));
    }
}
