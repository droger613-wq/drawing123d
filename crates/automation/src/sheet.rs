//! 圖紙組裝：把一張存檔圖紙（`doc::Sheet`）的每個視圖畫到紙上座標（mm，
//! 原點在紙的左下角），產出 `geom::sheet::SheetContent`，再由它輸出 SVG／DXF／PDF。
//!
//! - 立面：全部可見實體正交投影（隱藏線開），縮放 `1/scale_den` 平移到
//!   視圖位置（視圖左下角）。
//! - 平面：剖高＝樓層地面＋1200；剖面 loop 填色，剖高以下的部分往下
//!   投影（先把世界三角形與邊裁切到剖高以下再投影）。
//! - 剖面：引用存檔剖面的軸向與位置；loop 填色，保留側（剖面後方）
//!   裁切後往剖面方向投影。
//!
//! 平面／剖面的填色與投影對齊：投影線的紙上座標是
//! `pos + (p + origin - common) / scale`，loop 是
//! `pos + (q - common) / scale`，其中 `origin` 是投影座標原點
//! （`Projected2d::origin`，投影線已平移掉它），`q` 是 loop 換到投影
//! 座標系的點，`common` 是兩者左下角的共同原點（投影原點與 loop
//! 最小角逐軸取小），所以整個視圖的左下角落在 `pos`。

use crate::Kernel;
use doc::{Doc, Paper, Sheet, SheetDir, SheetView, SheetViewKind};
use geom::sheet::{SheetContent, TextAlign};
use geom::view2d::{project_view_2d, ProjectOpts, Projected2d, ViewSolid};
use geom::DisplayMesh;
use glam::DVec3;
use kernel_api::GeometryKernel;

/// 圖框邊距（mm）。
const MARGIN: f64 = 10.0;
/// 標題欄寬／高（mm），貼齊圖框右下角。
const TITLE_W: f64 = 110.0;
const TITLE_H: f64 = 18.0;
/// 平面剖高：樓層地面往上多少（mm）。
const PLAN_CUT: f64 = 1200.0;
/// 相機距離（正交投影只看方向，距離不影響紙上座標）。
const CAM_DIST: f64 = 100_000.0;
const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// 一個可見實體的網格與世界矩陣。
struct Solid {
    mesh: DisplayMesh,
    world: glam::DMat4,
}

/// 全部可見實體；網格算不出來的跳過該實體（比照 `section_doc`）。
fn solids(doc: &Doc, kernel: &mut Kernel) -> Vec<Solid> {
    let mut out = Vec::new();
    for flat in doc.flatten(true) {
        if flat.hidden {
            continue;
        }
        if let Ok(mesh) = kernel.mesh(&flat.geom) {
            out.push(Solid { mesh: mesh.mesh, world: flat.world });
        }
    }
    out
}

/// 比例分母的文字：50 → "50"，2.5 → "2.5"。
fn format_den(den: f64) -> String {
    if den.fract() == 0.0 {
        format!("{}", den as i64)
    } else {
        format!("{den:.3}").trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

fn check_scale(den: f64) -> Result<f64, String> {
    if den.is_finite() && den > 0.0 {
        Ok(den)
    } else {
        Err("圖紙比例分母必須大於 0".into())
    }
}

fn rect(content: &mut SheetContent, layer: &str, x0: f64, y0: f64, x1: f64, y1: f64) {
    content.line(layer, vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]], true, false);
}

