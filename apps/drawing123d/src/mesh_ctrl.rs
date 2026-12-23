//! 網格轉實體：轉換前檢視網格狀況、背景轉換、轉換後檢視結果（預覽）再套用。
//! 轉換本身在 `drawing123d_engine::mesh_convert`，套用為 `Command::ConvertMeshes`。

use crate::arrange_ctrl::{Arrange, ArrangeCtx, ArrangeExit, ArrangeView};
use crate::chrome::floating_frame;
use crate::panels::movable::{drag_grip, drag_header, moved_pos};
use crate::panels::{hint_text, panel_title};
use crate::section_sketch_ctrl::SectionSketch;
use drawing123d_engine::mesh_convert::{suggest_track, ConvertJob, ConvertOptions, Converted, Track, NATIVE_MODE, SMART_MODE};
use egui::{vec2, Align2, Color32, Context, Id, Margin, Order, Rect, RichText, Ui};
use geom::mesh_prep::shape_stats;
use geom::stl::{fill_small_holes, mesh_volume, open_edge_count};
use geom::{decode_mesh_b64, geom_key, Geom};
use glam::DMat4;
use i18n::I18n;
use session::Command;
use std::sync::mpsc::TryRecvError;
use ui_kit::icons::Icons;

const GOOD: Color32 = Color32::from_rgb(20, 130, 50);
const WARN: Color32 = Color32::from_rgb(176, 96, 0);
const BAD: Color32 = Color32::from_rgb(190, 40, 40);

/// 轉換方式：（模式、名稱 key、說明 key），顯示時才翻譯。
const MODES: [(u32, &str, &str); 4] = [
    (SMART_MODE, "panel.mesh.mode_smart", "panel.mesh.mode_smart_tip"),
    (NATIVE_MODE, "panel.mesh.mode_native", "panel.mesh.mode_native_tip"),
    (1, "panel.mesh.mode_merge", "panel.mesh.mode_merge_tip"),
    (0, "panel.mesh.mode_keep", "panel.mesh.mode_keep_tip"),
];

/// 面板上的四種轉換方式。網格改模與剖面重建不轉換，所以不是 engine 的 [`Track`]。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Choice {
    Mechanical,
    Organic,
    MeshEdit,
    /// 切一刀變成草圖，見 `section_sketch_ctrl`。
    Section,
}

impl Choice {
    /// 這個選項是不是 engine 建議的路線（網格改模與剖面重建永遠不是建議）。
    fn is_suggested(self, suggested: Track) -> bool {
        matches!((self, suggested), (Choice::Mechanical, Track::Mechanical) | (Choice::Organic, Track::Organic))
    }
}

/// 轉換方式：（選項、名稱 key、說明 key），顯示時才翻譯。
const TRACKS: [(Choice, &str, &str); 4] = [
    (Choice::Mechanical, "panel.mesh.track_mechanical", "panel.mesh.track_mechanical_tip"),
    (Choice::Organic, "panel.mesh.track_organic", "panel.mesh.track_organic_tip"),
    (Choice::MeshEdit, "panel.mesh.track_mesh_edit", "panel.mesh.track_mesh_edit_tip"),
    (Choice::Section, "panel.mesh.track_section", "panel.mesh.track_section_tip"),
];

/// 有機路線目標面數的預設與範圍（engine 端也會再夾一次）。
const DEFAULT_TARGET_FACES: u32 = 1500;
const TARGET_FACES_RANGE: std::ops::RangeInclusive<u32> = 200..=20_000;

/// 轉換前的網格狀況（尺寸與體積以物體自身座標計，不含縮放）。
struct MeshInfo {
    triangles: usize,
    vertices: usize,
    open_edges: usize,
    holes: usize,
    remaining_open: usize,
    size: [f64; 3],
    volume: f64,
}

/// 讀取網格資訊失敗的原因；文字由呼叫端翻譯。
enum InfoError {
    NotMesh,
    Decode(String),
}

