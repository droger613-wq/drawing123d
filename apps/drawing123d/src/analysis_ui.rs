//! 剖面顯示／接觸檢查對話框（0.38.1）：剖面入口在「修改」工具列、接觸檢查在「測量/標註」選單，
//! 網頁版與桌面版都可見可用。剖面顯示開啟時，物件網格在 CPU 依
//! 剖面平面裁切（保留平面負側），截面 loop 填色＋描邊，面積周長
//! 數值同步顯示；關閉即恢復完整物件。

use doc::Doc;
use i18n::I18n;
use automation::analysis::{
    ContactClass, ContactPair, SectionReport, plane_distance, section_doc, section_dxf, section_svg,
};
use automation::lint::{LintOptions, lint_doc};
use automation::{Api, Paths};
use eframe::egui::{self, RichText};
use geom::{BBox, DisplayMesh};
use glam::{DMat4, DVec3, Vec3};
use session::SectionEdit;
use std::collections::HashMap;
use viewport_egui::{SketchFillOverlay, ThickLineSegment};

pub(crate) struct AnalysisState {
    pub section_open: bool,
    pub contact_open: bool,
    /// 剖面軸向 0=X、1=Y、2=Z。
    pub section_axis: usize,
    pub section_z: f64,
    /// 是否顯示剖面（裁切物件＋截面填色）。
    pub section_view: bool,
    pub section_result: Option<SectionReport>,
    pub contacts: Option<Vec<ContactPair>>,
    /// flat.id → 裁切後網格在 App.meshes 的 key。
    pub clipped: HashMap<String, String>,
    clipped_sig: String,
    /// 每次重切換新的 key：顯示卡只認 key，同名不會重新上傳。
    clipped_gen: u64,
    pub deviation: crate::deviation_ui::DeviationState,
    /// 存檔剖面清單正在打的名稱；清單變了就重讀（比照樓層清單）。
    pub saved_seen: Vec<doc::SectionView>,
    saved_names: Vec<String>,
}

impl Default for AnalysisState {
    fn default() -> Self {
        Self {
            section_open: false,
            contact_open: false,
            section_axis: 2,
            section_z: 0.0,
            section_view: false,
            section_result: None,
            contacts: None,
            clipped: HashMap::new(),
            clipped_sig: String::new(),
            clipped_gen: 0,
            deviation: Default::default(),
            saved_seen: Vec::new(),
            saved_names: Vec::new(),
        }
    }
}

fn plane_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

#[derive(Clone, Copy)]
struct ClipVert {
    pos: DVec3,
    normal: DVec3,
    uv: [f32; 2],
}

fn lerp_vert(a: ClipVert, b: ClipVert, t: f64) -> ClipVert {
    ClipVert {
        pos: a.pos + (b.pos - a.pos) * t,
        normal: (a.normal + (b.normal - a.normal) * t).normalize_or_zero(),
        uv: [
            a.uv[0] + (b.uv[0] - a.uv[0]) * t as f32,
            a.uv[1] + (b.uv[1] - a.uv[1]) * t as f32,
        ],
    }
}

/// 三角形依平面（axis 座標 <= offset 保留）裁切，回傳多邊形頂點。
fn clip_polygon(poly: &[ClipVert], axis: usize, offset: f64) -> Vec<ClipVert> {
    let mut out: Vec<ClipVert> = Vec::new();
    if poly.is_empty() {
        return out;
    }
    for i in 0..poly.len() {
        let cur = poly[i];
        let prev = poly[(i + poly.len() - 1) % poly.len()];
        let dc = plane_distance(cur.pos[axis], offset);
        let dp = plane_distance(prev.pos[axis], offset);
        if dc <= 0.0 {
            if dp > 0.0 {
                out.push(lerp_vert(prev, cur, dp / (dp - dc)));
            }
            out.push(cur);
        } else if dp <= 0.0 {
            out.push(lerp_vert(prev, cur, dp / (dp - dc)));
        }
    }
    out
}