/// 圖框與右下角標題欄（標題、副標題、紙張與比例）。
fn frame_and_title(content: &mut SheetContent, sheet: &Sheet) {
    let [w, h] = sheet.paper.size_mm(sheet.landscape);
    rect(content, "frame", MARGIN, MARGIN, w - MARGIN, h - MARGIN);
    let (x1, y0) = (w - MARGIN, MARGIN);
    let (x0, y1) = (x1 - TITLE_W, y0 + TITLE_H);
    rect(content, "title", x0, y0, x1, y1);
    // 內線：右邊一格放紙張／比例，左邊上下分標題與副標題。
    let split_x = x1 - 35.0;
    let split_y = y0 + TITLE_H / 2.0;
    content.line("title", vec![[split_x, y0], [split_x, y1]], false, false);
    content.line("title", vec![[x0, split_y], [split_x, split_y]], false, false);
    let title = if sheet.title.trim().is_empty() { sheet.name.as_str() } else { sheet.title.as_str() };
    content.text("title", [x0 + 3.0, split_y + 2.5], 5.0, title.to_owned(), TextAlign::Start);
    if !sheet.subtitle.trim().is_empty() {
        content.text("title", [x0 + 3.0, y0 + 2.5], 3.5, sheet.subtitle.clone(), TextAlign::Start);
    }
    let paper_scale = format!("{} 1:{}", sheet.paper.label(), format_den(sheet.scale_den));
    content.text("title", [x1 - 3.0, y0 + 2.5], 4.0, paper_scale, TextAlign::End);
}

/// 組裝一張圖紙的全部內容（圖框、標題欄與每個視圖）。
pub fn sheet_content(doc: &Doc, kernel: &mut Kernel, sheet: &Sheet) -> Result<SheetContent, String> {
    check_scale(sheet.scale_den)?;
    let mut content = SheetContent::new(sheet.paper.size_mm(sheet.landscape));
    frame_and_title(&mut content, sheet);
    let solids = solids(doc, kernel);
    for view in &sheet.views {
        add_view(&mut content, doc, kernel, &solids, sheet, view)?;
    }
    for dim in &sheet.dims {
        let Some(view) = sheet.views.iter().find(|v| v.id == dim.view_id) else { continue };
        let scale = check_scale(view.scale_den.unwrap_or(sheet.scale_den))?;
        let at = |p: [f64; 2]| [view.pos[0] + p[0], view.pos[1] + p[1]];
        let len = (dim.b[0] - dim.a[0]).hypot(dim.b[1] - dim.a[1]) * scale;
        content.dim("dim", at(dim.a), at(dim.b), dim.offset, format_den((len * 10.0).round() / 10.0));
    }
    Ok(content)
}

/// 組裝並輸出 SVG 字串（紙張尺寸以 mm 宣告）。
pub fn sheet_svg(doc: &Doc, kernel: &mut Kernel, sheet: &Sheet) -> Result<String, String> {
    Ok(sheet_content(doc, kernel, sheet)?.to_svg())
}

/// 組裝並輸出 DXF 字串（單位 mm、紙上座標 1:1，圖層對應標記）。
pub fn sheet_dxf(doc: &Doc, kernel: &mut Kernel, sheet: &Sheet) -> Result<String, String> {
    Ok(sheet_content(doc, kernel, sheet)?.to_dxf())
}

/// 組裝並輸出 PDF 位元組（紙張尺寸 1:1，中文可選取／搜尋）。
/// 字型用與 3D 文字同一份內建思源黑體 TC，不再內嵌第二份。
pub fn sheet_pdf(doc: &Doc, kernel: &mut Kernel, sheet: &Sheet) -> Result<Vec<u8>, String> {
    sheet_content(doc, kernel, sheet)?.to_pdf(crate::ops::extra::FONT)
}

fn add_view(
    content: &mut SheetContent,
    doc: &Doc,
    kernel: &mut Kernel,
    solids: &[Solid],
    sheet: &Sheet,
    view: &SheetView,
) -> Result<(), String> {
    let scale = check_scale(view.scale_den.unwrap_or(sheet.scale_den))?;
    let label = match &view.kind {
        SheetViewKind::Plan { storey_id } => {
            plan_view(content, doc, kernel, solids, view.pos, scale, storey_id.as_deref())?;
            "平面".to_owned()
        }
        SheetViewKind::Elevation { dir } => {
            let (cam, up) = elevation_camera(*dir);
            let proj = project(solids, cam, up);
            emit_projection(content, &proj, view.pos, scale, proj.origin);
            let side = match dir {
                SheetDir::Front => "前",
                SheetDir::Back => "後",
                SheetDir::Left => "左",
                SheetDir::Right => "右",
            };
            format!("立面（{side}）")
        }
        SheetViewKind::Section { section_id } => section_view(content, doc, kernel, solids, view.pos, scale, section_id)?,
    };
    content.text("label", [view.pos[0], view.pos[1] - 4.0], 3.5, label, TextAlign::Start);
    Ok(())
}

