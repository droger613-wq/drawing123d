//! 物件樹的「數量表」分頁：依參數與網格彙整，支援樓層分組、標記篩選、點列選取與 CSV 匯出。

use doc::schedule::{
    CsvLabels, MeshMeasure, ScheduleKind, ScheduleOpts, ScheduleReport, ScheduleRow,
    build_schedule, format_area, format_volume, schedule_csv,
};
use doc::{Doc, FlatSolid, SceneNode};
use eframe::egui::{
    self, Align, Button, Checkbox, ComboBox, CornerRadius, Frame, Margin, RichText, Sense, Stroke,
    Ui, vec2,
};
use geom::{DisplayMesh, LengthUnit};
use glam::DVec3;
use std::collections::HashMap;
use ui_kit::LIGHT_CAD;

use super::build_ui::ROW;
use super::display::display_mesh_key;
use super::state::App;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TreeTab {
    #[default]
    Objects,
    Schedule,
}

type CacheKey = (u64, usize, bool, Option<String>, LengthUnit);

#[derive(Default)]
pub(super) struct ScheduleUiState {
    pub(super) tab: TreeTab,
    pub(super) group_by_storey: bool,
    pub(super) tag_filter: Option<String>,
    cache: Option<(CacheKey, ScheduleReport)>,
}

fn kind_key(k: ScheduleKind) -> &'static str {
    match k {
        ScheduleKind::Wall => "panel.schedule.kind_wall",
        ScheduleKind::Slab => "panel.schedule.kind_slab",
        ScheduleKind::Door => "panel.schedule.kind_door",
        ScheduleKind::Window => "panel.schedule.kind_window",
        ScheduleKind::Stairs => "panel.schedule.kind_stairs",
        ScheduleKind::Roof => "panel.schedule.kind_roof",
        ScheduleKind::Part => "panel.schedule.kind_part",
        ScheduleKind::Object => "panel.schedule.kind_object",
    }
}

fn flat_measure(f: &FlatSolid<'_>, dm: &DisplayMesh) -> (DVec3, DVec3, f64) {
    let corners = [
        [dm.bbox.min[0], dm.bbox.min[1], dm.bbox.min[2]],
        [dm.bbox.max[0], dm.bbox.min[1], dm.bbox.min[2]],
        [dm.bbox.min[0], dm.bbox.max[1], dm.bbox.min[2]],
        [dm.bbox.max[0], dm.bbox.max[1], dm.bbox.min[2]],
        [dm.bbox.min[0], dm.bbox.min[1], dm.bbox.max[2]],
        [dm.bbox.max[0], dm.bbox.min[1], dm.bbox.max[2]],
        [dm.bbox.min[0], dm.bbox.max[1], dm.bbox.max[2]],
        [dm.bbox.max[0], dm.bbox.max[1], dm.bbox.max[2]],
    ];
    let (mut min, mut max) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
    for c in corners {
        let p = f.world.transform_point3(DVec3::from_array(c));
        min = min.min(p);
        max = max.max(p);
    }
    (min, max, dm.volume * f.world.determinant().abs())
}

fn collect_solid_ids(n: &SceneNode, out: &mut Vec<String>) {
    match n {
        SceneNode::Solid(s) => out.push(s.id.clone()),
        SceneNode::Group(g) => g.children.iter().for_each(|c| collect_solid_ids(c, out)),
        _ => {}
    }
}

fn mesh_measure_for(
    doc: &Doc,
    by_id: &HashMap<String, (DVec3, DVec3, f64)>,
    id: &str,
) -> Option<MeshMeasure> {
    if let Some(&(min, max, vol)) = by_id.get(id) {
        let size = (max - min).max(DVec3::ZERO);
        return Some(MeshMeasure { size_mm: [size.x, size.y, size.z], volume_mm3: vol });
    }
    let node = doc.find(id)?;
    let mut ids = Vec::new();
    collect_solid_ids(node, &mut ids);
    let (mut min, mut max) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
    let mut vol = 0.0;
    let mut any = false;
    for sid in ids {
        let Some(&(cmin, cmax, cvol)) = by_id.get(&sid) else { continue };
        min = min.min(cmin);
        max = max.max(cmax);
        vol += cvol;
        any = true;
    }
    any.then(|| {
        let size = (max - min).max(DVec3::ZERO);
        MeshMeasure { size_mm: [size.x, size.y, size.z], volume_mm3: vol }
    })
}