impl MeshInfo {
    fn of(geom: &Geom) -> Result<Self, InfoError> {
        let Geom::Mesh { data, .. } = geom else { return Err(InfoError::NotMesh) };
        let m = decode_mesh_b64(data).map_err(InfoError::Decode)?;
        let fill = fill_small_holes(&m);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in m.positions.chunks_exact(3) {
            for a in 0..3 {
                lo[a] = lo[a].min(f64::from(p[a]));
                hi[a] = hi[a].max(f64::from(p[a]));
            }
        }
        Ok(Self {
            triangles: m.indices.len() / 3,
            vertices: m.positions.len() / 3,
            open_edges: open_edge_count(&m.indices),
            holes: fill.filled,
            remaining_open: fill.remaining_open,
            size: std::array::from_fn(|a| (hi[a] - lo[a]).max(0.0)),
            volume: mesh_volume(&fill.mesh.positions, &fill.mesh.indices),
        })
    }

    fn holes_text(&self, i18n: &I18n) -> (String, Option<Color32>) {
        let open = self.open_edges.to_string();
        if self.open_edges == 0 {
            (i18n.t("panel.mesh.closed").to_owned(), None)
        } else if self.remaining_open == 0 {
            (i18n.t_args("panel.mesh.holes_fillable", &[("open", &open), ("holes", &self.holes.to_string())]), Some(WARN))
        } else {
            (i18n.t_args("panel.mesh.holes_unfillable", &[("open", &open), ("remaining", &self.remaining_open.to_string())]), Some(BAD))
        }
    }
}

struct Item {
    id: String,
    name: String,
    geom: Geom,
    /// 世界矩陣，剖面重建要知道網格擺在哪。
    world: DMat4,
    info: MeshInfo,
    result: Option<Result<Converted, String>>,
}

pub(crate) struct MeshTool {
    pub(crate) rev: u64,
    pub(crate) selection: Vec<String>,
    items: Vec<Item>,
    mode: u32,
    track: Choice,
    /// 開啟面板時算一次的建議，不隨選擇變動
    suggested: Track,
    target_faces: u32,
    job: Option<ConvertJob>,
    show_original: bool,
    /// 第一次選「剖面重建」時建立；切到其他方式再回來，平面與容差都還在。
    section: Option<SectionSketch>,
}

/// 多個網格時，只要有一個建議機械就建議機械：機械路線對有機模型只是面數多，反過來會把零件修圓。
fn suggest_for(items: &[Item]) -> Track {
    let mechanical = items.iter().any(|item| {
        let Geom::Mesh { data, .. } = &item.geom else { return true };
        // 解不開的網格不該讓預設跑到有機路線
        decode_mesh_b64(data).map_or(true, |m| suggest_track(&shape_stats(&m)) == Track::Mechanical)
    });
    if mechanical || items.is_empty() { Track::Mechanical } else { Track::Organic }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Setup,
    Running,
    Review,
}

impl MeshTool {
    fn stage(&self) -> Stage {
        if self.job.is_some() {
            Stage::Running
        } else if self.items.iter().any(|i| i.result.is_some()) {
            Stage::Review
        } else {
            Stage::Setup
        }
    }

    fn ready(&self) -> usize {
        self.items.iter().filter(|i| matches!(i.result, Some(Ok(_)))).count()
    }

    fn start(&mut self) {
        let track = match self.track {
            Choice::Mechanical => Track::Mechanical,
            Choice::Organic => Track::Organic,
            // 這兩種不轉換，沒有可以開始的事
            Choice::MeshEdit | Choice::Section => return,
        };
        for i in &mut self.items {
            i.result = None;
        }
        self.show_original = false;
        let opts = ConvertOptions { mode: self.mode, track, target_faces: self.target_faces };
        self.job = Some(ConvertJob::spawn_with(self.items.iter().map(|i| i.geom.clone()).collect(), opts));
    }

    fn back(&mut self) {
        self.job = None;
        for i in &mut self.items {
            i.result = None;
        }
    }

    /// 正在做的剖面重建；其他方式、或已有轉換結果時沒有。
    pub(crate) fn active_section(&self) -> Option<&SectionSketch> {
        self.section.as_ref().filter(|_| self.track == Choice::Section && self.stage() == Stage::Setup)
    }