/// 平面：剖高以下往下投影＋剖面 loop 填色。
fn plan_view(
    content: &mut SheetContent,
    doc: &Doc,
    kernel: &mut Kernel,
    solids: &[Solid],
    pos: [f64; 2],
    scale: f64,
    storey_id: Option<&str>,
) -> Result<(), String> {
    let storeys = doc.storeys();
    let floor = match storey_id {
        Some(id) => {
            let i = storeys
                .list()
                .iter()
                .position(|s| s.id == id)
                .ok_or_else(|| "圖紙平面引用的樓層不存在".to_owned())?;
            storeys.floor(i)
        }
        None => storeys.work_z(),
    };
    let cut = floor + PLAN_CUT;
    let report = crate::analysis::section_doc(doc, kernel, 2, cut);
    // section_doc 的 loop 座標就是平面 (x, y)，與從上往下看的投影同座標系。
    let loops = report_loops(&report, |p| p);
    let clipped = clipped_meshes(solids, 2, cut, true);
    let proj = project_clipped(&clipped, [0.0, 0.0, CAM_DIST], [0.0, 1.0, 0.0]);
    emit_cut_view(content, &proj, &loops, pos, scale);
    Ok(())
}

/// 剖面：引用存檔剖面，loop 填色＋保留側（剖面後方）投影。
/// 回傳視圖標籤（剖面名稱）。
fn section_view(
    content: &mut SheetContent,
    doc: &Doc,
    kernel: &mut Kernel,
    solids: &[Solid],
    pos: [f64; 2],
    scale: f64,
    section_id: &str,
) -> Result<String, String> {
    let section = doc
        .sections()
        .iter()
        .find(|s| s.id == section_id)
        .ok_or_else(|| "圖紙剖面引用的剖面不存在".to_owned())?;
    let (axis, offset) = (section.axis, section.offset);
    let report = crate::analysis::section_doc(doc, kernel, axis, offset);
    // loop 座標換到投影座標：z 剖面 (x,y)、y 剖面 (x,z)、x 剖面 (-y,z)。
    // section_doc 的 loop 點依軸向是 (y,z)／(x,z)／(x,y)。
    let loops = report_loops(&report, |p| if axis == 0 { [-p[0], p[1]] } else { p });
    // 保留側與看的方向：z 保留 z<=offset 從上看（up +Y）；
    // y 保留 y>=offset 從 -Y 看、x 保留 x>=offset 從 -X 看（up +Z）。
    let (keep_le, cam, up) = match axis {
        0 => (false, [-CAM_DIST, 0.0, 0.0], [0.0, 0.0, 1.0]),
        1 => (false, [0.0, -CAM_DIST, 0.0], [0.0, 0.0, 1.0]),
        _ => (true, [0.0, 0.0, CAM_DIST], [0.0, 1.0, 0.0]),
    };
    let clipped = clipped_meshes(solids, axis, offset, keep_le);
    let proj = project_clipped(&clipped, cam, up);
    emit_cut_view(content, &proj, &loops, pos, scale);
    Ok(section.name.clone())
}

/// 立面相機：front 從 -Y 看、back 從 +Y、left 從 -X、right 從 +X，up +Z。
fn elevation_camera(dir: SheetDir) -> ([f64; 3], [f64; 3]) {
    let cam = match dir {
        SheetDir::Front => [0.0, -CAM_DIST, 0.0],
        SheetDir::Back => [0.0, CAM_DIST, 0.0],
        SheetDir::Left => [-CAM_DIST, 0.0, 0.0],
        SheetDir::Right => [CAM_DIST, 0.0, 0.0],
    };
    (cam, [0.0, 0.0, 1.0])
}

fn project_opts() -> ProjectOpts {
    ProjectOpts { perspective: Some(false), include_hidden: true }
}

