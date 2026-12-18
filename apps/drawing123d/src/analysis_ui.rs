//! 剖面查詢／接觸檢查對話框（0.38.0）：入口在「測量/標註」選單，
//! 網頁版與桌面版都可見可用（原剖面入口在 AI 面板，WASM 看不到）。

use crate::App;
use automation::analysis::{ContactClass, ContactPair, SectionReport, section_doc};
use automation::lint::{LintOptions, lint_doc};
use automation::{Api, Paths};
use eframe::egui::{self, RichText};

#[derive(Default)]
pub(crate) struct AnalysisState {
    pub section_open: bool,
    pub contact_open: bool,
    pub section_z: f64,
    pub section_result: Option<SectionReport>,
    pub contacts: Option<Vec<ContactPair>>,
}

impl App {
    fn analysis_run_section(&mut self) {
        let mut api = Api::new(Paths::unrestricted());
        self.analysis.section_result = Some(section_doc(
            &self.session.doc,
            &mut api.kernel,
            2,
            self.analysis.section_z,
        ));
    }

    fn analysis_run_contacts(&mut self) {
        let mut api = Api::new(Paths::unrestricted());
        let report = lint_doc(&self.session.doc, &mut api.kernel, &LintOptions::default());
        self.analysis.contacts = Some(report.contacts);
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

    pub(crate) fn analysis_windows_ui(&mut self, ctx: &egui::Context) {
        if self.analysis.section_open {
            let mut open = true;
            let mut run = false;
            let title = self.tr("analysis.section").to_owned();
            egui::Window::new(title)
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(self.tr("analysis.section_z"));
                        ui.add(
                            egui::DragValue::new(&mut self.analysis.section_z)
                                .speed(1.0)
                                .suffix(" mm"),
                        );
                        if ui.button(self.tr("analysis.section_run")).clicked() {
                            run = true;
                        }
                    });
                    if let Some(sec) = &self.analysis.section_result {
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
            self.analysis.section_open = open;
        }
        if self.analysis.contact_open {
            let mut open = true;
            let mut run = false;
            let title = self.tr("analysis.contact_check").to_owned();
            // 分類名稱先取好，避免閉包內借用衝突
            let labels: Vec<String> = self
                .analysis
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
                    match &self.analysis.contacts {
                        None => {
                            ui.label(self.tr("analysis.contact_hint"));
                        }
                        Some(cs) if cs.is_empty() => {
                            ui.label(self.tr("analysis.contact_empty"));
                        }
                        Some(cs) => {
                            egui::ScrollArea::vertical()
                                .max_height(320.0)
                                .show(ui, |ui| {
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
            self.analysis.contact_open = open;
        }
    }
}
