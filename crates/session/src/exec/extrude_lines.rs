//! 擠出草圖的線：拉成沒有厚度的面。
use crate::Session;
use doc::SceneNode;
use geom::{Geom, SketchEntity, Transform};
use geom::sketch::outline::is_outline;

impl Session {
    pub(crate) fn exec_extrude_lines(&mut self, sketch_id: &str, lines: &[String], connected: bool, dist: f64) -> Result<String, String> {
        if !dist.is_finite() || dist.abs() < 1e-6 {
            return Err("擠出距離不可為 0".into());
        }
        let Some(SceneNode::Sketch(sk)) = self.doc.find(sketch_id) else {
            return Err("找不到指定的草圖".into());
        };
        let world = self.doc.world_of(sketch_id).ok_or("無法計算草圖座標")?;
        // 貼在面上的草圖帶著那一面的輪廓；沒指定時只拉自己畫的線
        let ents: Vec<SketchEntity> = sk.entities.iter().filter(|e| !lines.is_empty() || !is_outline(e)).cloned().collect();
        let surfaces = geom::nurbs::pulled_lines(&ents, lines, connected, &world, dist)?;
        self.history.push(&self.doc.to_data());
        self.selection = surfaces
            .into_iter()
            .map(|s| self.doc.add_auto_solid(Geom::nurbs(s, false), Transform::default(), "panel.node.nurbs", "自由曲面", None))
            .collect();
        self.dirty = true;
        Ok("已把線段擠出成面".into())
    }
}
