//! 網格造型對話框（0.38.0）：QEM 簡化／抽殼／倒角／細分曲面。
//! 套用到選取的單一實體，結果寫回同一物件（單筆 Undo）。

use crate::{App, SceneNode};
use eframe::egui;
use geom::{Geom, WeldedMesh, encode_mesh_b64, geom_key, hash_text};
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

impl App {
    fn modeling_selected_mesh(&self) -> Result<(String, WeldedMesh), String> {
        let id = self
            .session
            .selection
            .first()
            .cloned()
            .ok_or_else(|| self.tr("modeling.need_select").to_owned())?;
        let geom = match self.session.doc.find(&id) {
            Some(SceneNode::Solid(s)) => s.geom.clone(),
            _ => return Err(self.tr("modeling.need_select").to_owned()),
        };
        if let Geom::Mesh { data, .. } = &geom {
            let m = geom::decode_mesh_b64(data)?;
            return Ok((id, m));
        }
        let key = geom_key(&geom);
        match self.meshes.get(&key) {
            Some(dm) => Ok((id, geom::mesh_ops::weld(&dm.positions, &dm.indices))),
            None => Err(self.tr("modeling.mesh_pending").to_owned()),
        }
    }

    fn modeling_apply(&mut self, kind: &str) {
        let (id, mesh) = match self.modeling_selected_mesh() {
            Ok(v) => v,
            Err(e) => {
                self.set_err(e);
                return;
            }
        };
        let st = self.modeling.clone();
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
                self.exec(Command::ReplaceMesh { id, data, hash });
            }
            Ok(_) => self.set_err(self.tr("modeling.empty").to_owned()),
            Err(e) => self.set_err(e),
        }
    }

    pub(crate) fn modeling_window_ui(&mut self, ctx: &egui::Context) {
        if !self.modeling.open {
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
                        egui::DragValue::new(&mut self.modeling.ratio_pct)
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
                        egui::DragValue::new(&mut self.modeling.thickness)
                            .range(0.1..=100.0)
                            .speed(0.1)
                            .suffix(" mm"),
                    );
                    let open_label = self.tr("modeling.open_top").to_owned();
                    ui.checkbox(&mut self.modeling.open_top, open_label);
                    if ui.button(self.tr("modeling.apply")).clicked() {
                        apply = Some("shell");
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(self.tr("modeling.bevel"));
                    ui.add(
                        egui::DragValue::new(&mut self.modeling.bevel_width)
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
                    ui.add(egui::DragValue::new(&mut self.modeling.levels).range(1..=3));
                    if ui.button(self.tr("modeling.apply")).clicked() {
                        apply = Some("subsurf");
                    }
                });
            });
        self.modeling.open = open;
        if let Some(kind) = apply {
            self.modeling_apply(kind);
        }
    }
}
