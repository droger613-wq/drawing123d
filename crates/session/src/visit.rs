//! 試玩時走進別的場景：文件暫時換成複本，結束時還原，不留復原也不算修改。

use crate::Session;
use doc::Doc;
use geom::Vec3;
use geom::interact::Entry;

impl Session {
    /// 走進 `scene`。每次都從試玩前的文件開始，離開再回來時一切重新開始。
    pub fn visit_scene(&mut self, scene: &str) -> Result<(), String> {
        let home = self.home().clone();
        let mut next = home.clone();
        next.switch_scene(scene)?;
        self.home.get_or_insert_with(|| Box::new(home));
        self.doc = next;
        self.selection.clear();
        Ok(())
    }

    /// 物件搬到入口；`bounds` 是它現在的外框。只在 [`Session::visit_scene`] 之後有作用。
    pub fn visit_arrive(&mut self, entry: &Entry, bounds: (Vec3, Vec3)) {
        if self.visiting() {
            self.doc.arrive(entry, bounds);
        }
    }

    /// 正在試玩，畫面上的文件是複本。
    pub fn visiting(&self) -> bool {
        self.home.is_some()
    }

    /// 使用者自己的文件；存檔要用這一份。
    pub fn home(&self) -> &Doc {
        self.home.as_deref().unwrap_or(&self.doc)
    }

    /// 回到試玩前的文件；沒有在別的場景時回 `false`。
    pub fn end_visit(&mut self) -> bool {
        let Some(home) = self.home.take() else { return false };
        self.doc = *home;
        self.selection.clear();
        true
    }
}