/// 全部實體（原網格＋世界矩陣）正交投影，看向原點。
fn project(solids: &[Solid], cam: [f64; 3], up: [f64; 3]) -> Projected2d {
    let view: Vec<ViewSolid> = solids
        .iter()
        .map(|s| ViewSolid { mesh: &s.mesh, world: s.world.to_cols_array() })
        .collect();
    project_view_2d(&view, &[], cam, [0.0; 3], up, project_opts())
}

/// 裁切後的世界座標網格（identity world）正交投影，看向原點。
fn project_clipped(meshes: &[DisplayMesh], cam: [f64; 3], up: [f64; 3]) -> Projected2d {
    let view: Vec<ViewSolid> = meshes.iter().map(|mesh| ViewSolid { mesh, world: IDENTITY }).collect();
    project_view_2d(&view, &[], cam, [0.0; 3], up, project_opts())
}

/// 一個物件的剖面 loop（已換到投影座標）：閉合的填色、開放的只描邊。
struct ObjectLoops {
    closed: Vec<Vec<[f64; 2]>>,
    open: Vec<Vec<[f64; 2]>>,
}

fn report_loops(
    report: &crate::analysis::SectionReport,
    to_proj: impl Fn([f64; 2]) -> [f64; 2],
) -> Vec<ObjectLoops> {
    report
        .objects
        .iter()
        .map(|obj| {
            let mut loops = ObjectLoops { closed: Vec::new(), open: Vec::new() };
            for lp in &obj.loops {
                if lp.points.len() < 2 {
                    continue;
                }
                let pts: Vec<[f64; 2]> = lp.points.iter().map(|&p| to_proj(p)).collect();
                if lp.closed && pts.len() >= 3 {
                    loops.closed.push(pts);
                } else {
                    loops.open.push(pts);
                }
            }
            loops
        })
        .collect()
}

/// 平面／剖面共用：投影線與 loop 填色用共同原點對齊後一起上紙。
fn emit_cut_view(
    content: &mut SheetContent,
    proj: &Projected2d,
    loops: &[ObjectLoops],
    pos: [f64; 2],
    scale: f64,
) {
    let mut common = proj.origin;
    let mut any_loop = false;
    for obj in loops {
        for pts in obj.closed.iter().chain(&obj.open) {
            for p in pts {
                if !any_loop {
                    // 沒有投影時共同原點從 loop 開始算，不要被空投影的 [0,0] 拉走。
                    if proj.polylines.is_empty() && proj.hidden_polylines.is_empty() {
                        common = *p;
                    }
                    any_loop = true;
                }
                common[0] = common[0].min(p[0]);
                common[1] = common[1].min(p[1]);
            }
        }
    }
    let to_paper = |p: [f64; 2]| [pos[0] + (p[0] - common[0]) / scale, pos[1] + (p[1] - common[1]) / scale];
    for obj in loops {
        if !obj.closed.is_empty() {
            let filled: Vec<Vec<[f64; 2]>> =
                obj.closed.iter().map(|pts| pts.iter().map(|&p| to_paper(p)).collect()).collect();
            content.fill("section", filled.clone());
            for pts in &filled {
                content.line("section", pts.clone(), true, false);
            }
        }
        for pts in &obj.open {
            let pts: Vec<[f64; 2]> = pts.iter().map(|&p| to_paper(p)).collect();
            content.line("section", pts, false, false);
        }
    }
    emit_projection(content, proj, pos, scale, common);
}

/// 投影線縮放平移到紙上：`pos + (p + origin - common) / scale`。
fn emit_projection(
    content: &mut SheetContent,
    proj: &Projected2d,
    pos: [f64; 2],
    scale: f64,
    common: [f64; 2],
) {
    let to_paper = |p: [f64; 2]| {
        [
            pos[0] + (p[0] + proj.origin[0] - common[0]) / scale,
            pos[1] + (p[1] + proj.origin[1] - common[1]) / scale,
        ]
    };
    for (layer, hidden, lines) in [
        ("visible", false, &proj.polylines),
        ("hidden", true, &proj.hidden_polylines),
    ] {
        for line in lines {
            if line.len() < 2 {
                continue;
            }
            let pts: Vec<[f64; 2]> = line.iter().map(|&p| to_paper(p)).collect();
            content.line(layer, pts, false, hidden);
        }
    }
}

