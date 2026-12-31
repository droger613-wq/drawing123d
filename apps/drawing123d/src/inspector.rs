//! P2-D 選取物件尺寸屬性、精準變換與快速顏色／材質面板。
use i18n::I18n;
use doc::{euler_deg_to_quat, quat_to_euler_deg, Doc, SceneNode};
use egui::{Color32, CornerRadius, Sense, Stroke, Ui, Vec2};
use geom::material::{effective_color, material_preset, normalize_hex, parse_hex_color, MATERIAL_CATEGORIES};
use geom::{sketch_entities_sig, BBox, Geom, SketchRegion, Transform};
use session::Command;
use std::collections::{BTreeMap, HashMap};
use ui_kit::material_ui::{palette_swatches, MaterialNames};
use ui_kit::{num_field_length, num_field_unit, LIGHT_CAD};

/// 檢閱器針對選中草圖觸發的快捷動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchQuickAction {
    None,
    EditSketch,
    ExtrudeSketch,
    RevolveSketch,
    FaceToSketch,
}

fn fmt_num(v: f64, decimals: usize) -> String {
    let factor = 10f64.powi(decimals as i32);
    let r = (v * factor).round() / factor;
    let clean = if r.abs() < 1e-9 { 0.0 } else { r };
    let s = format!("{clean:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// 依目前語系建立材質名稱翻譯表：分類用 `panel.material.cat.<id>`，材質用 `panel.material.preset.<id>`。
/// id 的 `-` 換成 `_`，符合 key 規則（小寫與底線）。只在語系改變時呼叫，不在每幀呼叫。
pub fn material_names(i18n: &I18n) -> MaterialNames {
    let key_part = |id: &str| id.replace('-', "_");
    let categories: HashMap<&'static str, String> = MATERIAL_CATEGORIES
        .iter()
        .map(|c| (c.id, i18n.t(&format!("panel.material.cat.{}", key_part(c.id))).to_owned()))
        .collect();
    let presets: HashMap<&'static str, String> = MATERIAL_CATEGORIES
        .iter()
        .flat_map(|c| c.items.iter())
        .map(|p| (p.id, i18n.t(&format!("panel.material.preset.{}", key_part(p.id))).to_owned()))
        .collect();
    MaterialNames::new(categories, presets)
}

pub struct InspectorState {
    synced_sel: Vec<String>,
    synced_rev: u64,
    synced_bbox_sig: Option<[i64; 6]>,
    pub name_buf: String,
    pub size_bufs: [String; 3],
    pub uniform_size_lock: bool,
    pub pos_bufs: [String; 3],
    pub rot_bufs: [String; 3],
    pub scale_bufs: [String; 3],
    pub prim_bufs: BTreeMap<String, String>,
    pub hex_buf: String,
    props: crate::props_ui::PropsEdit,
    names: MaterialNames,
    names_lang: String,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            synced_sel: Vec::new(),
            synced_rev: u64::MAX,
            synced_bbox_sig: None,
            name_buf: String::new(),
            size_bufs: [String::new(), String::new(), String::new()],
            uniform_size_lock: false,
            pos_bufs: [String::new(), String::new(), String::new()],
            rot_bufs: [String::new(), String::new(), String::new()],
            scale_bufs: [String::new(), String::new(), String::new()],
            prim_bufs: BTreeMap::new(),
            hex_buf: "#8aa4c2".into(),
            props: Default::default(),
            names: MaterialNames::default(),
            names_lang: String::new(),
        }
    }
}

fn bbox_sig(b: Option<BBox>) -> Option<[i64; 6]> {
    b.map(|x| {
        [
            (x.min[0] * 1000.0).round() as i64,
            (x.min[1] * 1000.0).round() as i64,
            (x.min[2] * 1000.0).round() as i64,
            (x.max[0] * 1000.0).round() as i64,
            (x.max[1] * 1000.0).round() as i64,
            (x.max[2] * 1000.0).round() as i64,
        ]
    })
}

impl InspectorState {
    pub fn force_resync(&mut self) {
        self.synced_rev = u64::MAX;
    }

