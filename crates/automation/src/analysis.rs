//! `section` 剖面查詢與接觸圖分類（0.37.0 分析三項之二；概念參考
//! Sculta 的 section／contact graph，實作自寫，未用其程式碼）。
//!
//! section：指定軸向平面（預設 Z 高度）切過所有可見實體的世界網格，
//! 三角形與平面求交得線段，串成閉合 loop，算面積（巢狀 loop 以
//! 包含奇偶扣洞）與周長。量測來自網格，是近似值。
//!
//! 接觸圖：組裝件兩兩分類 INTERSECTING／CONTACT／NEAR_GAP／DISJOINT，
//! 由 lint 的干涉布林體積＋網格最小距離判定（見 `classify_contact`）。

use crate::args::SectionArgs;
use crate::project;
use crate::topology::round6;
use crate::{Api, ApiError, ApiResult, Code};
use doc::Doc;
use glam::{DMat4, DVec3};
use kernel_api::GeometryKernel;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;

/// 接觸分類（字串即報告值）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ContactClass {
    Intersecting,
    Contact,
    NearGap,
    Disjoint,
}

impl ContactClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Intersecting => "INTERSECTING",
            Self::Contact => "CONTACT",
            Self::NearGap => "NEAR_GAP",
            Self::Disjoint => "DISJOINT",
        }
    }
}

/// 依交集體積與最小距離分類。`volume` 為 None 表示布林無法判定，
/// 此時只看距離（距離 0 視為接觸，不假裝干涉）。
pub fn classify_contact(
    volume: Option<f64>,
    distance: f64,
    contact_tol: f64,
    near_gap: f64,
) -> ContactClass {
    if volume.is_some_and(|v| v > 1e-6) {
        return ContactClass::Intersecting;
    }
    if distance <= contact_tol {
        ContactClass::Contact
    } else if distance <= near_gap {
        ContactClass::NearGap
    } else {
        ContactClass::Disjoint
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ContactPair {
    pub a_id: String,
    pub a_name: String,
    pub b_id: String,
    pub b_name: String,
    pub class: ContactClass,
    /// 網格最小距離（mm，近似）。
    pub distance_mm: f64,
    /// 布林交集體積（mm³）；None＝未跑或無法判定。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlap_volume_mm3: Option<f64>,
}

/// 點到三角形距離。
fn point_tri_distance(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> f64 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return ap.length();
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return bp.length();
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (p - (a + ab * v)).length();
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return cp.length();
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (p - (a + ac * w)).length();
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (p - (b + (c - b) * w)).length();
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (p - (a + ab * v + ac * w)).length()
}

/// 線段到線段距離。
fn seg_seg_distance(p1: DVec3, q1: DVec3, p2: DVec3, q2: DVec3) -> f64 {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (mut s, mut t);
    if a <= 1e-12 && e <= 1e-12 {
        return r.length();
    }
    if a <= 1e-12 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            s = if denom > 1e-12 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
        }
    }
    ((p1 + d1 * s) - (p2 + d2 * t)).length()
}

fn tri_tri_distance(t1: &[DVec3; 3], t2: &[DVec3; 3]) -> f64 {
    let mut best = f64::INFINITY;
    for p in t1 {
        best = best.min(point_tri_distance(*p, t2[0], t2[1], t2[2]));
    }
    for p in t2 {
        best = best.min(point_tri_distance(*p, t1[0], t1[1], t1[2]));
    }
    for i in 0..3 {
        for j in 0..3 {
            best = best.min(seg_seg_distance(
                t1[i],
                t1[(i + 1) % 3],
                t2[j],
                t2[(j + 1) % 3],
            ));
        }
    }
    best
}

