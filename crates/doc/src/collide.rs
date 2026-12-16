//! 碰撞檢查的文件接合（0.50.0，規劃 P1）：把可見實體攤成碰撞輸入。
//! 姿態一律由 `geom::anim` 求值，和播放、GLB、PNG 輸出用同一份計算。

use crate::Doc;
use geom::anim::AnimTarget;
use geom::anim::math::{self, M4};
use geom::collide_plan::{CollideBody, CollidePlan};
use std::collections::HashMap;

impl Doc {
    /// 建立碰撞檢查輸入。`clip` 為段落 id 或名稱，`None` 表示靜止姿態；
    /// `picked(top_id, id)` 決定哪些實體參與（呼叫端傳全選時全部）。
    /// 隱藏的實體不參與。
    pub fn collide_plan(
        &self,
        clip: Option<&str>,
        picked: &dyn Fn(&str, &str) -> bool,
    ) -> Result<CollidePlan, String> {
        let clip = match clip {
            Some(id) => Some(
                self.anim_clip(id)
                    .or_else(|| self.anim_clips.iter().find(|c| c.name == id))
                    .ok_or_else(|| format!("找不到動畫段落：{id}"))?
                    .clone(),
            ),
            None => None,
        };
        let scene = self.anim_scene();
        let owners = self.instance_owner();
        let mut meshes = Vec::new();
        let mut keys: HashMap<String, usize> = HashMap::new();
        let mut bodies = Vec::new();
        for f in self.flatten(false) {
            if !picked(f.top_id, f.id) {
                continue;
            }
            let target = match f.instance_id.and_then(|i| owners.get(i).map(|a| (a, i))) {
                Some((a, i)) => AnimTarget::instance(a, i),
                None => AnimTarget::node(f.id),
            };
            let Some(rest) = scene.rest_world(&target) else {
                continue;
            };
            let world = f.world.to_cols_array();
            let offset: M4 = math::inverse(&rest)
                .map(|inv| math::mul(&inv, &world))
                .unwrap_or(math::IDENTITY);
            let key = geom::geom_key(&f.geom);
            let mesh = *keys.entry(key).or_insert_with(|| {
                meshes.push(f.geom.clone().into_owned());
                meshes.len() - 1
            });
            bodies.push(CollideBody {
                id: f.id.to_owned(),
                name: f.name.clone().into_owned(),
                target,
                offset,
                mesh,
            });
        }
        if bodies.is_empty() {
            return Err("沒有可以檢查的實體".into());
        }
        Ok(CollidePlan {
            scene,
            clip,
            meshes,
            bodies,
        })
    }
}