/// 世界座標裁切網格：保留剖面平面負側。法線以 world 方向變換近似
/// （非均勻縮放時為近似）。
fn clip_mesh(mesh: &DisplayMesh, world: &DMat4, axis: usize, offset: f64) -> DisplayMesh {
    let has_uv = !mesh.uv.is_empty() && mesh.uv.len() * 3 == mesh.positions.len() * 2;
    let vert = |vi: u32| -> Option<ClipVert> {
        let b = vi as usize * 3;
        let p = DVec3::new(
            *mesh.positions.get(b)? as f64,
            *mesh.positions.get(b + 1)? as f64,
            *mesh.positions.get(b + 2)? as f64,
        );
        let n = DVec3::new(
            mesh.normals.get(b).copied().unwrap_or(0.0) as f64,
            mesh.normals.get(b + 1).copied().unwrap_or(0.0) as f64,
            mesh.normals.get(b + 2).copied().unwrap_or(0.0) as f64,
        );
        let uv = if has_uv {
            let u = vi as usize * 2;
            [
                mesh.uv.get(u).copied().unwrap_or(0.0),
                mesh.uv.get(u + 1).copied().unwrap_or(0.0),
            ]
        } else {
            [0.0, 0.0]
        };
        Some(ClipVert {
            pos: world.transform_point3(p),
            normal: world.transform_vector3(n).normalize_or_zero(),
            uv,
        })
    };
    let mut out = DisplayMesh {
        positions: Vec::new(),
        normals: Vec::new(),
        uv: Vec::new(),
        indices: Vec::new(),
        faces: Vec::new(),
        edges: Vec::new(),
        edge_ranges: Vec::new(),
        volume: 0.0,
        bbox: BBox::default(),
    };
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    for tri in mesh.indices.chunks_exact(3) {
        let (Some(a), Some(b), Some(c)) = (vert(tri[0]), vert(tri[1]), vert(tri[2])) else {
            continue;
        };
        // 整片貼在剖面上時，只留朝剖面外的（下方實體的頂面）。
        let flat = [a, b, c].iter().all(|v| plane_distance(v.pos[axis], offset) == 0.0);
        if flat && (a.normal + b.normal + c.normal)[axis] < 0.0 {
            continue;
        }
        let poly = clip_polygon(&[a, b, c], axis, offset);
        if poly.len() < 3 {
            continue;
        }
        let base = (out.positions.len() / 3) as u32;
        for v in &poly {
            out.positions
                .extend([v.pos.x as f32, v.pos.y as f32, v.pos.z as f32]);
            out.normals
                .extend([v.normal.x as f32, v.normal.y as f32, v.normal.z as f32]);
            if has_uv {
                out.uv.extend(v.uv);
            }
            min = min.min(v.pos);
            max = max.max(v.pos);
        }
        for i in 1..poly.len() - 1 {
            out.indices
                .extend([base, base + i as u32, base + i as u32 + 1]);
        }
    }
    for seg in mesh.edges.chunks_exact(6) {
        let a = world.transform_point3(DVec3::new(seg[0] as f64, seg[1] as f64, seg[2] as f64));
        let b = world.transform_point3(DVec3::new(seg[3] as f64, seg[4] as f64, seg[5] as f64));
        let (da, db) = (plane_distance(a[axis], offset), plane_distance(b[axis], offset));
        let (p, q) = if da <= 0.0 && db <= 0.0 {
            (a, b)
        } else if da <= 0.0 {
            (a, a + (b - a) * (da / (da - db)))
        } else if db <= 0.0 {
            (b + (a - b) * (db / (db - da)), b)
        } else {
            continue;
        };
        out.edges.extend([
            p.x as f32, p.y as f32, p.z as f32, q.x as f32, q.y as f32, q.z as f32,
        ]);
    }
    // 整個在剖面另一側的實體不留下貼在平面上的框線。
    if out.indices.is_empty() {
        out.edges.clear();
    }
    if min.x.is_finite() {
        out.bbox = BBox {
            min: [min.x, min.y, min.z],
            max: [max.x, max.y, max.z],
        };
    }
    out
}