    pub(crate) fn active_section_mut(&mut self) -> Option<&mut SectionSketch> {
        self.active_section()?;
        self.section.as_mut()
    }

    /// 剖面重建一次只處理一個網格。
    fn section_available(&self) -> bool {
        self.items.len() == 1
    }

    /// 智慧重建沒認出特徵，或轉換失敗：可以改用剖面重建。
    fn suggest_section(&self) -> bool {
        self.section_available()
            && self.mode == SMART_MODE
            && self.items.iter().any(|i| match &i.result {
                Some(Ok(c)) => c.track == Track::Mechanical && c.recognized.is_none(),
                Some(Err(_)) => true,
                None => false,
            })
    }

    pub(crate) fn picks_section_face(&self) -> bool {
        self.active_section().is_some_and(SectionSketch::picks_face)
    }

    pub(crate) fn status_hint<'a>(&self, i18n: &'a I18n) -> &'a str {
        let key = match self.stage() {
            Stage::Setup if self.picks_section_face() => "msg.mesh.status_section_pick",
            Stage::Setup if self.track == Choice::Section => "msg.mesh.status_section",
            Stage::Setup => "msg.mesh.status_setup",
            Stage::Running => "msg.mesh.status_running",
            Stage::Review => "msg.mesh.status_review",
        };
        i18n.t(key)
    }
}

fn comma(v: usize) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 沒認出特徵、面數仍很多：多半有曲面或圓角被留成小平面。
fn many_facets(mode: u32, recognized: bool, faces: u32) -> bool {
    mode >= NATIVE_MODE && !recognized && faces > 150
}

/// 轉換後需要使用者留意的事項。「沒認出圓柱」「面數過多」只對機械路線有意義：有機路線本來就沒有解析曲面。
fn notes(i18n: &I18n, c: &Converted, mode: u32) -> Vec<(String, Color32)> {
    let mechanical = c.track == Track::Mechanical;
    let mut out = Vec::new();
    if c.solids == 0 {
        out.push((i18n.t("panel.mesh.note_not_solid").to_owned(), BAD));
    }
    if c.mesh.bad_faces > 0 {
        out.push((i18n.t_args("panel.mesh.note_bad_faces", &[("count", &c.mesh.bad_faces.to_string())]), BAD));
    }
    if c.volume_error() > 0.01 {
        out.push((i18n.t("panel.mesh.note_volume").to_owned(), WARN));
    }
    if mechanical && mode >= NATIVE_MODE && c.recognized.is_none() && c.cylinders == 0 && c.curved == 0 && c.faces > 60 {
        out.push((i18n.t("panel.mesh.note_no_cylinder").to_owned(), WARN));
    }
    if mechanical && many_facets(mode, c.recognized.is_some(), c.faces) {
        out.push((i18n.t_args("panel.mesh.note_many_faces", &[("count", &c.faces.to_string())]), WARN));
    }
    if c.fallback {
        out.push((i18n.t("panel.mesh.organic_fallback").to_owned(), WARN));
    }
    out
}

fn setup_table(ui: &mut Ui, i18n: &I18n, items: &[Item]) {
    egui::Grid::new("mesh_setup").striped(true).spacing(vec2(16.0, 4.0)).show(ui, |ui| {
        for head in ["panel.mesh.col_mesh", "panel.mesh.col_triangles", "panel.mesh.col_vertices", "panel.mesh.col_closed", "panel.mesh.col_size", "panel.mesh.col_volume"] {
            ui.label(RichText::new(i18n.t(head)).strong());
        }
        ui.end_row();
        for item in items {
            let i = &item.info;
            ui.label(&item.name);
            ui.label(comma(i.triangles));
            ui.label(comma(i.vertices));
            let (text, color) = i.holes_text(i18n);
            match color {
                Some(c) => ui.colored_label(c, text),
                None => ui.label(text),
            };
            ui.label(format!("{:.1} × {:.1} × {:.1}", i.size[0], i.size[1], i.size[2]));
            ui.label(format!("{:.1}", i.volume));
            ui.end_row();
        }
    });
}