/// 把全部實體的世界三角形與邊裁切到半空間（`axis` 座標 `<= offset`
/// 或 `>= offset`），重建世界座標網格（identity world）供投影。
/// 三角形用 Sutherland 多邊形裁切後扇形剖分；邊段直接裁切。
fn clipped_meshes(solids: &[Solid], axis: usize, offset: f64, keep_le: bool) -> Vec<DisplayMesh> {
    let mut out = Vec::new();
    for solid in solids {
        let mut positions: Vec<f32> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for tri in crate::analysis::world_triangles(&solid.mesh, &solid.world) {
            let poly = clip_polygon(&tri, axis, offset, keep_le);
            if poly.len() < 3 {
                continue;
            }
            let base = (positions.len() / 3) as u32;
            for p in &poly {
                positions.extend([p.x as f32, p.y as f32, p.z as f32]);
            }
            for i in 1..poly.len() - 1 {
                indices.extend([base, base + i as u32, base + i as u32 + 1]);
            }
        }
        let mut edges: Vec<f32> = Vec::new();
        for e in solid.mesh.edges.chunks_exact(6) {
            let a = solid.world.transform_point3(DVec3::new(e[0] as f64, e[1] as f64, e[2] as f64));
            let b = solid.world.transform_point3(DVec3::new(e[3] as f64, e[4] as f64, e[5] as f64));
            if let Some((a, b)) = clip_segment(a, b, axis, offset, keep_le) {
                edges.extend([a.x as f32, a.y as f32, a.z as f32, b.x as f32, b.y as f32, b.z as f32]);
            }
        }
        if positions.is_empty() {
            continue;
        }
        let mut bbox = geom::BBox { min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3] };
        for p in positions.chunks_exact(3) {
            for k in 0..3 {
                bbox.min[k] = bbox.min[k].min(p[k] as f64);
                bbox.max[k] = bbox.max[k].max(p[k] as f64);
            }
        }
        out.push(DisplayMesh {
            positions,
            normals: Vec::new(),
            uv: Vec::new(),
            indices,
            faces: Vec::new(),
            edges,
            edge_ranges: Vec::new(),
            volume: 0.0,
            bbox,
        });
    }
    out
}

fn inside(p: DVec3, axis: usize, offset: f64, keep_le: bool) -> bool {
    if keep_le { p[axis] <= offset + 1e-9 } else { p[axis] >= offset - 1e-9 }
}

/// 線段與裁切平面的交點（呼叫端保證兩端在平面兩側或貼著）。
fn crossing(a: DVec3, b: DVec3, axis: usize, offset: f64) -> DVec3 {
    let d = b[axis] - a[axis];
    if d.abs() < 1e-12 {
        return a;
    }
    a + (b - a) * ((offset - a[axis]) / d)
}

/// Sutherland–Hodgman：多邊形裁切到半空間。
fn clip_polygon(poly: &[DVec3], axis: usize, offset: f64, keep_le: bool) -> Vec<DVec3> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (cur, prev) = (poly[i], poly[(i + poly.len() - 1) % poly.len()]);
        match (inside(prev, axis, offset, keep_le), inside(cur, axis, offset, keep_le)) {
            (true, true) => out.push(cur),
            (true, false) => out.push(crossing(prev, cur, axis, offset)),
            (false, true) => {
                out.push(crossing(prev, cur, axis, offset));
                out.push(cur);
            }
            (false, false) => {}
        }
    }
    out
}

fn clip_segment(
    a: DVec3,
    b: DVec3,
    axis: usize,
    offset: f64,
    keep_le: bool,
) -> Option<(DVec3, DVec3)> {
    match (inside(a, axis, offset, keep_le), inside(b, axis, offset, keep_le)) {
        (true, true) => Some((a, b)),
        (true, false) => Some((a, crossing(a, b, axis, offset))),
        (false, true) => Some((crossing(a, b, axis, offset), b)),
        (false, false) => None,
    }
}

#[cfg(test)]
#[path = "sheet_tests.rs"]
mod tests;
