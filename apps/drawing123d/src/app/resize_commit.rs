//! 沿世界軸的智慧縮放寫入文件：物體的方向併進幾何後，舊網格是舊方向的，
//! 在核心重算完成前直接沿用會先歪一下；形狀沒有變，所以把舊網格換到新座標先用。

use super::state::App;
use geom::geom_key;
use glam::{DMat4, DVec3};
use session::Command;

impl App {
    /// `SmartScaleWorld` 以外的指令照常執行。
    pub(crate) fn exec_world_resize(&mut self, cmd: Command) {
        let Command::SmartScaleWorld { id, factor, offset } = &cmd else {
            return self.exec(cmd);
        };
        let id = id.clone();
        let Some((old_key, old_world)) = self.solid_key_and_world(&id) else {
            return self.exec(cmd);
        };
        let origin = old_world.transform_point3(DVec3::ZERO);
        let change = DMat4::from_translation(origin + DVec3::from_array(*offset))
            * DMat4::from_scale(DVec3::from_array(*factor))
            * DMat4::from_translation(-origin);
        self.exec(cmd);
        if self.status_is_err() {
            return;
        }
        let Some((key, world)) = self.solid_key_and_world(&id) else { return };
        if self.meshes.contains_key(&key) {
            return;
        }
        if let Some(mesh) = self.meshes.get(&old_key) {
            let local = world.inverse() * change * old_world;
            let mesh = mesh.transformed(&local.to_cols_array());
            self.meshes.insert(key, mesh);
        }
    }

    fn solid_key_and_world(&self, id: &str) -> Option<(String, DMat4)> {
        let flat = self.doc().flatten(true).into_iter().find(|f| f.id == id)?;
        Some((geom_key(&flat.geom), flat.world))
    }
}