/// 辨識種類的顯示文字 key。geom 的 `RebuildKind::label()` 是中文，UI 不再直接用它。
pub(crate) fn kind_key(kind: geom::recognize::RebuildKind) -> &'static str {
    use geom::recognize::RebuildKind;
    match kind {
        RebuildKind::Revolve => "panel.mesh.kind_revolve",
        RebuildKind::Helical => "panel.mesh.kind_helical",
        RebuildKind::Extrude => "panel.mesh.kind_extrude",
    }
}

/// 辨識類型欄：智慧重建成功的種類，或退回／未使用。
fn recognition_cell(ui: &mut Ui, i18n: &I18n, c: &Converted, mode: u32) {
    if c.track == Track::Organic {
        if c.fallback {
            let why = crate::core_msg::localize_all(i18n, &c.rejected.join("\n"));
            ui.colored_label(WARN, i18n.t("panel.mesh.unused")).on_hover_text(why);
        } else {
            ui.colored_label(GOOD, i18n.t("panel.mesh.kind_smooth"));
        }
        return;
    }
    if let Some(r) = c.recognized {
        ui.colored_label(GOOD, i18n.t(kind_key(r.kind)))
            .on_hover_text(i18n.t_args("panel.mesh.passed_gate", &[("d95", &format!("{:.3}", r.gate.d95)), ("bbox", &format!("{:.2}", r.gate.bbox_error * 100.0))]));
    } else if mode == SMART_MODE {
        let why = if c.rejected.is_empty() {
            i18n.t("panel.mesh.unrecognized_why").to_owned()
        } else {
            crate::core_msg::localize_all(i18n, &c.rejected.join("\n"))
        };
        ui.colored_label(WARN, i18n.t("panel.mesh.unrecognized")).on_hover_text(why);
    } else {
        ui.label(i18n.t("panel.mesh.unused"));
    }
}

fn review_table(ui: &mut Ui, i18n: &I18n, items: &[Item], mode: u32) {
    egui::Grid::new("mesh_review").striped(true).spacing(vec2(16.0, 4.0)).show(ui, |ui| {
        for head in [
            "panel.mesh.col_item",
            "panel.mesh.col_recognized",
            "panel.mesh.col_volume_error",
            "panel.mesh.col_faces",
            "panel.mesh.col_solids",
            "panel.mesh.col_planes",
            "panel.mesh.col_cylinders",
            "panel.mesh.col_curved",
            "panel.mesh.col_volume",
            "panel.mesh.col_view",
        ] {
            ui.label(RichText::new(i18n.t(head)).strong());
        }
        ui.end_row();
        for item in items {
            ui.label(&item.name);
            match &item.result {
                Some(Ok(c)) => {
                    recognition_cell(ui, i18n, c, mode);
                    ui.label(format!("{:.2}%", c.volume_error() * 100.0));
                    ui.label(format!("{} → {}", comma(item.info.triangles), comma(c.faces as usize)));
                    ui.label(c.solids.to_string());
                    // 智慧重建與有機路線都不是逐面還原，沒有平面／圓柱／曲面統計
                    for count in [c.planes, c.cylinders, c.curved] {
                        ui.label(if c.recognized.is_some() || c.track == Track::Organic { "—".to_owned() } else { count.to_string() });
                    }
                    ui.label(format!("{:.1}", c.mesh.mesh.volume));
                    let list = notes(i18n, c, mode);
                    if list.is_empty() {
                        ui.colored_label(GOOD, i18n.t("panel.mesh.ok"));
                    } else {
                        ui.vertical(|ui| {
                            for (text, color) in list {
                                ui.colored_label(color, text);
                            }
                        });
                    }
                }
                Some(Err(e)) => {
                    for _ in 0..8 {
                        ui.label("—");
                    }
                    let err = crate::core_msg::localize_all(i18n, e);
                    ui.colored_label(BAD, i18n.t_args("panel.mesh.failed", &[("error", &err)]));
                }
                None => {
                    ui.label(i18n.t("panel.mesh.not_converted"));
                }
            }
            ui.end_row();
        }
    });
}