    pub fn sync_if_needed(&mut self, doc: &Doc, selection: &[String], bbox: Option<BBox>, doc_rev: u64) {
        let sig = bbox_sig(bbox);
        if self.synced_sel == selection && self.synced_rev == doc_rev && self.synced_bbox_sig == sig {
            return;
        }
        self.synced_sel = selection.to_vec();
        self.synced_rev = doc_rev;
        self.synced_bbox_sig = sig;
        self.props.sync(if let [id] = selection { doc.get(id) } else { None });

        let unit = doc.display_unit;
        if let Some(b) = bbox {
            self.size_bufs = [
                unit.format_mm((b.max[0] - b.min[0]).max(0.0)),
                unit.format_mm((b.max[1] - b.min[1]).max(0.0)),
                unit.format_mm((b.max[2] - b.min[2]).max(0.0)),
            ];
        } else {
            self.size_bufs = ["-".into(), "-".into(), "-".into()];
        }

        if selection.len() == 1
            && let Some(node) = doc.get(&selection[0])
        {
            self.name_buf = node.name().to_owned();
            let t = node.transform();
            self.pos_bufs = [unit.format_mm(t.p[0]), unit.format_mm(t.p[1]), unit.format_mm(t.p[2])];
            let deg = quat_to_euler_deg(t.q);
            self.rot_bufs = [fmt_num(deg[0], 1), fmt_num(deg[1], 1), fmt_num(deg[2], 1)];
            self.scale_bufs = [fmt_num(t.s[0], 3), fmt_num(t.s[1], 3), fmt_num(t.s[2], 3)];

            self.prim_bufs.clear();
            if let SceneNode::Solid(sol) = node {
                if let Geom::Prim { kind, params } = &sol.geom {
                    let defs = kind.default_params();
                    for (k, _, is_int) in kind.param_fields() {
                        let v = params.get(*k).or_else(|| defs.get(*k)).copied().unwrap_or(0.0);
                        self.prim_bufs.insert((*k).to_owned(), if *is_int { fmt_num(v, 0) } else { unit.format_mm(v) });
                    }
                }
                self.hex_buf = sol.color.clone();
            }
        } else if let Some(flat) = doc.flatten(false).into_iter().find(|f| selection.iter().any(|s| s == f.top_id)) {
            self.hex_buf = flat.color.clone().into_owned();
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        i18n: &I18n,
        doc: &Doc,
        selection: &[String],
        bbox: Option<BBox>,
        volume: Option<f64>,
        mat_window_open: &mut bool,
        sketch_regions: &HashMap<String, Vec<SketchRegion>>,
    ) -> (Option<Command>, SketchQuickAction) {
        // 語系改變時重建材質名稱表（只在語系不同時重建，平時不配置字串）
        if self.names_lang != i18n.current_lang() {
            self.names = material_names(i18n);
            self.names_lang = i18n.current_lang().to_owned();
        }
        let mut out_cmd: Option<Command> = None;
        let mut quick = SketchQuickAction::None;

        ui.strong(i18n.t("panel.inspector.title"));
        ui.separator();

        if selection.is_empty() {
            ui.weak(i18n.t("panel.inspector.none"));
            ui.label(
                egui::RichText::new(i18n.t("panel.inspector.none_hint"))
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
            return (None, SketchQuickAction::None);
        }

        let single = if selection.len() == 1 { doc.get(&selection[0]) } else { None };
        if let Some(node) = single {
            self.inspector_single_header(ui, i18n, node, sketch_regions, &mut out_cmd, &mut quick);
        } else {
            ui.label(egui::RichText::new(i18n.t_args("panel.inspector.selected_count", &[("count", &selection.len().to_string())])).strong().size(12.5));
        }
        self.inspector_bbox(ui, i18n, doc, selection, bbox, volume, &mut out_cmd);
        self.inspector_prim_params(ui, i18n, doc, single, &mut out_cmd);
        self.inspector_transform(ui, i18n, doc, single, &mut out_cmd);
        self.inspector_color_material(ui, i18n, doc, selection, mat_window_open, &mut out_cmd);
        if let Some(cmd) = single.and_then(|node| self.props.ui(ui, i18n, node)) {
            out_cmd = Some(cmd);
        }
        (out_cmd, quick)
    }

    #[allow(clippy::too_many_arguments)]
    /// 檢閱器分段繪製（標頭／外框／基本形／變換／顏色材質）；
    /// 每段只收集 Command 到 out_cmd，執行與 Undo 邊界在呼叫端。
    fn inspector_single_header(
        &mut self, ui: &mut Ui, i18n: &I18n, node: &SceneNode,
        sketch_regions: &HashMap<String, Vec<SketchRegion>>,
        out_cmd: &mut Option<Command>, quick: &mut SketchQuickAction,
    ) {
        let type_label = match node {
            SceneNode::Solid(s) => match &s.geom {
                Geom::Prim { kind, .. } => i18n.t(crate::chrome::prim_key(*kind)),
                Geom::Bool { op, .. } => i18n.t(crate::bool_op_label(*op)),
                Geom::Extrude { .. } => i18n.t("panel.kind.sketch_extrude"),
                Geom::Revolve { .. } => i18n.t("panel.kind.sketch_revolve"),
                Geom::FaceExtrude { .. } => i18n.t("panel.kind.pushpull"),
                Geom::Fillet { .. } => i18n.t("panel.kind.fillet"),
                Geom::Chamfer { .. } => i18n.t("panel.kind.chamfer"),
                Geom::Shell { .. } => i18n.t("panel.kind.shell"),
                Geom::EdgeTweak { .. } => i18n.t("panel.kind.edgetweak"),
                Geom::TextExtrude { .. } => i18n.t("panel.kind.text_extrude"),
                Geom::Nurbs { .. } => i18n.t("panel.kind.nurbs"),
                Geom::Imported { .. } => i18n.t("panel.kind.imported"),
                Geom::Mesh { .. } => i18n.t("panel.kind.mesh"),
            },
            SceneNode::Group(_) => i18n.t("panel.kind.group"),
            SceneNode::Sketch(_) => i18n.t("panel.kind.sketch2d"),
            SceneNode::Assembly(_) => i18n.t("panel.assembly.kind"),
            SceneNode::Instance(_) => i18n.t("panel.kind.instance"),
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("panel.inspector.name")).size(12.0).color(LIGHT_CAD.muted));
            // 自動名稱顯示目前語系的文字；沒在編輯時跟著語系更新
            let shown = crate::panels::node_label(node, i18n);
            let resp = ui.add_sized([125.0, 22.0], egui::TextEdit::singleline(&mut self.name_buf));
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.force_resync();
            } else if resp.lost_focus() && self.name_buf.trim() != shown && !self.name_buf.trim().is_empty() {
                *out_cmd = Some(Command::Rename {
                    id: node.id().to_owned(),
                    name: self.name_buf.trim().to_owned(),
                });
            } else if !resp.has_focus() && self.name_buf != shown {
                self.name_buf = shown;
            }
            ui.label(egui::RichText::new(type_label).size(11.0).color(LIGHT_CAD.accent));
        });

        if let SceneNode::Sketch(sk) = node {
            let sig = sketch_entities_sig(&sk.entities);
            let regs = sketch_regions.get(&sig).map(Vec::len).unwrap_or(0);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(i18n.t_args("panel.inspector.sketch_info", &[("entities", &sk.entities.len().to_string()), ("regions", &regs.to_string())]))
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
            ui.horizontal_wrapped(|ui| {
                if sk.face_contours.is_some() {
                    if ui.button(i18n.t("tool.ctx_extrude_face.label")).clicked() {
                        *quick = SketchQuickAction::ExtrudeSketch;
                    }
                    if ui.button(i18n.t("tool.ctx_to_sketch.label")).clicked() {
                        *quick = SketchQuickAction::FaceToSketch;
                    }
                    return;
                }
                if ui.button(i18n.t("tool.ctx_edit_sketch.label")).clicked() {
                    *quick = SketchQuickAction::EditSketch;
                }
                if regs > 0 {
                    if ui.button(i18n.t("panel.inspector.extrude")).clicked() {
                        *quick = SketchQuickAction::ExtrudeSketch;
                    }
                    if ui.button(i18n.t("tool.ctx_revolve.label")).clicked() {
                        *quick = SketchQuickAction::RevolveSketch;
                    }
                }
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn inspector_bbox(
        &mut self, ui: &mut Ui, i18n: &I18n, doc: &Doc,
        selection: &[String], bbox: Option<BBox>, volume: Option<f64>,
        out_cmd: &mut Option<Command>,
    ) {
        // 外框尺寸 (mm) + 直接輸入縮放
        if let Some(b) = bbox {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n.t("panel.inspector.bbox")).strong().size(12.0));
                ui.checkbox(&mut self.uniform_size_lock, i18n.t("panel.scale.uniform"));
            });
            let cur_sizes = [
                (b.max[0] - b.min[0]).max(0.0),
                (b.max[1] - b.min[1]).max(0.0),
                (b.max[2] - b.min[2]).max(0.0),
            ];
            let pivot = [
                (b.min[0] + b.max[0]) * 0.5,
                (b.min[1] + b.max[1]) * 0.5,
                b.min[2], // 底面中心固定（同 V16 智慧縮放）
            ];
            for (ax, lbl) in [(0usize, i18n.t("panel.scale.len_x")), (1, i18n.t("panel.scale.len_y")), (2, i18n.t("panel.scale.len_z"))] {
                let (val_opt, _) = num_field_length(ui, lbl, &mut self.size_bufs[ax], 72.0, doc.display_unit);
                if let Some(new_sz) = val_opt
                    && new_sz > 1e-4
                    && cur_sizes[ax] > 1e-4
                    && (new_sz - cur_sizes[ax]).abs() > 1e-4
                {
                    let k = new_sz / cur_sizes[ax];
                    let factor = if self.uniform_size_lock {
                        [k, k, k]
                    } else {
                        [
                            if ax == 0 { k } else { 1.0 },
                            if ax == 1 { k } else { 1.0 },
                            if ax == 2 { k } else { 1.0 },
                        ]
                    };
                    *out_cmd = Some(Command::Scale {
                        ids: selection.to_vec(),
                        factor,
                        pivot: Some(pivot),
                    });
                }
            }
            if let Some(vol) = volume
                && vol > 0.0
            {
                ui.label(
                    egui::RichText::new(i18n.t_args("panel.inspector.volume", &[("vol", &format!("{:.3}", vol / doc.display_unit.mm_per_unit().powi(3))), ("unit", doc.display_unit.code()), ("cm3", &format!("{:.2}", vol / 1000.0))]))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
            }
        }
    }

    fn inspector_prim_params(
        &mut self, ui: &mut Ui, i18n: &I18n, doc: &Doc,
        single: Option<&SceneNode>, out_cmd: &mut Option<Command>,
    ) {
        // 單一基本形體參數編輯
        if let Some(SceneNode::Solid(sol)) = single
            && let Geom::Prim { kind, params } = &sol.geom
        {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(i18n.t_args("panel.inspector.geom_params", &[("kind", i18n.t(crate::chrome::prim_key(*kind)))])).strong().size(12.0));
            let defs = kind.default_params();
            for (key, label, is_int) in kind.param_fields() {
                let buf = self.prim_bufs.entry((*key).to_owned()).or_default();
                let shown = crate::panels::param_label_key(label).map_or(*label, |k| i18n.t(k));
                let (val_opt, _) = if *is_int {
                    num_field_unit(ui, shown, buf, 72.0, i18n.t("panel.inspector.edge_unit"))
                } else {
                    num_field_length(ui, shown, buf, 72.0, doc.display_unit)
                };
                if let Some(mut v) = val_opt {
                    if *is_int {
                        v = v.round();
                    }
                    let cur = params.get(*key).or_else(|| defs.get(*key)).copied().unwrap_or(0.0);
                    if (v - cur).abs() > 1e-6 {
                        let mut next_params = BTreeMap::new();
                        next_params.insert((*key).to_owned(), v);
                        *out_cmd = Some(Command::SetPrimParams {
                            id: sol.id.clone(),
                            params: next_params,
                        });
                    }
                }
            }
        }
    }

    fn inspector_transform(
        &mut self, ui: &mut Ui, i18n: &I18n, doc: &Doc,
        single: Option<&SceneNode>, out_cmd: &mut Option<Command>,
    ) {
        // 單一物件精準變換（位置 / 旋轉 / 縮放倍率）
        if let Some(node) = single {
            ui.add_space(6.0);
            egui::CollapsingHeader::new(egui::RichText::new(i18n.t("panel.inspector.transform")).strong().size(12.0))
                .default_open(false)
                .show(ui, |ui| {
                    let cur_t = node.transform().clone();
                    let cur_deg = quat_to_euler_deg(cur_t.q);
                    let mut next_t: Option<Transform> = None;

                    ui.label(egui::RichText::new(i18n.t("panel.inspector.position")).size(11.5).color(LIGHT_CAD.muted));
                    for (ax, lbl) in [(0, "X"), (1, "Y"), (2, "Z")] {
                        let (val_opt, _) = num_field_length(ui, lbl, &mut self.pos_bufs[ax], 72.0, doc.display_unit);
                        if let Some(v) = val_opt && (v - cur_t.p[ax]).abs() > 1e-6 {
                            let mut t = cur_t.clone();
                            t.p[ax] = v;
                            next_t = Some(t);
                        }
                    }

                    ui.label(egui::RichText::new(i18n.t("panel.inspector.rotation")).size(11.5).color(LIGHT_CAD.muted));
                    for (ax, lbl) in [(0, "RX"), (1, "RY"), (2, "RZ")] {
                        let (val_opt, _) = num_field_unit(ui, lbl, &mut self.rot_bufs[ax], 72.0, "°");
                        if let Some(v) = val_opt && (v - cur_deg[ax]).abs() > 1e-4 {
                            let mut deg = cur_deg;
                            deg[ax] = v;
                            let mut t = cur_t.clone();
                            t.q = euler_deg_to_quat(deg);
                            next_t = Some(t);
                        }
                    }

                    ui.label(egui::RichText::new(i18n.t("panel.inspector.scale_factor")).size(11.5).color(LIGHT_CAD.muted));
                    for (ax, lbl) in [(0, "SX"), (1, "SY"), (2, "SZ")] {
                        let (val_opt, _) = num_field_unit(ui, lbl, &mut self.scale_bufs[ax], 72.0, "×");
                        if let Some(v) = val_opt && v > 1e-4 && (v - cur_t.s[ax]).abs() > 1e-6 {
                            let mut t = cur_t.clone();
                            t.s[ax] = v;
                            next_t = Some(t);
                        }
                    }

                    if let Some(t) = next_t {
                        *out_cmd = Some(Command::SetTransform {
                            id: node.id().to_owned(),
                            t,
                        });
                    }
                });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn inspector_color_material(
        &mut self, ui: &mut Ui, i18n: &I18n, doc: &Doc,
        selection: &[String], mat_window_open: &mut bool,
        out_cmd: &mut Option<Command>,
    ) {
        // 顏色與材質區塊
        ui.add_space(6.0);
        ui.separator();
        ui.strong(i18n.t("panel.inspector.color_material"));
        let first_solid = doc.flatten(false).into_iter().find(|f| selection.iter().any(|s| s == f.top_id));
        if let Some(flat) = first_solid {
            let preset_id = flat.mat.map(|m| m.preset.as_str()).unwrap_or("default");
            let overlay = flat.mat.is_some_and(|m| m.overlay);
            let preset = material_preset(preset_id);
            let eff = effective_color(Some(preset_id), overlay, &flat.color);
            let eff_rgb = parse_hex_color(&eff);
            let eff_col32 = Color32::from_rgb(
                (eff_rgb[0] * 255.0) as u8,
                (eff_rgb[1] * 255.0) as u8,
                (eff_rgb[2] * 255.0) as u8,
            );

            ui.horizontal(|ui| {
                let (sw_rect, _) = ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::hover());
                ui.painter().rect(
                    sw_rect,
                    CornerRadius::same(4),
                    eff_col32,
                    Stroke::new(1.0, LIGHT_CAD.panel_stroke),
                    egui::StrokeKind::Inside,
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{}{}",
                        self.names.preset_name(preset),
                        if overlay && preset_id != "default" { i18n.t("panel.inspector.overlay") } else { "" }
                    ))
                    .size(12.0),
                );
            });

            if let Some(hex) = palette_swatches(ui, &flat.color) {
                *out_cmd = Some(Command::SetColor {
                    ids: selection.to_vec(),
                    color: hex,
                });
            }

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n.t("panel.inspector.hex")).size(12.0).color(LIGHT_CAD.muted));
                let resp = ui.add_sized([74.0, 22.0], egui::TextEdit::singleline(&mut self.hex_buf));
                if resp.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && let Some(norm) = normalize_hex(&self.hex_buf)
                {
                    *out_cmd = Some(Command::SetColor {
                        ids: selection.to_vec(),
                        color: norm,
                    });
                }
                if ui.button(i18n.t("panel.inspector.material_panel")).clicked() {
                    *mat_window_open = !*mat_window_open;
                }
            });
        }
    }
}