/// 簡單多邊形 ear clipping 三角化（截面填色用；洞以深度奇偶排除，
/// 不做橋接，洞的描邊仍會畫出）。
fn ear_clip(pts: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let signed: f64 = (0..n)
        .map(|i| {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let mut idx: Vec<usize> = (0..n).collect();
    if signed < 0.0 {
        idx.reverse();
    }
    let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let mut tris = Vec::new();
    let mut guard = 0usize;
    while idx.len() > 3 {
        guard += 1;
        if guard > n * n * 4 {
            break;
        }
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if cross(a, b, c) <= 1e-12 {
                continue;
            }
            let contains = idx.iter().any(|&j| {
                j != ia
                    && j != ib
                    && j != ic
                    && cross(a, b, pts[j]) > 1e-12
                    && cross(b, c, pts[j]) > 1e-12
                    && cross(c, a, pts[j]) > 1e-12
            });
            if contains {
                continue;
            }
            tris.push([ia, ib, ic]);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        tris.push([idx[0], idx[1], idx[2]]);
    }
    tris
}

fn point_in_loop(p: [f64; 2], pts: &[[f64; 2]]) -> bool {
    let mut inside = false;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}


/// 分析唯讀 core：文件/語系/網格參照＋adapter 先算好的顯示實體清單
/// （id、網格 key、world；爆炸/動畫姿勢在 adapter 蒸餾，分析不碰 anim）。
/// 分析只碰 AnalysisState，裁切網格寫回 App.meshes 走出口。
/// 剖面位置的數字欄：打字中不限制範圍，否則才打第一位就被拉回邊界。
fn position_field(ui: &mut egui::Ui, z: &mut f64, lo: f64, hi: f64) -> egui::Response {
    let field = ui.add(egui::DragValue::new(z).speed(1.0).suffix(" mm"));
    if !field.has_focus() {
        *z = z.clamp(lo, hi);
    }
    field
}

/// 剖面位置的滑桿：只在拖動時改值，不動正在打的數字。
fn position_slider(ui: &mut egui::Ui, z: &mut f64, lo: f64, hi: f64) {
    ui.add(egui::Slider::new(z, lo..=hi).show_value(false).clamping(egui::SliderClamping::Edits));
}

pub(crate) struct AnalysisCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    pub(crate) meshes: &'a HashMap<String, DisplayMesh>,
    pub(crate) flats: Vec<(String, String, DMat4)>,
    /// 正在編輯零件或共用孔：存檔的剖面只能看、不能改（灰顯加原因）。
    pub(crate) editing: bool,
}

pub(crate) enum AnalysisExit {
    SetOk(String),
    SetErr(String),
    InsertMesh(String, DisplayMesh),
    RemoveMesh(String),
    /// 存檔剖面的新增／改名／更新／刪除，走 Command（單筆 Undo）。
    Section(SectionEdit),
}

pub(crate) struct AnalysisCtx<'a> {
    pub(crate) state: &'a mut AnalysisState,
    pub(crate) core: AnalysisCore<'a>,
    pub(crate) exits: &'a mut Vec<AnalysisExit>,
}

