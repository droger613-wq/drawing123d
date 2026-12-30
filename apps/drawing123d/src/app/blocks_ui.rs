//! 「互動積木」的 adapter：編輯器面板、在 3D 畫面點物件填欄位、亮起用到的物件。

use super::interact_ui::Cursor;
use super::state::App;
use crate::anim_export_ui::ExportFocus;
use crate::blocks::text::Lookup;
use crate::blocks::{BlocksCore, BlocksCtx, BlocksExit, FieldAt, Model};
use doc::logic_object;
use eframe::egui;
use geom::anim::AnimTarget;
use geom::interact::draggable_node;
use logic_ast::{FieldKind, Workspace, check};
use session::Command;
use std::rc::Rc;

impl App {
    pub(crate) fn blocks_toggle(&mut self) {
        self.guide_close();
        self.blocks.stop();
        self.blocks.open = !self.blocks.open;
        self.blocks.active = self.blocks.open;
    }

    pub(super) fn blocks_model(&mut self) -> Rc<Model> {
        if let Some((rev, m)) = &self.blocks.model
            && *rev == self.doc_rev
        {
            return m.clone();
        }
        let scene = self.interact_scene();
        let doc = &self.session.doc;
        let text = &doc.interact.logic;
        let read = if text.is_empty() { Ok(Workspace::default()) } else { Workspace::from_json(text) };
        let broken = read.is_err();
        let ws = read.unwrap_or_default();
        let look = Lookup::new(doc, &scene, self.i18n.t("panel.scene.first"));
        let model = Rc::new(Model { issues: check(&ws, &look.refs), ws, look, broken });
        self.blocks.model = Some((self.doc_rev, model.clone()));
        model
    }

    fn with_blocks<R>(&mut self, f: impl FnOnce(&mut BlocksCtx) -> R) -> R {
        let model = self.blocks_model();
        let blocked = self.interact_blocked();
        let target = self.interact_target().map(|t| logic_object(&t));
        if blocked.is_some() {
            self.blocks.stop();
        }
        let mut exits = Vec::new();
        let lit = self.interact.play().map(|p| p.lit());
        let core = BlocksCore { i18n: &self.i18n, model: &model, target, blocked, lit };
        let out = f(&mut BlocksCtx { state: &mut self.blocks, core, exits: &mut exits });
        for exit in exits {
            match exit {
                BlocksExit::Set(ws) => self.exec(Command::SetInteractLogic { workspace: ws.to_json() }),
                BlocksExit::Play => self.play_start(),
                BlocksExit::Stop => {
                    self.blocks.prep = None;
                    self.interact_stop();
                }
                BlocksExit::ExportHtml => self.open_anim_export_for(true, None, ExportFocus::Logic),
                BlocksExit::ImportFile => self.blocks_pick_file(),
                BlocksExit::Accept(merged) => self.blocks_accept(*merged),
                BlocksExit::ExportFile => self.blocks_export(),
                BlocksExit::ExportDefinitions => self.blocks_export_definitions(),
                BlocksExit::Close => {
                    self.blocks.stop();
                    self.blocks.open = false;
                }
            }
        }
        out
    }

    /// 底部面板；要在停靠面板之前加入，才會跨整個寬度。
    pub(super) fn blocks_panel_ui(&mut self, ui: &mut egui::Ui) {
        if !self.blocks.open {
            return;
        }
        let max = (ui.available_height() * 0.7).max(200.0);
        let shown = egui::Panel::bottom("blocks_panel")
            .resizable(true)
            .default_size((max * 0.65).max(200.0))
            .size_range(160.0..=max)
            .frame(egui::Frame::NONE.fill(ui_kit::LIGHT_CAD.panel_bg).inner_margin(egui::Margin::symmetric(8, 6)))
            .show(ui, |ui| self.with_blocks(|c| c.panel_ui(ui)));
        let rect = shown.response.rect;
        ui.input(|i| {
            if i.pointer.any_pressed()
                && let Some(p) = i.pointer.interact_pos()
            {
                self.blocks.active = rect.contains(p) || self.blocks.menu_open();
            }
        });
    }

    pub(super) fn blocks_keys(&mut self, ctx: &egui::Context) -> bool {
        self.blocks.open && self.anim_output.anim_export_dialog.is_none() && self.with_blocks(|c| c.keys(ctx))
    }

    /// 選取的積木用到的物件在 3D 畫面亮起。
    pub(super) fn blocks_marks(&mut self) {
        if !self.blocks.marks_stale(self.doc_rev) {
            return;
        }
        self.blocks.marks.clear();
        let Some(id) = self.blocks.selected.clone().filter(|_| self.blocks.open) else { return };
        let model = self.blocks_model();
        let scene = self.interact_scene();
        let Some(b) = model.ws.find(&id) else { return };
        for f in b.def().map(|d| d.fields.as_slice()).unwrap_or_default() {
            let object = match f.kind {
                FieldKind::Object | FieldKind::Target => b.text(&f.name).to_owned(),
                FieldKind::Node | FieldKind::Path => {
                    model.look.node(b.text(&f.name)).map(|n| logic_object(&n.target)).unwrap_or_default()
                }
                _ => continue,
            };
            let Some(t) = scene.nodes.keys().find(|t| logic_object(t) == object) else { continue };
            let tops = self.session.doc.nodes.iter().map(|n| n.id());
            let top = tops.filter(|id| scene.is_ancestor_or_self(&AnimTarget::node(*id), t));
            self.blocks.marks.extend(top.map(str::to_owned));
        }
    }

    // ---------- 在 3D 畫面點物件 ----------

    /// 點到的東西要填進欄位的值；不能用時是 `None`。
    fn blocks_value_at(&mut self, c: Cursor, at: &FieldAt) -> Option<(String, String)> {
        let model = self.blocks_model();
        let kind = &model.ws.find(&at.block)?.def()?.fields.iter().find(|f| f.name == at.field)?.kind;
        let p = self.interact_pick(c)?;
        let scene = self.interact_scene();
        let node = draggable_node(&scene, &self.session.doc.interact, &p.leaf);
        let value = match kind {
            // 群組或組裝裡單獨會動的零件選那個零件，其他選整個物件
            FieldKind::Object | FieldKind::Target => logic_object(node.map_or(&AnimTarget::node(&p.top_id), |n| &n.target)),
            FieldKind::Node => model.look.node(&node?.id).filter(|n| !n.axes.is_empty())?.id.clone(),
            FieldKind::Path => model.look.node(&node?.id).filter(|n| n.path)?.id.clone(),
            _ => return None,
        };
        Some((value, p.top_id))
    }

    pub(super) fn blocks_pick_hover(&mut self, c: Cursor) -> bool {
        let Some(at) = self.blocks.picking.clone() else { return false };
        self.hover_sub = None;
        self.face_snap_hover = None;
        self.hovered_top_id = self.blocks_value_at(c, &at).map(|v| v.1);
        true
    }

    pub(super) fn blocks_pick_click(&mut self, c: Cursor) -> bool {
        let Some(at) = self.blocks.picking.clone() else { return false };
        match self.blocks_value_at(c, &at) {
            Some((value, _)) => {
                self.blocks.picking = None;
                self.hovered_top_id = None;
                self.with_blocks(|c| c.choose(&at, &value));
            }
            None => {
                let msg = self.tr("msg.blocks.pick_none").to_owned();
                self.set_ok(msg);
            }
        }
        true
    }
}

#[cfg(test)]
#[path = "blocks_tests.rs"]
mod tests;