/// 兩組世界三角形最小距離（bbox 預篩剪枝；上限截斷只用於分類，
/// 超過 `cap` 直接回 cap 以上的值）。
pub fn mesh_distance(a: &[[DVec3; 3]], b: &[[DVec3; 3]], cap: f64) -> f64 {
    let mut best = f64::INFINITY;
    for ta in a {
        let (amin, amax) = tri_bbox(ta);
        for tb in b {
            let (bmin, bmax) = tri_bbox(tb);
            let gap = (0..3)
                .map(|k| (amin[k] - bmax[k]).max(bmin[k] - amax[k]).max(0.0))
                .fold(0.0f64, |acc, g| acc + g * g)
                .sqrt();
            if gap >= best.min(cap) {
                continue;
            }
            best = best.min(tri_tri_distance(ta, tb));
            if best <= 1e-9 {
                return 0.0;
            }
        }
    }
    best
}

fn tri_bbox(t: &[DVec3; 3]) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in t {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    (min, max)
}

/// 世界座標三角形（與 lint 相同作法）。
pub fn world_triangles(mesh: &geom::DisplayMesh, world: &DMat4) -> Vec<[DVec3; 3]> {
    let mut tris = Vec::with_capacity(mesh.indices.len() / 3);
    for tri in mesh.indices.chunks_exact(3) {
        let mut pts = [DVec3::ZERO; 3];
        let mut ok = true;
        for (k, &vi) in tri.iter().enumerate() {
            let base = vi as usize * 3;
            match (
                mesh.positions.get(base),
                mesh.positions.get(base + 1),
                mesh.positions.get(base + 2),
            ) {
                (Some(&x), Some(&y), Some(&z)) => {
                    pts[k] = world.transform_point3(DVec3::new(x as f64, y as f64, z as f64));
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            tris.push(pts);
        }
    }
    tris
}

#[derive(Clone, Debug, Serialize)]
pub struct SectionLoop {
    /// loop 頂點（平面內 2D 座標，mm；軸向見報告 axis）。
    pub points: Vec<[f64; 2]>,
    pub area_mm2: f64,
    pub perimeter_mm: f64,
    pub closed: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SectionObject {
    pub object_id: String,
    pub object_name: String,
    pub loops: Vec<SectionLoop>,
    /// 扣洞後淨面積。
    pub area_mm2: f64,
    pub perimeter_mm: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SectionReport {
    pub axis: String,
    pub offset_mm: f64,
    pub objects: Vec<SectionObject>,
    pub total_area_mm2: f64,
    pub total_perimeter_mm: f64,
    pub note: &'static str,
}

fn plane_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// 三角形與平面（axis 座標 = offset）交線段（平面內 2D）。
fn tri_section_segment(tri: &[DVec3; 3], axis: usize, offset: f64) -> Option<[[f64; 2]; 2]> {
    let (u, v) = plane_axes(axis);
    let mut pts: Vec<[f64; 2]> = Vec::new();
    for i in 0..3 {
        let a = tri[i];
        let b = tri[(i + 1) % 3];
        let da = a[axis] - offset;
        let db = b[axis] - offset;
        if da.abs() <= 1e-9 {
            pts.push([a[u], a[v]]);
        }
        if da * db < 0.0 {
            let t = da / (da - db);
            let p = a + (b - a) * t;
            pts.push([p[u], p[v]]);
        }
    }
    pts.dedup_by(|x, y| (x[0] - y[0]).abs() < 1e-7 && (x[1] - y[1]).abs() < 1e-7);
    if pts.len() >= 2 {
        // 取相距最遠兩點（共面邊情形可能多點）
        let mut best = (pts[0], pts[1]);
        let mut bd = 0.0;
        for i in 0..pts.len() {
            for j in (i + 1)..pts.len() {
                let d = (pts[i][0] - pts[j][0]).hypot(pts[i][1] - pts[j][1]);
                if d > bd {
                    bd = d;
                    best = (pts[i], pts[j]);
                }
            }
        }
        if bd > 1e-9 {
            return Some([best.0, best.1]);
        }
    }
    None
}

fn key(p: [f64; 2]) -> (i64, i64) {
    ((p[0] * 1e4).round() as i64, (p[1] * 1e4).round() as i64)
}

/// 線段串 loop：端點量化後貪婪接龍。
fn chain_loops(segments: Vec<[[f64; 2]; 2]>) -> Vec<(Vec<[f64; 2]>, bool)> {
    let mut by_start: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, s) in segments.iter().enumerate() {
        by_start.entry(key(s[0])).or_default().push(i);
        by_start.entry(key(s[1])).or_default().push(i);
    }
    let mut used = vec![false; segments.len()];
    let mut loops = Vec::new();
    for start in 0..segments.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut pts = vec![segments[start][0], segments[start][1]];
        loop {
            let tail = *pts.last().unwrap();
            if pts.len() > 2 && key(tail) == key(pts[0]) {
                pts.pop();
                loops.push((pts, true));
                break;
            }
            let next = by_start
                .get(&key(tail))
                .and_then(|cands| cands.iter().copied().find(|&i| !used[i]));
            match next {
                Some(i) => {
                    used[i] = true;
                    let s = segments[i];
                    let other = if key(s[0]) == key(tail) { s[1] } else { s[0] };
                    pts.push(other);
                }
                None => {
                    loops.push((pts, false));
                    break;
                }
            }
        }
    }
    loops
}

fn loop_area_perimeter(pts: &[[f64; 2]], closed: bool) -> (f64, f64) {
    let mut area2 = 0.0;
    let mut per = 0.0;
    let n = pts.len();
    let edges = if closed { n } else { n.saturating_sub(1) };
    for i in 0..edges {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        area2 += a[0] * b[1] - b[0] * a[1];
        per += (a[0] - b[0]).hypot(a[1] - b[1]);
    }
    ((area2 / 2.0).abs(), per)
}

fn point_in_loop(p: [f64; 2], pts: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = pts.len();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// 核心剖面（純函式式：只讀 doc、借 kernel 量測）。GUI 直接呼叫。
pub fn section_doc<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    axis: usize,
    offset: f64,
) -> SectionReport {
    let mut objects = Vec::new();
    let (mut total_area, mut total_per) = (0.0, 0.0);
    for flat in doc.flatten(true) {
        if flat.hidden {
            continue;
        }
        let Ok(out) = kernel.mesh(&flat.geom) else {
            continue;
        };
        let tris = world_triangles(&out.mesh, &flat.world);
        let segments: Vec<[[f64; 2]; 2]> = tris
            .iter()
            .filter_map(|t| tri_section_segment(t, axis, offset))
            .collect();
        if segments.is_empty() {
            continue;
        }
        let raw = chain_loops(segments);
        let mut loops: Vec<SectionLoop> = raw
            .into_iter()
            .map(|(pts, closed)| {
                let (area, per) = loop_area_perimeter(&pts, closed);
                SectionLoop {
                    points: pts
                        .iter()
                        .map(|p| [round6(p[0]), round6(p[1])])
                        .collect(),
                    area_mm2: round6(area),
                    perimeter_mm: round6(per),
                    closed,
                }
            })
            .collect();
        loops.sort_by(|a, b| b.area_mm2.partial_cmp(&a.area_mm2).unwrap());
        // 淨面積：被奇數個較大 loop 包住的是洞，扣掉
        let mut net = 0.0;
        for i in 0..loops.len() {
            if !loops[i].closed || loops[i].points.is_empty() {
                continue;
            }
            let depth = (0..i)
                .filter(|&j| {
                    loops[j].closed && point_in_loop(loops[i].points[0], &loops[j].points)
                })
                .count();
            if depth % 2 == 0 {
                net += loops[i].area_mm2;
            } else {
                net -= loops[i].area_mm2;
            }
        }
        let per: f64 = loops.iter().map(|l| l.perimeter_mm).sum();
        total_area += net;
        total_per += per;
        objects.push(SectionObject {
            object_id: flat.id.to_owned(),
            object_name: flat.name.clone().into_owned(),
            loops,
            area_mm2: round6(net),
            perimeter_mm: round6(per),
        });
    }
    SectionReport {
        axis: ["x", "y", "z"][axis].to_owned(),
        offset_mm: round6(offset),
        objects,
        total_area_mm2: round6(total_area),
        total_perimeter_mm: round6(total_per),
        note: "Section loops and areas are measured from the display mesh (approximate).",
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// 剖面輪廓 SVG（單位 mm；閉合 loop 以 evenodd 填色含孔洞，開放 loop 只描邊）。
pub fn section_svg(report: &SectionReport) -> String {
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for obj in &report.objects {
        for lp in &obj.loops {
            for p in &lp.points {
                for k in 0..2 { min[k] = min[k].min(p[k]); max[k] = max[k].max(p[k]); }
            }
        }
    }
    if !min[0].is_finite() { min = [0.0, 0.0]; max = [1.0, 1.0]; }
    let (w, h) = ((max[0]-min[0]).max(1e-6), (max[1]-min[1]).max(1e-6));
    let mut s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.3}mm\" height=\"{h:.3}mm\" viewBox=\"{:.3} {:.3} {w:.3} {h:.3}\">\n<title>Section {} = {:.3} mm</title>\n", min[0], -max[1], report.axis, report.offset_mm);
    for obj in &report.objects {
        s += &format!("<g id=\"{}\" data-name=\"{}\">\n", xml_escape(&obj.object_id), xml_escape(&obj.object_name));
        let mut d = String::new();
        for lp in obj.loops.iter().filter(|l| l.closed && l.points.len() >= 3) {
            for (i, p) in lp.points.iter().enumerate() {
                d += &format!("{}{:.3} {:.3}", if i == 0 { "M" } else { "L" }, p[0], -p[1]);
            }
            d += "Z";
        }
        if !d.is_empty() {
            s += &format!("<path d=\"{d}\" fill=\"#f27329\" fill-opacity=\"0.55\" fill-rule=\"evenodd\" stroke=\"#c2410c\" stroke-width=\"0.2\"/>\n");
        }
        for lp in obj.loops.iter().filter(|l| !l.closed && l.points.len() >= 2) {
            let pts: Vec<String> = lp.points.iter().map(|p| format!("{:.3},{:.3}", p[0], -p[1])).collect();
            s += &format!("<polyline points=\"{}\" fill=\"none\" stroke=\"#c2410c\" stroke-width=\"0.2\"/>\n", pts.join(" "));
        }
        s += "</g>\n";
    }
    s + "</svg>\n"
}

/// 剖面輪廓 DXF（單位 mm，INSUNITS=4；每物件一圖層，閉合 loop 為閉合 LWPOLYLINE 含孔洞）。
pub fn section_dxf(report: &SectionReport) -> String {
    let mut s = String::from("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
    for obj in &report.objects {
        let layer: String = obj.object_name.chars().map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
        let layer = if layer.is_empty() { "section".to_owned() } else { layer };
        for lp in &obj.loops {
            if lp.points.len() < 2 { continue; }
            s += &format!("0\nLWPOLYLINE\n8\n{layer}\n90\n{}\n70\n{}\n", lp.points.len(), if lp.closed { 1 } else { 0 });
            for p in &lp.points {
                s += &format!("10\n{:.3}\n20\n{:.3}\n", p[0], p[1]);
            }
        }
    }
    s + "0\nENDSEC\n0\nEOF\n"
}

impl Api {
    pub fn section(&mut self, a: &SectionArgs) -> ApiResult {
        let axis = match a.axis.as_deref().unwrap_or("z") {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            other => {
                return Err(ApiError::new(
                    Code::Usage,
                    format!("axis must be x, y or z, got '{other}'"),
                )
                .with_field("axis"))
            }
        };
        if !a.offset.is_finite() {
            return Err(
                ApiError::new(Code::Usage, "offset must be a finite number (mm)")
                    .with_field("offset"),
            );
        }
        let loaded = project::load(&self.paths, &a.file)?;
        let report = section_doc(&loaded.session.doc, &mut self.kernel, axis, a.offset);
        let mut value: Value = serde_json::to_value(&report).map_err(|e| {
            ApiError::new(Code::Internal, format!("section report serialization failed: {e}"))
        })?;
        value["file"] = json!(loaded.path.display().to_string());
        if let Some(out) = &a.out {
            let path = self.paths.output(out, &["svg", "dxf"], a.force)?;
            let text = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dxf")) {
                section_dxf(&report)
            } else {
                section_svg(&report)
            };
            std::fs::write(&path, text).map_err(|e| {
                ApiError::new(Code::Internal, format!("write section export failed: {e}"))
            })?;
            value["out"] = json!(path.display().to_string());
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_contact_four_classes() {
        assert_eq!(
            classify_contact(Some(10.0), 0.0, 0.01, 1.0),
            ContactClass::Intersecting
        );
        assert_eq!(
            classify_contact(Some(0.0), 0.0, 0.01, 1.0),
            ContactClass::Contact
        );
        assert_eq!(
            classify_contact(None, 0.5, 0.01, 1.0),
            ContactClass::NearGap
        );
        assert_eq!(
            classify_contact(None, 5.0, 0.01, 1.0),
            ContactClass::Disjoint
        );
    }

    #[test]
    fn section_of_box_is_square_loop() {
        // 10mm 立方體 12 三角形，z=5 切面應為 10x10 方形
        let c = [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 0.0),
            DVec3::new(0.0, 10.0, 0.0),
            DVec3::new(0.0, 0.0, 10.0),
            DVec3::new(10.0, 0.0, 10.0),
            DVec3::new(10.0, 10.0, 10.0),
            DVec3::new(0.0, 10.0, 10.0),
        ];
        let faces = [
            [0, 1, 2],
            [0, 2, 3],
            [4, 6, 5],
            [4, 7, 6],
            [0, 4, 5],
            [0, 5, 1],
            [1, 5, 6],
            [1, 6, 2],
            [2, 6, 7],
            [2, 7, 3],
            [3, 7, 4],
            [3, 4, 0],
        ];
        let tris: Vec<[DVec3; 3]> = faces
            .iter()
            .map(|f| [c[f[0]], c[f[1]], c[f[2]]])
            .collect();
        let segments: Vec<_> = tris
            .iter()
            .filter_map(|t| tri_section_segment(t, 2, 5.0))
            .collect();
        let loops = chain_loops(segments);
        assert_eq!(loops.len(), 1, "{loops:?}");
        let (pts, closed) = &loops[0];
        assert!(*closed);
        let (area, per) = loop_area_perimeter(pts, true);
        assert!((area - 100.0).abs() < 1e-6, "area={area}");
        assert!((per - 40.0).abs() < 1e-6, "per={per}");
    }

    #[test]
    fn section_svg_dxf_contain_loops_and_holes() {
        let report = SectionReport {
            axis: "z".into(), offset_mm: 5.0,
            objects: vec![SectionObject {
                object_id: "a".into(), object_name: "box 1".into(),
                loops: vec![
                    SectionLoop { points: vec![[0.0,0.0],[10.0,0.0],[10.0,10.0],[0.0,10.0]], area_mm2: 100.0, perimeter_mm: 40.0, closed: true },
                    SectionLoop { points: vec![[3.0,3.0],[6.0,3.0],[6.0,6.0],[3.0,6.0]], area_mm2: 9.0, perimeter_mm: 12.0, closed: true },
                ],
                area_mm2: 91.0, perimeter_mm: 52.0,
            }],
            total_area_mm2: 91.0, total_perimeter_mm: 52.0, note: "",
        };
        let svg = section_svg(&report);
        assert!(svg.contains("10.000mm") && svg.contains("evenodd") && svg.matches('M').count() >= 2, "{svg}");
        let dxf = section_dxf(&report);
        assert!(dxf.contains("$INSUNITS") && dxf.matches("LWPOLYLINE").count() == 2 && dxf.contains("box_1") && dxf.ends_with("EOF\n"), "{dxf}");
    }

    #[test]
    fn mesh_distance_between_apart_triangles() {
        let a = [[
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(0.0, 10.0, 0.0),
        ]];
        let b = [[
            DVec3::new(0.0, 0.0, 3.0),
            DVec3::new(10.0, 0.0, 3.0),
            DVec3::new(0.0, 10.0, 3.0),
        ]];
        assert!((mesh_distance(&a, &b, 10.0) - 3.0).abs() < 1e-9);
    }
}