impl App {
    /// 物件樹／數量表分頁列（工業CAD停靠面板與建築CAD托盤共用）。
    pub(super) fn tree_tabs_ui(&mut self, ui: &mut Ui) {
        let active = self.schedule_ui.tab;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (tab, key) in [
                (TreeTab::Objects, "panel.schedule.tab_objects"),
                (TreeTab::Schedule, "panel.schedule.tab_schedule"),
            ] {
                let selected = tab == active;
                let text = RichText::new(self.tr(key))
                    .size(12.5)
                    .strong()
                    .color(if selected { LIGHT_CAD.accent } else { LIGHT_CAD.muted });
                let resp = ui.add(
                    Button::selectable(selected, text).frame(false).min_size(vec2(0.0, ROW)),
                );
                if selected {
                    let r = resp.rect;
                    ui.painter().line_segment(
                        [r.left_bottom(), r.right_bottom()],
                        Stroke::new(2.0, LIGHT_CAD.accent),
                    );
                }
                if resp.clicked() {
                    self.schedule_ui.tab = tab;
                }
            }
        });
    }

    pub(super) fn schedule_report(&mut self) -> ScheduleReport {
        if let Some(tag) = self.schedule_ui.tag_filter.as_deref()
            && !tag.is_empty()
            && !self.doc().tags.iter().any(|t| t.id == tag)
        {
            self.schedule_ui.tag_filter = None;
        }
        let key: CacheKey = (
            self.doc_rev,
            self.meshes.len(),
            self.schedule_ui.group_by_storey,
            self.schedule_ui.tag_filter.clone(),
            self.unit(),
        );
        if let Some((cached_key, report)) = &self.schedule_ui.cache
            && *cached_key == key
        {
            return report.clone();
        }
        let doc = self.doc();
        let mut by_id: HashMap<String, (DVec3, DVec3, f64)> = HashMap::new();
        for flat in doc.flatten(true) {
            let mk = display_mesh_key(&self.meshes, &self.last_mesh_key, flat.id, &flat.geom);
            if let Some(dm) = self.meshes.get(&mk) {
                by_id.insert(flat.id.to_owned(), flat_measure(&flat, dm));
            }
        }
        let opts = ScheduleOpts {
            group_by_storey: key.2,
            tag: key.3.clone(),
            unit: Some(key.4),
        };
        let report = build_schedule(doc, &opts, &mut |id| mesh_measure_for(doc, &by_id, id));
        self.schedule_ui.cache = Some((key, report.clone()));
        report
    }

    pub(super) fn schedule_tab_ui(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let report = self.schedule_report();
        let (do_export, clicked) = self.schedule_controls_and_rows_ui(ui, &report);
        if let Some((ids, multi)) = clicked {
            self.select_schedule_ids(&ids, multi);
        }
        if do_export {
            self.export_schedule_csv(ctx, &report);
        }
    }

    fn schedule_controls_and_rows_ui(
        &mut self,
        ui: &mut Ui,
        report: &ScheduleReport,
    ) -> (bool, Option<(Vec<String>, bool)>) {
        let do_export = self.schedule_controls_ui(ui, report);
        if report.rows.is_empty() {
            ui.add_space(6.0);
            ui.weak(self.tr("panel.schedule.empty"));
            return (do_export, None);
        }
        ui.add_space(4.0);
        self.schedule_summary_ui(ui, report);
        ui.add_space(4.0);
        let mut clicked = None;
        let mut last_storey: Option<&Option<String>> = None;
        let selection = self.selection().to_vec();
        for row in &report.rows {
            if report.group_by_storey && last_storey != Some(&row.storey_id) {
                let heading = row
                    .storey_name
                    .as_deref()
                    .unwrap_or(self.tr("panel.storeys.none"));
                ui.add_space(4.0);
                ui.label(RichText::new(heading).strong().size(12.0).color(LIGHT_CAD.muted));
                last_storey = Some(&row.storey_id);
            }
            if let Some(hit) = self.schedule_row_ui(ui, row, report.unit, &selection) {
                clicked = Some(hit);
            }
        }
        (do_export, clicked)
    }

    fn schedule_controls_ui(&mut self, ui: &mut Ui, report: &ScheduleReport) -> bool {
        let has_storeys = !self.doc().storeys().is_empty();
        let tags: Vec<(String, String)> =
            self.doc().tags.iter().map(|t| (t.id.clone(), t.name.clone())).collect();
        let has_tags = !tags.is_empty();
        let mut export = false;

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = ROW;
            let by_storey_lbl = self.tr("panel.schedule.by_storey").to_owned();
            let cb = ui.add_enabled(
                has_storeys,
                Checkbox::new(
                    &mut self.schedule_ui.group_by_storey,
                    by_storey_lbl,
                ),
            );
            cb.on_disabled_hover_text(self.tr("panel.schedule.by_storey_empty"));

            let cur_label = match self.schedule_ui.tag_filter.as_deref() {
                None => self.tr("panel.schedule.all_tags").to_owned(),
                Some("") => self.tr("panel.schedule.untagged").to_owned(),
                Some(id) => tags
                    .iter()
                    .find(|(tid, _)| tid == id)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| self.tr("panel.schedule.all_tags").to_owned()),
            };
            let tag_resp = ui.add_enabled_ui(has_tags, |ui| {
                ComboBox::from_id_salt("schedule_tag_filter")
                    .selected_text(cur_label)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                self.schedule_ui.tag_filter.is_none(),
                                self.tr("panel.schedule.all_tags"),
                            )
                            .clicked()
                        {
                            self.schedule_ui.tag_filter = None;
                        }
                        if ui
                            .selectable_label(
                                self.schedule_ui.tag_filter.as_deref() == Some(""),
                                self.tr("panel.schedule.untagged"),
                            )
                            .clicked()
                        {
                            self.schedule_ui.tag_filter = Some(String::new());
                        }
                        for (tid, tname) in &tags {
                            let active = self.schedule_ui.tag_filter.as_deref() == Some(tid.as_str());
                            if ui.selectable_label(active, tname).clicked() {
                                self.schedule_ui.tag_filter = Some(tid.clone());
                            }
                        }
                    });
            });
            tag_resp.response.on_disabled_hover_text(self.tr("panel.schedule.tag_empty"));

            let btn = ui
                .add_enabled(
                    !report.rows.is_empty(),
                    Button::new(self.tr("panel.schedule.export_csv")).min_size(vec2(0.0, ROW)),
                )
                .on_disabled_hover_text(self.tr("panel.schedule.export_empty"));
            if btn.clicked() {
                export = true;
            }
        });
        export
    }

    fn schedule_summary_ui(&self, ui: &mut Ui, r: &ScheduleReport) {
        let u = r.unit;
        Frame::NONE
            .fill(LIGHT_CAD.panel_stroke.gamma_multiply(0.35))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(self.tr_args(
                        "panel.schedule.summary_count",
                        &[("count", &r.total_count.to_string())],
                    ))
                    .strong()
                    .size(12.0),
                );
                if r.wall_area_mm2 > 0.0 || r.wall_volume_mm3 > 0.0 {
                    ui.label(
                        RichText::new(self.tr_args(
                            "panel.schedule.summary_wall",
                            &[
                                ("area", &format_area(u, r.wall_area_mm2)),
                                ("vol", &format_volume(u, r.wall_volume_mm3)),
                                ("unit", u.code()),
                            ],
                        ))
                        .size(11.5),
                    );
                }
                if r.slab_area_mm2 > 0.0 || r.slab_volume_mm3 > 0.0 {
                    ui.label(
                        RichText::new(self.tr_args(
                            "panel.schedule.summary_slab",
                            &[
                                ("area", &format_area(u, r.slab_area_mm2)),
                                ("vol", &format_volume(u, r.slab_volume_mm3)),
                                ("unit", u.code()),
                            ],
                        ))
                        .size(11.5),
                    );
                }
                if r.total_volume_mm3 > 0.0 {
                    ui.label(
                        RichText::new(self.tr_args(
                            "panel.schedule.summary_volume",
                            &[("vol", &format_volume(u, r.total_volume_mm3)), ("unit", u.code())],
                        ))
                        .size(11.5)
                        .color(LIGHT_CAD.muted),
                    );
                }
            });
    }

    fn schedule_row_ui(
        &self,
        ui: &mut Ui,
        row: &ScheduleRow,
        unit: LengthUnit,
        selection: &[String],
    ) -> Option<(Vec<String>, bool)> {
        let selected = !row.node_ids.is_empty() && row.node_ids.iter().all(|id| selection.contains(id));
        let bg = if selected {
            LIGHT_CAD.accent.gamma_multiply(0.14)
        } else {
            egui::Color32::TRANSPARENT
        };
        let stroke = if selected {
            Stroke::new(1.0, LIGHT_CAD.accent)
        } else {
            Stroke::new(0.5, LIGHT_CAD.panel_stroke)
        };
        let name = row.name_key.as_deref().map_or(row.name.as_str(), |k| self.tr(k));
        let cat = self.tr(kind_key(row.kind));
        let metrics = self.row_metrics_text(row, unit);
        let resp = Frame::NONE
            .fill(bg)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_min_height(ROW);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("[{cat}] {name}")).size(12.5).strong());
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("× {}", row.count)).size(12.0).strong());
                    });
                });
                let mut detail = row.spec.clone();
                if !metrics.is_empty() {
                    if !detail.is_empty() {
                        detail.push_str("  ·  ");
                    }
                    detail.push_str(&metrics);
                }
                if !detail.is_empty() {
                    ui.label(RichText::new(detail).size(11.5).color(LIGHT_CAD.muted));
                }
            })
            .response
            .interact(Sense::click())
            .on_hover_text(self.tr("panel.schedule.click_select_tip"));
        if resp.clicked() {
            let multi = ui.input(|i| i.modifiers.shift || i.modifiers.command);
            return Some((row.node_ids.clone(), multi));
        }
        None
    }

    fn row_metrics_text(&self, row: &ScheduleRow, u: LengthUnit) -> String {
        let mut parts = Vec::new();
        if let Some(len) = row.length_mm {
            parts.push(self.tr_args(
                "panel.schedule.metric_length",
                &[("val", &u.format_mm(len)), ("unit", u.code())],
            ));
        }
        if let Some(area) = row.area_mm2 {
            parts.push(self.tr_args(
                "panel.schedule.metric_area",
                &[("val", &format_area(u, area)), ("unit", u.code())],
            ));
        }
        if let Some(vol) = row.volume_mm3 {
            parts.push(self.tr_args(
                "panel.schedule.metric_volume",
                &[("val", &format_volume(u, vol)), ("unit", u.code())],
            ));
        }
        parts.join(" / ")
    }

    pub(super) fn select_schedule_ids(&mut self, ids: &[String], multi: bool) {
        let valid: Vec<String> = ids
            .iter()
            .filter(|id| self.doc().find(id).is_some())
            .cloned()
            .collect();
        if valid.is_empty() {
            return;
        }
        self.sub_sel = None;
        self.clear_selected_instance();
        self.gizmo.prompt = None;
        self.mat.live_preview = None;
        if let Some(first) = valid.first() {
            self.group_reach(first);
        }
        if multi {
            let all_sel = valid.iter().all(|id| self.session.selection.contains(id));
            if all_sel {
                self.session.selection.retain(|id| !valid.contains(id));
            } else {
                for id in valid {
                    if !self.session.selection.contains(&id) {
                        self.session.selection.push(id);
                    }
                }
            }
        } else {
            self.session.selection = valid;
        }
    }

    pub(super) fn schedule_csv_bytes(&self, report: &ScheduleReport) -> Vec<u8> {
        let i18n = &self.i18n;
        let kind = |k: ScheduleKind| i18n.t(kind_key(k));
        let translate = |k: &str| Some(i18n.t(k).to_owned());
        let labels = CsvLabels {
            storey: i18n.t("panel.schedule.col_storey"),
            category: i18n.t("panel.schedule.col_category"),
            name: i18n.t("panel.schedule.col_name"),
            spec: i18n.t("panel.schedule.col_spec"),
            count: i18n.t("panel.schedule.col_count"),
            length: i18n.t("panel.schedule.col_length"),
            area: i18n.t("panel.schedule.col_area"),
            volume: i18n.t("panel.schedule.col_volume"),
            unassigned_storey: i18n.t("panel.storeys.none"),
            kind: &kind,
            translate: Some(&translate),
        };
        schedule_csv(report, &labels)
    }

    fn export_schedule_csv(&mut self, ctx: &egui::Context, report: &ScheduleReport) {
        let bytes = self.schedule_csv_bytes(report);
        let name = self
            .file
            .current_file
            .as_deref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .map_or_else(|| "schedule.csv".to_owned(), |s| format!("{s}-schedule.csv"));
        #[cfg(target_arch = "wasm32")]
        {
            let msg = self.tr_args("msg.schedule.exported", &[("file", &name)]);
            crate::web::save_bytes(ctx.clone(), name, bytes, false, Some(msg));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            let Some(path) = rfd::FileDialog::new()
                .add_filter("CSV", &["csv"])
                .set_file_name(&name)
                .save_file()
            else {
                return;
            };
            match std::fs::write(&path, bytes) {
                Ok(()) => {
                    let p = path.display().to_string();
                    let msg = self.tr_args("msg.schedule.exported", &[("file", &p)]);
                    self.set_ok(msg);
                }
                Err(e) => {
                    let msg = self.tr_args("err.schedule.export_failed", &[("e", &e.to_string())]);
                    self.set_err(msg);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "schedule_ui_tests.rs"]
mod tests;
