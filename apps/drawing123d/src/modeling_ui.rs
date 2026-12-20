//! 網格造型對話框（0.38.0）：QEM 簡化／抽殼／倒角／細分曲面。
//! 套用到選取的單一實體，結果寫回同一物件（單筆 Undo）。

use crate::SceneNode;
use doc::Doc;
use i18n::I18n;
use std::collections::HashMap;
use eframe::egui;
use geom::{DisplayMesh, Geom, WeldedMesh, encode_mesh_b64, geom_key, hash_text};
use session::Command;

#[derive(Clone)]
pub(crate) struct ModelingState {
    pub open: bool,
    pub ratio_pct: f64,
    pub thickness: f64,
    pub open_top: bool,
    pub bevel_width: f64,
    pub levels: u32,
}

impl Default for ModelingState {
    fn default() -> Self {
        Self {
            open: false,
            ratio_pct: 50.0,
            thickness: 2.0,
            open_top: true,
            bevel_width: 1.0,
            levels: 1,
        }
    }
}


/// 網格造型唯讀 core：文件/選取/語系/網格參照。
/// 造型只碰 ModelingState，改文件走 Command 出口（單筆 Undo 不變）。
pub(crate) struct ModelingCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) selection: &'a [String],
    pub(crate) i18n: &'a I18n,
    pub(crate) meshes: &'a HashMap<String, DisplayMesh>,
}

pub(crate) enum ModelingExit {
    SetErr(String),
    Exec(Command),
}

pub(crate) struct ModelingCtx<'a> {
    pub(crate) state: &'a mut ModelingState,
    pub(crate) core: ModelingCore<'a>,
    pub(crate) exits: &'a mut Vec<ModelingExit>,
}

impl<'a> ModelingCtx<'a> {
    fn doc(&self) -> &'a Doc {
        self.core.doc
    }
    fn selection(&self) -> &'a [String] {
        self.core.selection
    }

    fn tr<'k>(&self, key: &'k str) -> &'k str {
        self.core.i18n.t(key)
    }
    fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }
    fn set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(ModelingExit::SetErr(msg.into()));
    }

    fn modeling_selected_mesh(&self) -> Result<(String, WeldedMesh), String> {
        let id = self.selection()
            .first()
            .cloned()
            .ok_or_else(|| self.tr("modeling.need_select").to_owned())?;
        let geom = match self.doc().find(&id) {
            Some(SceneNode::Solid(s)) => s.geom.clone(),
            _ => return Err(self.tr("modeling.need_select").to_owned()),
        };
        if let Geom::Mesh { data, .. } = &geom {
            let m = geom::decode_mesh_b64(data)?;
            return Ok((id, m));
        }
        let key = geom_key(&geom);
        match self.core.meshes.get(&key) {
            Some(dm) => Ok((id, geom::mesh_ops::weld(&dm.positions, &dm.indices))),
            None => Err(self.tr("modeling.mesh_pending").to_owned()),
        }
    }

    // 結果經 Command 出口寫回同一物件：exec 在 adapter 段落接縫執行，
    // 單筆 Undo 與狀態列順序不變，造型模組不直接碰 session。
    fn modeling_apply(&mut self, kind: &str) {
        let (id, mesh) = match self.modeling_selected_mesh() {
            Ok(v) => v,
            Err(e) => {
                self.set_err(e);
                return;
            }
        };
        let st = self.state.clone();
        let result = match kind {
            "decimate" => {
                let cur = mesh.indices.len() / 3;
                let target = ((cur as f64 * st.ratio_pct / 100.0).round() as usize).max(4);
                geom::mesh_ops::decimate_qem(&mesh, target)
            }
            "shell" => geom::mesh_ops::shell_mesh(&mesh, st.thickness, st.open_top),
            "bevel" => geom::mesh_ops::bevel_mesh(&mesh, st.bevel_width),
            _ => geom::mesh_ops::subsurf_mesh(&mesh, st.levels),
        };
        match result {
            Ok(out) if !out.indices.is_empty() => {
                let data = encode_mesh_b64(&out);
                let hash = hash_text(&data);
                self.exits.push(ModelingExit::Exec(Command::ReplaceMesh { id, data, hash }));
            }
            Ok(_) => self.set_err(self.tr("modeling.empty").to_owned()),
            Err(e) => self.set_err(e),
        }
    }

    pub(crate) fn modeling_window_ui(&mut self, ctx: &egui::Context) {
        if !self.state.open {
            return;
        }
        let mut open = true;
        let mut apply: Option<&'static str> = None;
        let title = self.tr("modeling.title").to_owned();
        egui::Window::new(title)
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(self.tr("modeling.hint"));
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(self.tr("modeling.decimate"));
                    ui.add(
                        egui::DragValue::new(&mut self.state.ratio_pct)
                            .range(1.0..=99.0)
                            .suffix(" %"),
                    );
                    if ui.button(self.tr("modeling.apply")).clicked() {
                        apply = Some("decimate");
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(self.tr("modeling.shell"));
                    ui.add(
                        egui::DragValue::new(&mut self.state.thickness)
                            .range(0.1..=100.0)
                            .speed(0.1)
                            .suffix(" mm"),
                    );
                    let open_label = self.tr("modeling.open_top").to_owned();
                    ui.checkbox(&mut self.state.open_top, open_label);
                    if ui.button(self.tr("modeling.apply")).clicked() {
                        apply = Some("shell");
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(self.tr("modeling.bevel"));
                    ui.add(
                        egui::DragValue::new(&mut self.state.bevel_width)
                            .range(0.1..=100.0)
                            .speed(0.1)
                            .suffix(" mm"),
                    );
                    if ui.button(self.tr("modeling.apply")).clicked() {
                        apply = Some("bevel");
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(self.tr("modeling.subsurf"));
                    ui.add(egui::DragValue::new(&mut self.state.levels).range(1..=3));
                    if ui.button(self.tr("modeling.apply")).clicked() {
                        apply = Some("subsurf");
                    }
                });
            });
        self.state.open = open;
        if let Some(kind) = apply {
            self.modeling_apply(kind);
        }
    }
}
