//! 匯入與匯出 Blockly 檔的選單、確認視窗，以及匯入後的排列。

use super::layout::Maker;
use super::{BlocksCtx, BlocksExit};
use eframe::egui::{self, Align2, Button, Rect, RichText, Ui, Vec2, vec2};
use logic_ast::{Block, Stack, Workspace, position};
use ui_kit::LIGHT_CAD;

/// 讀好、還沒放進文件的檔案。
#[derive(Clone)]
pub(crate) struct Incoming {
    pub(crate) name: String,
    pub(crate) ws: Workspace,
    /// 有幾塊、匯入時改了什麼。
    pub(crate) report: String,
}

/// 和現有積木合在一起的結果。
pub(crate) struct Merged {
    pub(crate) name: String,
    pub(crate) ws: Workspace,
    pub(crate) report: String,
    /// 匯入的第一塊。
    pub(crate) first: Option<String>,
}

/// 兩串積木之間至少留多少。
const GAP: f32 = 24.0;

/// 把 `new` 放進 `base`：接在現有積木的下方，彼此不重疊。別的 Blockly 積木大小不同，
/// 照原來的位置常會疊在一起，所以保留左右關係，往下推到有空位。
fn arrange(maker: &Maker, base: &Workspace, new: &mut Workspace) {
    let corner = |s: &Stack| position(s.first()).map_or(Vec2::ZERO, |(x, y)| vec2(x as f32, y as f32));
    let area = |s: &Stack, at: Vec2| Rect::from_min_size(at.to_pos2(), maker.stack(s).1);
    let mut taken: Vec<Rect> = base.stacks.iter().map(|s| area(s, corner(s))).collect();
    let old = taken.iter().fold(Rect::NOTHING, |a, r| a.union(*r));
    let first = new.stacks.iter().map(corner).reduce(|a, b| a.min(b)).unwrap_or_default();
    let to = if old.is_positive() { old.left_bottom().to_vec2() + vec2(0.0, GAP * 2.0) } else { Vec2::splat(20.0) };
    new.stacks.sort_by(|a, b| corner(a).y.total_cmp(&corner(b).y));
    for s in &mut new.stacks {
        let mut r = area(s, corner(s) - first + to);
        // 每次都移到擋住的那一串下面，最多移過每一串一次
        while let Some(hit) = taken.iter().find(|t| t.expand(GAP / 2.0).intersects(r)) {
            r = r.translate(vec2(0.0, hit.bottom() + GAP - r.top()));
        }
        taken.push(r);
        if let Some(b) = s.first_mut() {
            place(b, r.min);
        }
    }
}

fn place(b: &mut Block, at: egui::Pos2) {
    b.extra.insert("x".into(), (at.x.round() as i64).into());
    b.extra.insert("y".into(), (at.y.round() as i64).into());
}

impl BlocksCtx<'_> {
    /// 「Blockly 檔」選單。
    pub(super) fn file_menu(&mut self, ui: &mut Ui) {
        let model = self.core.model;
        let broken = model.broken.then_some("panel.blocks.broken");
        let empty = model.ws.stacks.is_empty().then_some("panel.blocks.file_empty");
        ui.menu_button(self.tr("panel.blocks.file"), |ui| {
            let rows = [
                ("panel.blocks.file_import", self.core.blocked.or(broken), BlocksExit::ImportFile),
                ("panel.blocks.file_export", broken.or(empty), BlocksExit::ExportFile),
                ("panel.blocks.file_defs", None, BlocksExit::ExportDefinitions),
            ];
            for (key, reason, exit) in rows {
                let tip = self.tr(reason.unwrap_or(&format!("{key}_tip")));
                let r = ui.add_enabled(reason.is_none(), Button::new(self.tr(key)));
                if r.on_hover_text(&tip).on_disabled_hover_text(&tip).clicked() {
                    self.exits.push(exit);
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(self.tr("panel.blocks.file_tip"));
    }

    /// 放進剛讀好的檔案；已經有積木時先問要放下面還是取代。
    pub(super) fn incoming_ui(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.state.refit) {
            self.fit(ctx);
        }
        let Some(incoming) = self.state.incoming.clone() else { return };
        if self.core.model.ws.stacks.is_empty() {
            self.state.incoming = None;
            return self.merge(ctx, incoming, true);
        }
        let mut answer = None;
        egui::Window::new(self.tr("panel.blocks.file_import_title"))
            .id(egui::Id::unique("blocks_incoming"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(300.0)
            .show(ctx, |ui| {
                ui.set_max_width(320.0);
                ui.label(RichText::new(&incoming.name).strong());
                ui.label(&incoming.report);
                ui.label(RichText::new(self.tr("panel.blocks.file_ask")).color(LIGHT_CAD.muted).size(12.0));
                ui.horizontal(|ui| {
                    if ui.button(self.tr("panel.blocks.file_beside")).clicked() {
                        answer = Some(Some(false));
                    }
                    if ui.button(self.tr("panel.blocks.file_replace")).clicked() {
                        answer = Some(Some(true));
                    }
                    if ui.button(self.tr("panel.blocks.file_cancel")).clicked() {
                        answer = Some(None);
                    }
                });
            });
        if let Some(answer) = answer {
            self.state.incoming = None;
            if let Some(replace) = answer {
                self.merge(ctx, incoming, replace);
            }
        }
    }

    fn merge(&mut self, ctx: &egui::Context, incoming: Incoming, replace: bool) {
        let Incoming { name, ws: mut new, report } = incoming;
        let mut ws = if replace { Workspace::default() } else { self.core.model.ws.clone() };
        ws.adopt(&mut new);
        self.lay(ctx, &new.clone(), |m| arrange(m, &ws, &mut new));
        let first = new.stacks.first().and_then(|s| s.first()).map(|b| b.id.clone());
        if replace {
            ws.extra = std::mem::take(&mut new.extra);
        }
        ws.absorb(new);
        self.exits.push(BlocksExit::Accept(Box::new(Merged { name, ws, report, first })));
    }
}
