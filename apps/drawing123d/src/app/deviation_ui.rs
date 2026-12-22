//! 偏差熱力圖接到 App：讀選取與顯示網格、需要時重算、開視窗。

use viewport::deviation::{compare, Deviation, DeviationError};
use crate::deviation_ui::Shown;
use doc::SceneNode;
use geom::{decode_mesh_b64, geom_key, Geom};
use super::state::App;

/// 目前選取是否可比對；不行時是說明原因的文字 key。
type Source = Result<Inputs, &'static str>;

struct Inputs {
    /// 原網格的節點 id。
    reference: String,
    signature: String,
}

impl App {
    /// 從目前選取找出「一個網格＋實體」。
    fn deviation_source(&self) -> Source {
        const NEED_TWO: &str = "analysis.deviation_need_two";
        let ids = self.selection();
        let [a, b] = ids.as_slice() else { return Err(NEED_TWO) };
        let is_mesh = |id: &String| {
            matches!(self.doc().find(id), Some(SceneNode::Solid(s)) if matches!(s.geom, Geom::Mesh { .. }))
        };
        let (reference, target) = match (is_mesh(a), is_mesh(b)) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            _ => return Err("analysis.deviation_need_mesh"),
        };
        let flats = crate::anim_ctrl::display_solids(self.doc(), &self.anim, self.explode_percent());
        let mut signature = String::new();
        let mut targets = 0;
        for f in &flats {
            if f.top_id != reference.as_str() && f.top_id != target.as_str() {
                continue;
            }
            if f.top_id == target.as_str() {
                if matches!(&*f.geom, Geom::Mesh { .. }) {
                    return Err("analysis.deviation_need_solid");
                }
                if !self.meshes.contains_key(&geom_key(&f.geom)) {
                    return Err("analysis.deviation_not_ready");
                }
                targets += 1;
            }
            signature.push_str(&format!("{}|{}|{:?};", f.top_id, geom_key(&f.geom), f.world.to_cols_array()));
        }
        if targets == 0 {
            return Err("analysis.deviation_need_solid");
        }
        Ok(Inputs { reference: reference.clone(), signature })
    }

    fn deviation_compute(&self, reference: &str) -> Result<Deviation, DeviationError> {
        let flats = crate::anim_ctrl::display_solids(self.doc(), &self.anim, self.explode_percent());
        let source = flats.iter().find(|f| f.top_id == reference).ok_or(DeviationError::Invalid)?;
        let Geom::Mesh { data, .. } = &*source.geom else { return Err(DeviationError::Invalid) };
        let mesh = decode_mesh_b64(data).map_err(|_| DeviationError::Invalid)?;
        let selection = self.selection();
        let targets: Vec<_> = flats
            .iter()
            .filter(|f| f.top_id != reference && selection.iter().any(|id| id == f.top_id))
            .filter_map(|f| self.meshes.get(&geom_key(&f.geom)).map(|m| (m, f.world)))
            .collect();
        compare(&mesh, &source.world, &targets)
    }

    /// 選取或幾何有變才重算；回傳不能比對的原因。
    fn deviation_refresh(&mut self) -> Option<&'static str> {
        let inputs = match self.deviation_source() {
            Ok(i) => i,
            Err(key) => {
                self.analysis.deviation.shown = None;
                return Some(key);
            }
        };
        let fresh = self.analysis.deviation.shown.as_ref().is_some_and(|s| s.signature == inputs.signature);
        if !fresh {
            let result = self.deviation_compute(&inputs.reference);
            self.analysis.deviation.shown =
                Some(Shown { signature: inputs.signature, reference: inputs.reference, result });
        }
        match self.analysis.deviation.shown.as_ref().map(|s| &s.result) {
            Some(Err(DeviationError::Apart)) => Some("analysis.deviation_apart"),
            Some(Err(DeviationError::Invalid)) => Some("analysis.deviation_failed"),
            _ => None,
        }
    }

    pub(crate) fn deviation_window_ui(&mut self, ctx: &egui::Context) {
        if !self.analysis.deviation.open {
            return;
        }
        let blocked = self.deviation_refresh();
        let mut state = std::mem::take(&mut self.analysis.deviation);
        let mut open = true;
        egui::Window::new(self.i18n().t("analysis.deviation"))
            .open(&mut open)
            .resizable(false)
            .default_width(280.0)
            .show(ctx, |ui| state.body(ui, self.i18n(), blocked));
        if !open {
            state.toggle();
        }
        self.analysis.deviation = state;
    }
}
