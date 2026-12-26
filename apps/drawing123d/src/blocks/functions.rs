//! 自訂函式：清單裡執行它的積木，以及選取定義時編輯參數。

use super::BlocksCtx;
use super::side::name_field;
use eframe::egui::{Button, RichText, Ui};
use logic_ast::{Block, Function};
use ui_kit::LIGHT_CAD;

/// 參數太多時積木會放不下。
const MAX_PARAMS: usize = 10;

impl BlocksCtx<'_> {
    /// 每個函式一塊執行它的積木，後面是它的參數。
    pub(super) fn function_items(&mut self, ui: &mut Ui) {
        let list = self.core.model.ws.functions();
        if list.is_empty() {
            ui.label(RichText::new(self.tr("panel.blocks.no_functions")).color(LIGHT_CAD.muted).size(12.0));
        }
        for f in &list {
            let ws = self.only_variables();
            let b = Block::call(f, &mut ws.fresh_ids());
            let name = self.core.i18n.t_args("panel.blocks.run_function", &[("name", &f.name)]);
            self.palette_item(ui, ws, b, &name);
            for (id, name) in &f.params {
                let ws = self.only_variables();
                let Some(mut b) = Block::create("variables_get", &mut ws.fresh_ids()) else { continue };
                b.set_variable("VAR", id);
                self.palette_item(ui, ws, b, &format!("{} {name}", f.name));
            }
        }
    }

    pub(super) fn params_ui(&mut self, ui: &mut Ui, f: &Function) {
        self.section(ui, "panel.blocks.params");
        let model = self.core.model;
        for (i, (var, name)) in f.params.iter().enumerate() {
            let uses = model.ws.param_uses(&f.block, var);
            ui.push_id(("param", &f.block, i), |ui| {
                ui.horizontal(|ui| {
                    if let Some(name) = name_field(ui, name) {
                        let mut ws = model.ws.clone();
                        ws.rename_param(&f.block, i, &name);
                        self.set(ws);
                    }
                    let tip = self.core.i18n.t_args("panel.blocks.var_used", &[("count", &uses.to_string())]);
                    let delete = Button::new(self.tr("panel.blocks.delete"));
                    if ui.add_enabled(uses == 0, delete).on_disabled_hover_text(tip).clicked() {
                        let mut ws = model.ws.clone();
                        ws.remove_param(&f.block, i);
                        self.set(ws);
                    }
                });
            });
        }
        let add = Button::new(self.tr("panel.blocks.param_add"));
        if ui.add_enabled(f.params.len() < MAX_PARAMS, add).on_hover_text(self.tr("panel.blocks.param_tip")).clicked() {
            let mut ws = model.ws.clone();
            ws.add_param(&f.block, &self.free_variable_name("panel.blocks.param_name"));
            self.set(ws);
        }
    }
}
