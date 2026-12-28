//! 試玩的物理：讀文件的設定，備好 `play::physics`。

use automation::physics::live::live_data;
use doc::Doc;
pub(crate) use play::physics::{Frame, PlayPhysics};
use serde_json::Value;

/// `setup` 是 `Doc::logic_setup` 的 `physics`。凹的物件要拆解，可能要幾秒，桌面在背景做。
pub(crate) fn start(doc: &Doc, setup: &Value) -> Result<PlayPhysics, String> {
    let mut api = automation::Api::new(automation::Paths::unrestricted());
    let data = live_data(doc, &mut api.kernel, setup, &|_| true).map_err(|e| e.message)?;
    PlayPhysics::new(data, &doc.anim_scene())
}

#[cfg(test)]
#[path = "physics_tests.rs"]
mod tests;
