//! 匯入 2D（SVG／DXF）：選檔、SVG 來源（匯入比例）對話框與匯入後取景。
use crate::App;
use eframe::egui::{self, Context, Key, RichText};
use geom::import2d::{detect_svg_source, is_svg, parse_2d, Import2d, SvgSource};
use geom::BBox;
use session::Command;
use ui_kit::LIGHT_CAD;

/// 來源選項：（來源、標題 key、說明 key），顯示時才翻譯。
const SOURCES: [(SvgSource, &str, &str); 3] = [
    (SvgSource::Illustrator, "dialog.svg_source.illustrator", "dialog.svg_source.illustrator_sub"),
    (SvgSource::Inkscape, "dialog.svg_source.inkscape", "dialog.svg_source.inkscape_sub"),
    (SvgSource::Actual, "dialog.svg_source.actual", "dialog.svg_source.actual_sub"),
];

/// 等待使用者選擇 SVG 來源的匯入。
pub(crate) struct Svg2dDialog {
    file: String,
    name: String,
    text: String,
    source: SvgSource,
    parsed: Result<Import2d, String>,
}

impl App {
    pub(crate) fn import_2d(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new().add_filter(self.i18n.t("dialog.import2d.filter"), &["svg", "dxf"]).pick_file() else {
                return;
            };
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    self.import_failed(e);
                    return;
                }
            };
            let file = path.file_name().and_then(|s| s.to_str()).unwrap_or("2D").to_owned();
            self.apply_import_2d_bytes(&file, &bytes);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let filter = self.i18n.t("dialog.import2d.filter").to_owned();
            let ctx = self.last_ctx.clone();
            if let Some(ctx) = ctx {
                crate::web::pick_file(ctx, filter, vec!["svg", "dxf"], |name, bytes| {
                    crate::web::WebAction::Import2d { name, bytes }
                });
            }
        }
    }

    pub(crate) fn apply_import_2d_bytes(&mut self, file: &str, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes).into_owned();
        let name = std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or("2D").to_owned();
        if is_svg(file, &text) {
            let source = detect_svg_source(&text);
            let parsed = parse_2d(&text, file, Some(source));
            match parsed {
                Err(e) => self.import_failed(e),
                ok => self.svg_dialog = Some(Svg2dDialog { file: file.to_owned(), name, text, source, parsed: ok }),
            }
        } else {
            match parse_2d(&text, file, None) {
                Ok(r) => self.apply_import_2d(file, name, r),
                Err(e) => self.import_failed(e),
            }
        }
    }

    /// 匯入失敗；原因來自底層（目前仍是中文），原樣帶入。
    fn import_failed(&mut self, e: impl std::fmt::Display) {
        let msg = self.tr_args("err.import2d.failed", &[("error", &e.to_string())]);
        self.set_err(msg);
    }

    fn apply_import_2d(&mut self, file: &str, name: String, r: Import2d) {
        self.sketch_session = None;
        self.feature_session = None;
        self.feature_preview = None;
        self.pending_verify = None;
        self.arrange = None;
        self.input.armed = None;
        self.sub_sel = None;
        self.gizmo.cancel();
        let [w, h] = r.size;
        let (ws, hs, reason) = (format!("{w:.1}"), format!("{h:.1}"), crate::core_msg::localize_all(&self.i18n, &r.reason));
        let message = self.tr_args("msg.import2d.done", &[("file", file), ("w", &ws), ("h", &hs), ("reason", &reason)]);
        let rev = self.doc_rev;
        let contours = r.face.then_some(r.contours);
        self.exec(Command::Import2d { name, entities: r.entities, contours });
        if rev != self.doc_rev {
            self.set_ok(message);
            // 草圖不在實體包圍盒內，另以匯入尺寸取景（圖面已置中於原點）
            let half = [(w * 0.5).max(1.0), (h * 0.5).max(1.0)];
            self.fit_sketch_box = Some(BBox { min: [-half[0], -half[1], 0.0], max: [half[0], half[1], 0.0] });
        }
    }

    /// SVG 來源選擇視窗（Enter 確定、Esc 取消）。
    pub(crate) fn svg_dialog_ui(&mut self, ctx: &Context) {
        if let Some(b) = self.fit_sketch_box.take() {
            let now = ctx.input(|i| i.time);
            self.camera.animate_fit_bbox(&b, self.last_vp_aspect, now);
            ctx.request_repaint();
        }
        let Some(d) = &mut self.svg_dialog else { return };
        let mut confirm = ctx.input(|i| i.key_pressed(Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(Key::Escape));
        let before = d.source;
        egui::Modal::new(egui::Id::unique("svg_source_dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(self.i18n.t("dialog.svg_source.title")).strong().size(15.0));
            ui.label(RichText::new(self.i18n.t_args("dialog.svg_source.prompt", &[("file", &d.file)])).size(12.0));
            match &d.parsed {
                Ok(r) => {
                    let (w, h) = (format!("{:.2}", r.size[0]), format!("{:.2}", r.size[1]));
                    let (closed, open) = (r.closed_count.to_string(), r.open_count.to_string());
                    let text = self.i18n.t_args(
                        "dialog.svg_source.preview",
                        &[("w", &w), ("h", &h), ("closed", &closed), ("open", &open)],
                    );
                    ui.label(RichText::new(text).strong().size(12.5).color(LIGHT_CAD.accent));
                }
                Err(e) => {
                    let e = crate::core_msg::localize_all(&self.i18n, e);
                    ui.label(RichText::new(e).size(12.5).color(egui::Color32::from_rgb(190, 40, 40)));
                }
            }
            ui.add_space(4.0);
            for (source, title, sub) in SOURCES {
                ui.radio_value(&mut d.source, source, self.i18n.t(title));
                ui.indent(title, |ui| ui.label(RichText::new(self.i18n.t(sub)).size(11.0).color(LIGHT_CAD.muted)));
            }
            ui.add_space(4.0);
            ui.label(RichText::new(self.i18n.t("dialog.svg_source.note")).size(11.0).color(LIGHT_CAD.muted));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.add_enabled(d.parsed.is_ok(), egui::Button::new(self.i18n.t("dialog.confirm.ok"))).clicked();
                cancel |= ui.button(self.i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if d.source != before {
            d.parsed = parse_2d(&d.text, &d.file, Some(d.source));
        }
        if cancel {
            self.svg_dialog = None;
            self.set_ok(self.i18n.t("msg.import2d.cancelled").to_owned());
        } else if confirm
            && d.parsed.is_ok()
            && let Some(Svg2dDialog { file, name, parsed: Ok(r), .. }) = self.svg_dialog.take()
        {
            self.apply_import_2d(&file, name, r);
        }
    }

    pub(crate) fn face_to_sketch(&mut self) {
        if let Some(id) = self.session.selection.first().cloned() {
            self.sub_sel = None;
            self.exec(Command::FaceToSketch { id });
        }
    }
}