/// 轉換方式的選項列。剖面重建一次只做一個網格，多選時灰顯並說明。
fn track_radios(ui: &mut Ui, i18n: &I18n, t: &mut MeshTool, width: f32) {
    let section_ok = t.section_available();
    ui.scope(|ui| {
        // 窄畫面放不下四個選項，要能換行
        ui.set_max_width(width);
        ui.horizontal_wrapped(|ui| {
            ui.label(i18n.t("panel.mesh.track"));
            for (choice, label, tip) in TRACKS {
                let mut text = i18n.t(label).to_owned();
                if choice.is_suggested(t.suggested) {
                    text.push_str(i18n.t("panel.mesh.suggested"));
                }
                let enabled = choice != Choice::Section || section_ok;
                let radio = ui
                    .add_enabled(enabled, egui::RadioButton::new(t.track == choice, text))
                    .on_hover_text(i18n.t(tip))
                    .on_disabled_hover_text(i18n.t("panel.mesh.section_one_only"));
                if radio.clicked() {
                    t.track = choice;
                }
            }
        });
        if !section_ok {
            // 手機沒有滑鼠懸停，原因直接寫出來
            hint_text(ui, i18n.t("panel.mesh.section_one_only"));
        }
    });
}

// Mesh 工具狀態在 Arrange::Mesh 變體內，與其他 Arrange 工具
// 共用同一 context；轉換結果寫入顯示快取走 InsertMesh 出口。
impl ArrangeCtx<'_> {
    /// 選取範圍內（含群組子物件）的網格物件。
    fn selected_meshes(&self) -> Vec<(String, String, Geom, DMat4)> {
        let sel = self.core.selection;
        self.core.doc
            .flatten(false)
            .into_iter()
            .filter(|f| matches!(&*f.geom, Geom::Mesh { .. }))
            .filter(|f| sel.iter().any(|s| s == f.top_id || s == f.id))
            .map(|f| {
                // 自動產生的名稱要依目前語系顯示（做法同 panels::node_label）；
                // 網格只會是一般 Solid，名稱回 doc 查節點
                let name = match self.core.doc.find(f.id) {
                    Some(doc::SceneNode::Solid(sol)) => match &sol.auto {
                        Some(a) => format!("{} {}", self.core.i18n.t(&a.key), a.index),
                        None => sol.name.clone(),
                    },
                    _ => f.id.to_owned(),
                };
                (f.id.to_owned(), name, f.geom.clone().into_owned(), f.world)
            })
            .collect()
    }

    pub(crate) fn toggle_mesh_to_solid(&mut self) {
        if matches!(*self.arrange, Some(Arrange::Mesh(_))) {
            *self.arrange = None;
            return;
        }
        *self.arrange = None;
        let mut items = Vec::new();
        for (id, name, geom, world) in self.selected_meshes() {
            match MeshInfo::of(&geom) {
                Ok(info) => items.push(Item { id, name, geom, world, info, result: None }),
                Err(e) => {
                    let reason = match e {
                        InfoError::NotMesh => self.core.i18n.t("err.mesh.not_mesh").to_owned(),
                        InfoError::Decode(s) => crate::core_msg::localize_all(self.core.i18n, &s),
                    };
                    let msg = self.core.i18n.t_args("err.mesh.item", &[("name", &name), ("error", &reason)]);
                    self.set_err(msg);
                    return;
                }
            }
        }
        if items.is_empty() {
            self.set_err(self.core.i18n.t("err.mesh.need_selection").to_owned());
            return;
        }
        // 建議只在開啟時算一次：解碼與統計對大網格不便宜，不能每幀做
        let suggested = suggest_for(&items);
        let track = if suggested == Track::Organic { Choice::Organic } else { Choice::Mechanical };
        let tool = MeshTool {
            rev: self.core.doc_rev,
            selection: self.core.selection.to_vec(),
            items,
            mode: SMART_MODE,
            track,
            suggested,
            target_faces: DEFAULT_TARGET_FACES,
            job: None,
            show_original: false,
            section: None,
        };
        self.exits.push(ArrangeExit::Enter(Arrange::Mesh(Box::new(tool))));
    }

    /// 接收背景轉換結果；轉換中持續要求重繪。
    pub(crate) fn poll_mesh_job(&mut self, ctx: &Context) {
        let mut t = match self.arrange.take() {
            Some(Arrange::Mesh(t)) => t,
            other => {
                *self.arrange = other;
                return;
            }
        };
        while let Some(job) = &t.job {
            match job.try_recv() {
                Ok((i, result)) => {
                    if let Ok(c) = &result {
                        self.exits.push(ArrangeExit::InsertMesh(geom_key(&c.geom), c.mesh.mesh.clone()));
                    }
                    if let Some(item) = t.items.get_mut(i) {
                        item.result = Some(result);
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    t.job = None;
                    // 執行緒意外結束時，沒有回報的項目要看得出來
                    for item in t.items.iter_mut().filter(|i| i.result.is_none()) {
                        item.result = Some(Err(self.core.i18n.t("err.mesh.job_lost").to_owned()));
                    }
                }
            }
        }
        if t.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
        *self.arrange = Some(Arrange::Mesh(t));
    }


    /// Enter：尚未轉換就開始，已有結果就套用。
    pub(crate) fn mesh_enter(&mut self) {
        let Some(Arrange::Mesh(t)) = &mut *self.arrange else { return };
        match t.stage() {
            // 網格改模沒有可開始的轉換，Enter 當作關閉
            Stage::Setup if t.track == Choice::MeshEdit => *self.arrange = None,
            Stage::Setup if t.track == Choice::Section => {
                // 面板這一幀稍後處理：建立草圖需要目前時間（鏡頭動畫）
                if let Some(s) = &mut t.section {
                    s.request_create();
                }
            }
            Stage::Setup => t.start(),
            Stage::Running => {}
            Stage::Review => self.mesh_apply(),
        }
    }

    fn mesh_apply(&mut self) {
        let Some(Arrange::Mesh(t)) = &*self.arrange else { return };
        let items: Vec<(String, Geom)> = t
            .items
            .iter()
            .filter_map(|i| match &i.result {
                Some(Ok(c)) => Some((i.id.clone(), c.geom.clone())),
                _ => None,
            })
            .collect();
        if items.is_empty() {
            self.set_err(self.core.i18n.t("err.mesh.nothing_to_apply").to_owned());
            return;
        }
        *self.arrange = None;
        self.exec(Command::ConvertMeshes { items });
    }

    pub(crate) fn mesh_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage_rect: Rect) {
        let mut t = match self.arrange.take() {
            Some(Arrange::Mesh(t)) => t,
            other => {
                *self.arrange = other;
                return;
            }
        };
        let stage = t.stage();
        let i18n = self.core.i18n;
        let (mut start, mut back, mut apply, mut cancel, mut close, mut create) = (false, false, false, false, false, false);
        let primary = |text: String| egui::Button::new(RichText::new(text).color(Color32::WHITE)).fill(Color32::from_rgb(47, 116, 208));
        let area_id = Id::unique("mesh_panel");
        let home = egui::pos2(stage_rect.center().x, stage_rect.bottom() - 14.0);
        egui::Area::new(area_id)
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(moved_pos(ctx, area_id, home))
            .constrain_to(stage_rect)
            .show(ctx, |ui| {
                let panel = floating_frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    let header = ui.horizontal(|ui| {
                        drag_grip(ui);
                        panel_title(ui, icons, "import", i18n.t("panel.mesh.title"));
                        hint_text(
                            ui,
                            match stage {
                                Stage::Setup => i18n.t("panel.mesh.step_setup"),
                                Stage::Running => i18n.t("panel.mesh.step_running"),
                                Stage::Review => i18n.t("panel.mesh.step_review"),
                            },
                        );
                    });
                    ui.separator();
                    // 剖面重建的輸入列較多，只有一列的表格不必留那麼高
                    let share = if t.active_section().is_some() { 0.0 } else { 0.35 };
                    egui::ScrollArea::vertical().max_height((stage_rect.height() * share).max(70.0)).show(ui, |ui| match stage {
                        Stage::Setup => setup_table(ui, i18n, &t.items),
                        Stage::Running | Stage::Review => review_table(ui, i18n, &t.items, t.mode),
                    });
                    ui.separator();
                    if stage == Stage::Setup {
                        let width = (stage_rect.width() - 48.0).clamp(200.0, 560.0);
                        track_radios(ui, i18n, &mut t, width);
                        match t.track {
                            Choice::Mechanical => {
                                ui.horizontal(|ui| {
                                    ui.label(i18n.t("panel.mesh.method"));
                                    for (mode, label, tip) in MODES {
                                        ui.radio_value(&mut t.mode, mode, i18n.t(label)).on_hover_text(i18n.t(tip));
                                    }
                                });
                            }
                            Choice::Organic => {
                                ui.horizontal(|ui| {
                                    ui.label(i18n.t("panel.mesh.target_faces"));
                                    ui.add(egui::DragValue::new(&mut t.target_faces).range(TARGET_FACES_RANGE).speed(25.0));
                                });
                            }
                            Choice::MeshEdit => {
                                // 說明文字很長，限制寬度讓它自己換行，免得撐寬整個面板
                                ui.scope(|ui| {
                                    ui.set_max_width(520.0);
                                    ui.label(i18n.t("panel.mesh.track_mesh_edit_hint"));
                                });
                            }
                            Choice::Section => {
                                if t.section.is_none() && let Some(item) = t.items.first() {
                                    t.section = SectionSketch::new(&item.geom, item.world);
                                }
                                match &mut t.section {
                                    Some(s) => {
                                        s.ui(ui, i18n, self.core.unit, width);
                                        create = s.take_create_request();
                                    }
                                    None => {
                                        ui.colored_label(BAD, i18n.t("panel.mesh.section_empty_mesh"));
                                    }
                                }
                            }
                        }
                    }
                    if stage == Stage::Review && t.suggest_section() {
                        hint_text(ui, i18n.t("panel.mesh.section_suggest"));
                    }
                    ui.horizontal(|ui| match stage {
                        Stage::Setup if t.track == Choice::MeshEdit => {
                            close = ui.button(i18n.t("panel.mesh.close")).clicked();
                        }
                        Stage::Setup if t.track == Choice::Section => {
                            let ready = t.section.as_ref().is_some_and(|s| s.blocked_key().is_none());
                            create |= ui.add_enabled(ready, primary(i18n.t(t.section.as_ref().map_or("panel.mesh.section_create", SectionSketch::create_label_key)).to_owned())).clicked();
                            cancel = ui.button(i18n.t("panel.button.cancel")).clicked();
                        }
                        Stage::Setup => {
                            start = ui.add(primary(i18n.t("panel.mesh.start").to_owned())).clicked();
                            cancel = ui.button(i18n.t("panel.button.cancel")).clicked();
                        }
                        Stage::Running => {
                            ui.spinner();
                            let done = t.items.iter().filter(|i| i.result.is_some()).count();
                            ui.label(i18n.t_args("panel.mesh.running", &[("done", &(done + 1).to_string()), ("total", &t.items.len().to_string())]));
                            cancel = ui.button(i18n.t("panel.button.cancel")).clicked();
                        }
                        Stage::Review => {
                            let ready = t.ready();
                            apply = ui.add_enabled(ready > 0, primary(i18n.t_args("panel.mesh.apply_count", &[("count", &ready.to_string())]))).clicked();
                            back = ui.button(i18n.t("panel.mesh.back")).clicked();
                            cancel = ui.button(i18n.t("panel.button.cancel")).clicked();
                            ui.add_space(8.0);
                            ui.checkbox(&mut t.show_original, i18n.t("panel.mesh.show_original"));
                        }
                    });
                    header.response.rect.bottom()
                });
                drag_header(ui, area_id, home, panel.response.rect, panel.inner, i18n.t("panel.mesh.move_tip"));
            });
        if start {
            t.start();
            *self.arrange = Some(Arrange::Mesh(t));
        } else if back {
            t.back();
            *self.arrange = Some(Arrange::Mesh(t));
        } else if create {
            // 建立成功就不放回工具，等於關閉面板；不能建立時留著
            let now_sec = ctx.input(|i| i.time);
            let created = t.section.as_ref().is_some_and(|s| self.section_create(s, now_sec));
            if !created {
                *self.arrange = Some(Arrange::Mesh(t));
            }
        } else if close {
            // 工具已 take 出來，丟棄即關閉
        } else if cancel {
            self.set_ok(self.core.i18n.t("msg.mesh.cancelled").to_owned());
        } else if apply {
            *self.arrange = Some(Arrange::Mesh(t));
            self.mesh_apply();
        } else {
            *self.arrange = Some(Arrange::Mesh(t));
        }
    }
}

