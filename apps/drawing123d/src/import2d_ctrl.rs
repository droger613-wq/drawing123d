//! 匯入 2D（SVG／DXF）：選檔、SVG 來源（匯入比例）對話框與匯入後取景。
use eframe::egui::{self, Context, Key, RichText};
use geom::import2d::{detect_svg_source, is_svg, parse_2d, Import2d, SvgSource};
use i18n::I18n;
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

/// 匯入 2D 的唯讀核心：語系與目前選取。
pub(crate) struct Import2dCore<'a> {
    pub(crate) i18n: &'a I18n,
    pub(crate) selection: &'a [String],
}

impl<'a> Import2dCore<'a> {
    fn tr(&self, key: &'a str) -> &'a str {
        self.i18n.t(key)
    }

    fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.i18n.t_args(key, args)
    }
}

/// 出口：狀態訊息與真正改文件的動作回 adapter 依序執行
/// （清暫態、exec、成功後取景的順序與原來一致，Undo 一步）。
// 匯入真正改文件的部分（清暫態、exec、成功取景）留在 adapter：
// 那是一次跨領域的狀態重置，順序與 Undo 一步的語意不能被拆散。
pub(crate) enum Import2dExit {
    SetOk(String),
    SetErr(String),
    ApplyImport { file: String, name: String, parsed: Import2d },
    FaceToSketch { id: String },
}

/// 可寫 context：只持有 SVG 來源對話框狀態，其餘走 core 與出口。
pub(crate) struct Import2dCtx<'a> {
    pub(crate) dialog: &'a mut Option<Svg2dDialog>,
    pub(crate) core: Import2dCore<'a>,
    pub(crate) exits: &'a mut Vec<Import2dExit>,
}

impl Import2dCtx<'_> {
    pub(crate) fn apply_import_2d_bytes(&mut self, file: &str, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes).into_owned();
        let name = std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or("2D").to_owned();
        if is_svg(file, &text) {
            let source = detect_svg_source(&text);
            let parsed = parse_2d(&text, file, Some(source));
            match parsed {
                Err(e) => self.import_failed(e),
                ok => *self.dialog = Some(Svg2dDialog { file: file.to_owned(), name, text, source, parsed: ok }),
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
        let msg = self.core.tr_args("err.import2d.failed", &[("error", &e.to_string())]);
        self.exits.push(Import2dExit::SetErr(msg));
    }

    fn apply_import_2d(&mut self, file: &str, name: String, parsed: Import2d) {
        self.exits.push(Import2dExit::ApplyImport { file: file.to_owned(), name, parsed });
    }

    /// SVG 來源選擇視窗（Enter 確定、Esc 取消）。
    pub(crate) fn svg_dialog_ui(&mut self, ctx: &Context) {
        let Some(mut d) = self.dialog.take() else { return };
        let mut confirm = ctx.input(|i| i.key_pressed(Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(Key::Escape));
        let before = d.source;
        egui::Modal::new(egui::Id::unique("svg_source_dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(self.core.tr("dialog.svg_source.title")).strong().size(15.0));
            ui.label(RichText::new(self.core.tr_args("dialog.svg_source.prompt", &[("file", &d.file)])).size(12.0));
            match &d.parsed {
                Ok(r) => {
                    let (w, h) = (format!("{:.2}", r.size[0]), format!("{:.2}", r.size[1]));
                    let (closed, open) = (r.closed_count.to_string(), r.open_count.to_string());
                    let text = self.core.tr_args(
                        "dialog.svg_source.preview",
                        &[("w", &w), ("h", &h), ("closed", &closed), ("open", &open)],
                    );
                    ui.label(RichText::new(text).strong().size(12.5).color(LIGHT_CAD.accent));
                }
                Err(e) => {
                    let e = crate::core_msg::localize_all(self.core.i18n, e);
                    ui.label(RichText::new(e).size(12.5).color(egui::Color32::from_rgb(190, 40, 40)));
                }
            }
            ui.add_space(4.0);
            for (source, title, sub) in SOURCES {
                ui.radio_value(&mut d.source, source, self.core.tr(title));
                ui.indent(title, |ui| ui.label(RichText::new(self.core.tr(sub)).size(11.0).color(LIGHT_CAD.muted)));
            }
            ui.add_space(4.0);
            ui.label(RichText::new(self.core.tr("dialog.svg_source.note")).size(11.0).color(LIGHT_CAD.muted));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.add_enabled(d.parsed.is_ok(), egui::Button::new(self.core.tr("dialog.confirm.ok"))).clicked();
                cancel |= ui.button(self.core.tr("dialog.confirm.cancel")).clicked();
            });
        });
        if d.source != before {
            d.parsed = parse_2d(&d.text, &d.file, Some(d.source));
        }
        if cancel {
            // 對話框已 take 出來，丟棄即關閉
            self.exits.push(Import2dExit::SetOk(self.core.tr("msg.import2d.cancelled").to_owned()));
        } else if confirm && d.parsed.is_ok() {
            if let Svg2dDialog { file, name, parsed: Ok(r), .. } = d {
                self.apply_import_2d(&file, name, r);
            }
        } else {
            *self.dialog = Some(d);
        }
    }

    pub(crate) fn face_to_sketch(&mut self) {
        if let Some(id) = self.core.selection.first().cloned() {
            self.exits.push(Import2dExit::FaceToSketch { id });
        }
    }
}
