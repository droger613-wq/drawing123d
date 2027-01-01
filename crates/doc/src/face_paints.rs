//! 實體上個別的面自己的材質：存放、合併後保留、檔案版本判斷。

use crate::{Doc, FlatSolid, SceneNode, SolidNode, Transform, t_to_mat};
use geom::{FacePaint, MaterialSpec};
use glam::DVec3;

impl SolidNode {
    /// 整個實體與個別面用到的材質。
    pub fn mats(&self) -> impl Iterator<Item = &MaterialSpec> {
        self.mat.iter().chain(self.paints.iter().filter_map(|p| p.mat.as_ref()))
    }
}

impl Doc {
    pub fn set_face_paints(&mut self, id: &str, paints: Vec<FacePaint>) -> bool {
        let Some(SceneNode::Solid(s)) = self.find_mut(id) else { return false };
        s.paints = paints;
        true
    }

    /// 這些物件合併成放在 `t` 的一個實體後，原本塗過的面。
    pub(crate) fn paints_of(&self, ids: &[String], t: &Transform) -> Vec<FacePaint> {
        let to_new = t_to_mat(t).inverse();
        let moved = |f: &FlatSolid<'_>| {
            let m = to_new * f.world;
            let turn = m.inverse().transpose();
            let one = move |p: &FacePaint| FacePaint {
                point: m.transform_point3(DVec3::from_array(p.point)).to_array(),
                normal: turn.transform_vector3(DVec3::from_array(p.normal)).normalize_or_zero().to_array(),
                ..p.clone()
            };
            f.paints.iter().map(one).collect::<Vec<_>>()
        };
        self.flatten(false).iter().filter(|f| ids.iter().any(|id| id == f.top_id)).flat_map(moved).collect()
    }

    /// 匯出用：塗色配上材質定義與貼圖。
    pub fn export_paints(&self, paints: &[FacePaint]) -> Vec<geom::export_item::ExportPaint> {
        let one = |look: &FacePaint| {
            let custom = self.resolve_custom(look.mat.as_ref()).cloned();
            let textures = geom::referenced_textures(&self.textures, custom.as_ref());
            geom::export_item::ExportPaint { look: look.clone(), custom, textures }
        };
        paints.iter().map(one).collect()
    }

    /// 有沒有舊版讀了會遺失的單面材質。
    pub(crate) fn has_face_paints(&self) -> bool {
        self.flatten(true).iter().any(|f| !f.paints.is_empty())
    }
}

#[cfg(test)]
#[path = "face_paints_tests.rs"]
mod tests;