impl ArrangeView<'_> {
    /// 檢視結果時，以轉換後的網格取代畫面上的原物件；回傳其快取鍵。
    pub(crate) fn mesh_preview_key(&self, node_id: &str) -> Option<String> {
        let Some(Arrange::Mesh(t)) = &self.arrange else { return None };
        if t.show_original || t.stage() != Stage::Review {
            return None;
        }
        match &t.items.iter().find(|i| i.id == node_id)?.result {
            Some(Ok(c)) => Some(geom_key(&c.geom)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_facets_cases() {
        assert!(many_facets(SMART_MODE, false, 151));
        assert!(!many_facets(SMART_MODE, true, 500));
        assert!(!many_facets(0, false, 500));
        assert!(!many_facets(NATIVE_MODE, false, 150));
    }

    fn sample_item(file: &str) -> Item {
        let path = format!("{}/../../tests/fixtures/mesh-samples/{file}", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{file}：{e}"));
        let mesh = geom::stl::weld_mesh(&geom::stl::parse_stl_any(&bytes).unwrap(), 1e-4);
        let data = geom::encode_mesh_b64(&mesh);
        let geom = Geom::Mesh { hash: geom::hash_text(&data), data, name: Some(file.to_owned()), uv: None };
        let info = MeshInfo::of(&geom).unwrap_or_else(|_| panic!("{file}：讀不到網格資訊"));
        Item { id: file.to_owned(), name: file.to_owned(), geom, world: DMat4::IDENTITY, info, result: None }
    }

    #[test]
    fn suggestion_follows_the_shape() {
        assert_eq!(suggest_for(&[sample_item("cylinder_r20_h40.stl")]), Track::Mechanical);
        assert_eq!(suggest_for(&[sample_item("organic_blob.stl")]), Track::Organic);
        assert_eq!(suggest_for(&[sample_item("organic_bumpy_sphere.stl")]), Track::Organic);
    }

    #[test]
    fn mixed_selection_suggests_mechanical() {
        let items = [sample_item("organic_blob.stl"), sample_item("cylinder_r20_h40.stl")];
        assert_eq!(suggest_for(&items), Track::Mechanical);
        assert_eq!(suggest_for(&[]), Track::Mechanical);
    }

    #[test]
    fn only_matching_choice_is_marked_suggested() {
        assert!(Choice::Mechanical.is_suggested(Track::Mechanical));
        assert!(!Choice::Mechanical.is_suggested(Track::Organic));
        assert!(Choice::Organic.is_suggested(Track::Organic));
        assert!(!Choice::MeshEdit.is_suggested(Track::Mechanical));
        assert!(!Choice::MeshEdit.is_suggested(Track::Organic));
        assert!(!Choice::Section.is_suggested(Track::Mechanical));
        assert!(!Choice::Section.is_suggested(Track::Organic));
    }

    #[test]
    fn default_target_is_inside_the_range() {
        assert!(TARGET_FACES_RANGE.contains(&DEFAULT_TARGET_FACES));
    }
}