impl<'a> AnalysisCtx<'a> {
    fn doc(&self) -> &'a Doc {
        self.core.doc
    }

    fn tr(&self, key: &'a str) -> &'a str {
        self.core.i18n.t(key)
    }
    fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }
    fn set_ok(&mut self, msg: impl Into<String>) {
        self.exits.push(AnalysisExit::SetOk(msg.into()));
    }
    fn set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(AnalysisExit::SetErr(msg.into()));
    }

    fn analysis_run_section(&mut self) {
        let mut api = Api::new(Paths::unrestricted());
        self.state.section_result = Some(section_doc(
            self.doc(),
            &mut api.kernel,
            self.state.section_axis,
            self.state.section_z,
        ));
    }

    /// 場景在剖面軸向的範圍（滑桿範圍用）。
    fn section_axis_range(&self) -> (f64, f64) {
        let axis = self.state.section_axis;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (_, k, world) in &self.core.flats {
            if let Some(mesh) = self.core.meshes.get(k) {
                for cx in [mesh.bbox.min[0], mesh.bbox.max[0]] {
                    for cy in [mesh.bbox.min[1], mesh.bbox.max[1]] {
                        for cz in [mesh.bbox.min[2], mesh.bbox.max[2]] {
                            let w = world
                                .transform_point3(DVec3::new(cx as f64, cy as f64, cz as f64));
                            lo = lo.min(w[axis]);
                            hi = hi.max(w[axis]);
                        }
                    }
                }
            }
        }
        if lo.is_finite() && hi > lo {
            (lo, hi)
        } else {
            (-100.0, 100.0)
        }
    }

    /// 剖面顯示開啟時，參數或場景變了就重算裁切網格與數值。
    // flats 由 adapter 先算：爆炸/動畫姿勢屬 anim 領域，分析只拿
    // （id, key, world）清單；裁切網格經出口寫回 meshes，
    // 同幀 render 看得到，與原版直接 insert 時序一致。
    fn refresh_section_view(&mut self) {
        if !self.state.section_view {
            Self::drop_clipped(self.state, self.exits);
            self.state.clipped_sig.clear();
            return;
        }
        let axis = self.state.section_axis;
        let offset = self.state.section_z;
        let flats = &self.core.flats;
        let mut sig = format!("{axis}:{}:", offset.to_bits());
        for (id, k, w) in flats {
            sig.push_str(&format!("{id}|{k}|{:?};", w.to_cols_array()));
        }
        if sig == self.state.clipped_sig {
            return;
        }
        self.state.clipped_sig = sig;
        Self::drop_clipped(self.state, self.exits);
        self.state.clipped_gen += 1;
        let turn = self.state.clipped_gen;
        for (id, k, world) in flats {
            if let Some(mesh) = self.core.meshes.get(k) {
                let clipped = clip_mesh(mesh, world, axis, offset);
                let ck = format!("section-view:{turn}:{id}");
                self.exits.push(AnalysisExit::InsertMesh(ck.clone(), clipped));
                self.state.clipped.insert(id.clone(), ck);
            }
        }
        self.analysis_run_section();
    }

    fn drop_clipped(state: &mut AnalysisState, exits: &mut Vec<AnalysisExit>) {
        for (_, key) in state.clipped.drain() {
            exits.push(AnalysisExit::RemoveMesh(key));
        }
    }

    fn analysis_export_section(&mut self, ctx: &egui::Context, ext: &'static str) {
        self.analysis_run_section();
        let Some(report) = self.state.section_result.clone() else { return };
        if report.objects.iter().all(|o| o.loops.is_empty()) {
            let m = self.tr("analysis.section_export_empty").to_owned();
            self.set_err(m);
            return;
        }
        let text = if ext == "dxf" { section_dxf(&report) } else { section_svg(&report) };
        let name = format!("section-{}-{:.0}.{ext}", report.axis, report.offset_mm);
        #[cfg(target_arch = "wasm32")]
        {
            let msg = self.tr_args("analysis.section_exported", &[("file", &name)]);
            crate::web::save_bytes(ctx.clone(), name, text.into_bytes(), false, Some(msg));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            let Some(path) = rfd::FileDialog::new()
                .add_filter(ext.to_uppercase(), &[ext])
                .set_file_name(&name)
                .save_file()
            else { return };
            match std::fs::write(&path, text) {
                Ok(()) => {
                    let p = path.display().to_string();
                    let m = self.tr_args("analysis.section_exported", &[("file", &p)]);
                    self.set_ok(m);
                }
                Err(e) => self.set_err(e.to_string()),
            }
        }
    }

    /// 截面填色＋描邊 overlay（build_overlays 呼叫）。
    pub(crate) fn section_overlay(
        state: &AnalysisState,
        fills: &mut Vec<SketchFillOverlay>,
        lines: &mut Vec<ThickLineSegment>,
    ) {
        if !state.section_view {
            return;
        }
        let Some(sec) = &state.section_result else {
            return;
        };
        let axis = state.section_axis;
        let (u, v) = plane_axes(axis);
        let offset = state.section_z;
        let to3 = |p: [f64; 2]| -> Vec3 {
            let mut c = [0.0f64; 3];
            c[axis] = offset;
            c[u] = p[0];
            c[v] = p[1];
            Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32)
        };
        for obj in &sec.objects {
            for (i, lp) in obj.loops.iter().enumerate() {
                if lp.points.len() < 2 {
                    continue;
                }
                let edges = if lp.closed {
                    lp.points.len()
                } else {
                    lp.points.len() - 1
                };
                for w in 0..edges {
                    lines.push(ThickLineSegment {
                        a: to3(lp.points[w]),
                        b: to3(lp.points[(w + 1) % lp.points.len()]),
                        color: [0.92, 0.30, 0.12, 1.0],
                        width_px: 2.6,
                        depth_test: false,
                    });
                }
                if !lp.closed {
                    continue;
                }
                let depth = obj.loops[..i]
                    .iter()
                    .filter(|o| o.closed && point_in_loop(lp.points[0], &o.points))
                    .count();
                if depth % 2 == 1 {
                    continue;
                }
                let mut tris = Vec::new();
                for t in ear_clip(&lp.points) {
                    for &vi in &t {
                        let p = to3(lp.points[vi]);
                        tris.push([p.x, p.y, p.z]);
                    }
                }
                if !tris.is_empty() {
                    fills.push(SketchFillOverlay {
                        tris,
                        color: [0.96, 0.45, 0.16, 0.55],
                    });
                }
            }
        }
    }

    fn analysis_run_contacts(&mut self) {
        let mut api = Api::new(Paths::unrestricted());
        let report = lint_doc(self.doc(), &mut api.kernel, &LintOptions::default());
        self.state.contacts = Some(report.contacts);
    }

    fn contact_class_label(&self, class: ContactClass) -> String {
        let key = match class {
            ContactClass::Intersecting => "analysis.contact_intersecting",
            ContactClass::Contact => "analysis.contact_touching",
            ContactClass::NearGap => "analysis.contact_near_gap",
            ContactClass::Disjoint => "analysis.contact_disjoint",
        };
        self.tr(key).to_owned()
    }

    /// 存檔的剖面清單：儲存目前剖面、點選套用、改名、更新為目前位置、刪除。
    /// 舊入口（軸向、位置、查詢、滑桿、顯示、匯出 SVG／DXF、結果）都在上面不動。
    fn saved_sections_ui(&mut self, ui: &mut egui::Ui) {
        let (title, hint, save, empty, apply, update, update_tip, delete, editing_note) = (
            self.tr("analysis.section_saved").to_owned(),
            self.tr("analysis.section_saved_hint").to_owned(),
            self.tr("analysis.section_save").to_owned(),
            self.tr("analysis.section_saved_empty").to_owned(),
            self.tr("analysis.section_apply").to_owned(),
            self.tr("analysis.section_update").to_owned(),
            self.tr("analysis.section_update_tip").to_owned(),
            self.tr("analysis.section_delete").to_owned(),
            self.tr("analysis.section_saved_editing").to_owned(),
        );
        let editing = self.core.editing;
        let list = self.doc().sections().to_vec();
        if self.state.saved_seen != list {
            self.state.saved_names = list.iter().map(|s| s.name.clone()).collect();
            self.state.saved_seen = list.clone();
        }
        ui.separator();
        ui.label(RichText::new(title).strong());
        ui.label(RichText::new(hint).weak().size(11.5));
        ui.horizontal(|ui| {
            if ui.add_enabled(!editing, egui::Button::new(save)).clicked() {
                let edit = SectionEdit::Add { name: None, axis: self.state.section_axis, offset: self.state.section_z };
                self.exits.push(AnalysisExit::Section(edit));
            }
            if editing {
                ui.label(RichText::new(editing_note).weak().size(11.5));
            }
        });
        if list.is_empty() {
            ui.label(RichText::new(empty).weak().size(11.5));
        }
        for (i, s) in list.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                let at = format!("▶ {} = {:.0} mm", ["X", "Y", "Z"][s.axis], s.offset);
                if ui.button(at).on_hover_text(apply.as_str()).clicked() {
                    self.state.section_axis = s.axis;
                    self.state.section_z = s.offset;
                    self.state.section_view = true;
                    let msg = self.core.i18n.t_args("analysis.section_applied", &[("name", &s.name)]);
                    self.exits.push(AnalysisExit::SetOk(msg));
                }
                let name = egui::TextEdit::singleline(&mut self.state.saved_names[i])
                    .desired_width(110.0)
                    .id_salt(("saved_section", &s.id));
                let field = ui.add_enabled(!editing, name);
                if field.lost_focus() && self.state.saved_names[i] != s.name {
                    let edit = SectionEdit::Rename { id: s.id.clone(), name: self.state.saved_names[i].clone() };
                    self.exits.push(AnalysisExit::Section(edit));
                }
                if ui.add_enabled(!editing, egui::Button::new(update.as_str())).on_hover_text(update_tip.as_str()).clicked() {
                    let edit = SectionEdit::Update {
                        id: s.id.clone(),
                        axis: Some(self.state.section_axis),
                        offset: Some(self.state.section_z),
                    };
                    self.exits.push(AnalysisExit::Section(edit));
                }
                if ui.add_enabled(!editing, egui::Button::new("✕")).on_hover_text(delete.as_str()).clicked() {
                    self.exits.push(AnalysisExit::Section(SectionEdit::Delete { id: s.id.clone() }));
                }
            });
        }
    }

    pub(crate) fn analysis_windows_ui(&mut self, ctx: &egui::Context) {
        if self.state.section_open {
            let mut open = true;
            let mut run = false;
            let title = self.tr("analysis.section").to_owned();
            let axis_label = self.tr("analysis.section_axis").to_owned();
            let z_label = self.tr("analysis.section_z").to_owned();
            let run_label = self.tr("analysis.section_run").to_owned();
            let view_label = self.tr("analysis.section_view").to_owned();
            let svg_label = self.tr("analysis.section_export_svg").to_owned();
            let dxf_label = self.tr("analysis.section_export_dxf").to_owned();
            let mut export: Option<&'static str> = None;
            let (lo, hi) = self.section_axis_range();
            egui::Window::new(title)
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(&axis_label);
                        for (i, label) in ["X", "Y", "Z"].iter().enumerate() {
                            ui.radio_value(&mut self.state.section_axis, i, *label);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(&z_label);
                        position_field(ui, &mut self.state.section_z, lo, hi);
                        if ui.button(&run_label).clicked() {
                            run = true;
                        }
                    });
                    position_slider(ui, &mut self.state.section_z, lo, hi);
                    ui.checkbox(
                        &mut self.state.section_view,
                        &view_label,
                    );
                    ui.horizontal(|ui| {
                        if ui.button(&svg_label).clicked() {
                            export = Some("svg");
                        }
                        if ui.button(&dxf_label).clicked() {
                            export = Some("dxf");
                        }
                    });
                    // CI 定位中：暫時停用
                    let _ = &self.state.saved_seen;
                    if let Some(sec) = &self.state.section_result {
                        ui.label(
                            RichText::new(self.tr_args(
                                "analysis.section_result",
                                &[
                                    ("area", &format!("{:.1}", sec.total_area_mm2)),
                                    ("perimeter", &format!("{:.1}", sec.total_perimeter_mm)),
                                    ("objects", &sec.objects.len().to_string()),
                                ],
                            ))
                            .strong(),
                        );
                        for obj in &sec.objects {
                            ui.label(
                                RichText::new(format!(
                                    "• {}：{:.1} mm² / {:.1} mm",
                                    obj.object_name, obj.area_mm2, obj.perimeter_mm
                                ))
                                .size(12.0),
                            );
                        }
                    }
                });
            if run {
                self.analysis_run_section();
            }
            if let Some(ext) = export {
                self.analysis_export_section(ctx, ext);
            }
            if !open {
                self.state.section_view = false;
            }
            self.state.section_open = open;
        }
        self.refresh_section_view();
        if self.state.contact_open {
            let mut open = true;
            let mut run = false;
            let title = self.tr("analysis.contact_check").to_owned();
            let labels: Vec<String> = self
                .state
                .contacts
                .as_ref()
                .map(|cs| cs.iter().map(|c| self.contact_class_label(c.class)).collect())
                .unwrap_or_default();
            egui::Window::new(title)
                .open(&mut open)
                .resizable(true)
                .default_width(360.0)
                .show(ctx, |ui| {
                    if ui.button(self.tr("analysis.contact_run")).clicked() {
                        run = true;
                    }
                    match &self.state.contacts {
                        None => {
                            ui.label(self.tr("analysis.contact_hint"));
                        }
                        Some(cs) if cs.is_empty() => {
                            ui.label(self.tr("analysis.contact_empty"));
                        }
                        Some(cs) => {
                            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                for (c, label) in cs.iter().zip(labels.iter()) {
                                    let mut line = format!(
                                        "• {} ↔ {}：{}（{:.2} mm）",
                                        c.a_name, c.b_name, label, c.distance_mm
                                    );
                                    if let Some(v) = c.overlap_volume_mm3 {
                                        if v > 0.0 {
                                            line.push_str(&format!(" / {v:.1} mm³"));
                                        }
                                    }
                                    ui.label(RichText::new(line).size(12.0));
                                }
                            });
                        }
                    }
                });
            if run {
                self.analysis_run_contacts();
            }
            self.state.contact_open = open;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_polygon_keeps_negative_side() {
        let tri = [
            ClipVert { pos: DVec3::new(0.0, 0.0, 0.0), normal: DVec3::Z, uv: [0.0, 0.0] },
            ClipVert { pos: DVec3::new(10.0, 0.0, 10.0), normal: DVec3::Z, uv: [1.0, 0.0] },
            ClipVert { pos: DVec3::new(0.0, 10.0, 0.0), normal: DVec3::Z, uv: [0.0, 1.0] },
        ];
        let poly = clip_polygon(&tri, 2, 5.0);
        assert_eq!(poly.len(), 4);
        assert!(poly.iter().all(|v| v.pos.z <= 5.0 + 1e-9));
    }

    #[test]
    fn ear_clip_square_and_concave() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert_eq!(ear_clip(&square).len(), 2);
        let l = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 5.0],
            [5.0, 5.0],
            [5.0, 10.0],
            [0.0, 10.0],
        ];
        assert_eq!(ear_clip(&l).len(), 4);
    }
}

#[cfg(test)]
#[path = "analysis_ui_section_tests.rs"]
mod section_tests;
