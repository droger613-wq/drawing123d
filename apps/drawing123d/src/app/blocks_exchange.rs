//! 匯入與匯出 Blockly 檔：選檔、存檔、放進文件（單筆復原）。

use super::state::App;
use crate::blocks::{Incoming, arrange};
use logic_ast::{LoadError, Workspace, definitions};
use session::Command;

impl App {
    /// 選檔；網頁版選好之後才回來。
    pub(super) fn blocks_pick_file(&mut self) {
        let filter = self.tr("dialog.filter.blockly").to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new().add_filter(filter, &["json", "xml", "blockly"]).pick_file() else {
                return;
            };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match std::fs::read(&path) {
                Ok(bytes) => self.blocks_import(name, &bytes),
                Err(e) => self.set_err(e.to_string()),
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.last_ctx.clone() {
            crate::web::pick_file(ctx, filter, vec!["json", "xml", "blockly"], |name, bytes| {
                crate::web::WebAction::ImportBlocks { name, bytes }
            });
        }
    }

    /// 讀進來；已經有積木時先問要放旁邊還是取代。
    pub(crate) fn blocks_import(&mut self, name: String, bytes: &[u8]) {
        if let Some(key) = self.interact_blocked() {
            return self.set_err(self.tr(key).to_owned());
        }
        let read = std::str::from_utf8(bytes).map_err(|_| LoadError::Syntax(0)).and_then(Workspace::read_any);
        let mut ws = match read {
            Ok(ws) if !ws.stacks.is_empty() => ws,
            Ok(_) => return self.set_err(self.tr_args("err.blocks.file_none", &[("file", &name)])),
            Err(LoadError::TooDeep) => return self.set_err(self.tr_args("err.blocks.file_deep", &[("file", &name)])),
            Err(_) => return self.set_err(self.tr_args("err.blocks.file_bad", &[("file", &name)])),
        };
        let model = self.blocks_model();
        let count = ws.blocks().len();
        let lost = ws.relink(&model.look.names());
        let started = ws.add_start();
        let unknown = ws.unknown_kinds();
        let mut report = self.tr_args("msg.blocks.imported", &[("count", &count.to_string())]);
        if started {
            report += self.tr("msg.blocks.import_start");
        }
        if !unknown.is_empty() {
            let count: usize = unknown.values().sum();
            let mut kinds = unknown.keys().take(3).cloned().collect::<Vec<_>>().join(", ");
            if unknown.len() > 3 {
                kinds += "…";
            }
            report += &self.tr_args("msg.blocks.import_unknown", &[("count", &count.to_string()), ("kinds", &kinds)]);
        }
        if lost > 0 {
            report += &self.tr_args("msg.blocks.import_lost", &[("count", &lost.to_string())]);
        }
        let incoming = Incoming { name, ws, report };
        if model.ws.stacks.is_empty() {
            self.blocks_accept(incoming, true);
        } else {
            self.blocks.stop();
            self.blocks.incoming = Some(incoming);
        }
    }

    pub(super) fn blocks_accept(&mut self, incoming: Incoming, replace: bool) {
        let (Some(ctx), model) = (self.last_ctx.clone(), self.blocks_model()) else { return };
        if model.broken {
            return self.set_err(self.tr("panel.blocks.broken").to_owned());
        }
        let Incoming { name, ws: mut new, report } = incoming;
        let mut ws = if replace { Workspace::default() } else { model.ws.clone() };
        ws.adopt(&mut new);
        self.with_blocks(|c| c.lay(&ctx, &new.clone(), |m| arrange(m, &ws, &mut new)));
        let first = new.stacks.first().and_then(|s| s.first()).map(|b| b.id.clone());
        let extra = new.extra.clone();
        ws.absorb(new);
        if replace {
            ws.extra = extra;
        }
        let workspace = ws.to_json();
        // 接得太長時存得進去卻讀不回來
        if Workspace::from_json(&workspace).is_err() {
            return self.set_err(self.tr_args("err.blocks.file_deep", &[("file", &name)]));
        }
        self.exec(Command::SetInteractLogic { workspace });
        if self.status_is_err() {
            return;
        }
        self.blocks.selected = first;
        self.with_blocks(|c| c.fit(&ctx));
        self.set_ok(report);
    }

    pub(super) fn blocks_export(&mut self) {
        let model = self.blocks_model();
        let text = model.ws.export(&model.look.names());
        self.blocks_save("blocks.json", "json", text);
    }

    pub(super) fn blocks_export_definitions(&mut self) {
        let text = definitions(&|key| self.tr(&format!("panel.blocks.{key}")).to_owned());
        let note = self.tr("panel.blocks.file_defs_note").to_owned();
        self.blocks_save("drawing123d-blocks.js", "js", format!("// {note}\n{text}"));
    }

    fn blocks_save(&mut self, name: &str, kind: &str, text: String) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let filter = self.tr("dialog.filter.blockly").to_owned();
            let Some(path) = rfd::FileDialog::new().set_file_name(name).add_filter(filter, &[kind]).save_file() else {
                return;
            };
            match std::fs::write(&path, text) {
                Ok(()) => self.set_ok(self.tr_args("msg.blocks.saved", &[("file", &path.display().to_string())])),
                Err(e) => self.set_err(e.to_string()),
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.last_ctx.clone() {
            let _ = kind;
            let done = self.tr_args("msg.blocks.saved", &[("file", name)]);
            crate::web::save_bytes(ctx, name.to_owned(), text.into_bytes(), false, Some(done));
        }
    }
}
