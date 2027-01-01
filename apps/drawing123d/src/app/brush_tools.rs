//! 橡皮擦與顏料桶：先選工具，再點（橡皮擦也可拖過）要處理的東西，工具一直有效到換工具為止。
//!
//! 橡皮擦拖過的東西先記在 `EraseStroke`、畫面上標出來，放開才送一個
//! `Command::Erase`，所以一筆只有一個復原步驟。

use doc::SceneNode;
use glam::Vec3;
use session::Command;
use viewport::subpick::{SketchPickKind, pick_scene_solid, pick_sketch};

use super::state::App;
use crate::input::Armed;

/// 拖拉時每隔幾個像素檢查一次，快速劃過細線才不會漏掉。
const STEP_PX: f32 = 4.0;
/// 單次移動最多檢查幾點，大場景才不會卡住。
const MAX_STEPS: usize = 24;

/// 顏料桶沾的材質。內建貼圖與材質庫要先建立文件材質，點到物體時才做。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BrushSource {
    Builtin(String),
    Library(String),
}

/// 一筆橡皮擦劃過的東西。
#[derive(Default)]
pub(crate) struct EraseStroke {
    tops: Vec<String>,
    lines: Vec<(String, Vec<String>)>,
    last: Option<[f32; 2]>,
}

impl EraseStroke {
    fn add(&mut self, hit: Hit) {
        match hit {
            Hit::Top(id) if !self.tops.contains(&id) => self.tops.push(id),
            Hit::Line(sketch, line) => match self.lines.iter_mut().find(|(s, _)| *s == sketch) {
                Some((_, ids)) if ids.contains(&line) => {}
                Some((_, ids)) => ids.push(line),
                None => self.lines.push((sketch, vec![line])),
            },
            Hit::Top(_) | Hit::Region(..) => {}
        }
    }
}

enum Hit {
    Top(String),
    /// （草圖 id，圖元 id）
    Line(String, String),
    /// 草圖封閉區域的內部（草圖 id，區域裡的一點）：沒有點在線上，不擦。
    Region(String, [f64; 2]),
}

/// 選到的東西底下有沒有能上色的實體。
fn has_solid(node: &SceneNode) -> bool {
    match node {
        SceneNode::Solid(_) => true,
        SceneNode::Group(g) => g.children.iter().any(has_solid),
        _ => false,
    }
}

impl App {
    fn brush_hits(&self, points: &[[f32; 2]], w: f32, h: f32) -> Vec<Hit> {
        let solids = self.collect_solid_pick_targets();
        let sketches = self.collect_sketch_pick_targets();
        let pick = |p: &[f32; 2]| {
            let (orig, dir) = self.camera.ray_from_screen(p[0], p[1], w, h);
            let solid = pick_scene_solid(orig, dir, &solids);
            let per_px = |at: Vec3| self.camera.world_per_px(at, h);
            // 線貼在面上時線優先，和一般點選的規則相同
            let sketch = pick_sketch(orig, dir, per_px, &sketches)
                .filter(|s| solid.as_ref().is_none_or(|so| s.distance <= so.distance + 0.8));
            let sketch = sketch.filter(|s| !matches!(&s.kind, SketchPickKind::Entity(line) if self.is_face_outline(&s.sketch_id, line)));
            match sketch.map(|s| (s.sketch_id, s.kind)) {
                Some((id, SketchPickKind::Entity(line))) => Some(Hit::Line(id, line)),
                Some((id, SketchPickKind::Region(i))) => {
                    let Some(SceneNode::Sketch(sk)) = self.doc().find(&id) else { return None };
                    let region = self.sketch_regions.get(&sk.region_sig()).and_then(|r| r.get(i))?;
                    Some(Hit::Region(id, region.point))
                }
                None => solid.map(|s| Hit::Top(s.top_id)),
            }
        };
        points.iter().filter_map(pick).collect()
    }

    /// 橡皮擦或顏料桶作用中時處理點擊；不是這兩支工具回 `false`。
    pub(super) fn brush_click(&mut self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let Some(tool) = self.input.armed.filter(|a| a.is_brush()) else {
            return false;
        };
        if let Armed::Opening(kind) = tool {
            self.opening_click(super::interact_ui::Cursor { x, y, w, h }, kind);
            return true;
        }
        if let Armed::Stand(kind) = tool {
            self.stand_click(super::interact_ui::Cursor { x, y, w, h }, kind);
            return true;
        }
        if let Armed::Component(idx) = tool {
            self.component_click(super::interact_ui::Cursor { x, y, w, h }, idx);
            return true;
        }
        let hit = self.brush_hits(&[[x, y]], w, h).pop();
        match (tool, hit) {
            (Armed::Paint, Some(Hit::Top(_))) if self.faces.one_face => self.paint_face(super::interact_ui::Cursor { x, y, w, h }),
            (Armed::Paint, Some(Hit::Top(id))) => self.paint(id),
            (Armed::Paint, Some(Hit::Region(id, point))) => self.paint_region(id, point),
            (Armed::Paint, _) => self.set_err(self.tr("err.paint.need_solid").to_owned()),
            (_, Some(Hit::Region(..)) | None) => self.set_err(self.tr("err.erase.need_line").to_owned()),
            (_, Some(hit)) => {
                let mut stroke = EraseStroke::default();
                stroke.add(hit);
                self.finish_erase(stroke);
            }
        }
        true
    }

    /// 橡皮擦作用中的拖拉開始；不是橡皮擦回 `false`。
    pub(super) fn erase_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32) -> bool {
        if self.input.armed != Some(Armed::Erase) {
            return false;
        }
        self.erase_stroke = Some(EraseStroke::default());
        self.erase_drag_move(x, y, w, h)
    }

    pub(super) fn erase_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let Some(stroke) = &self.erase_stroke else {
            return false;
        };
        let to = [x, y];
        let from = stroke.last.unwrap_or(to);
        let len = (to[0] - from[0]).hypot(to[1] - from[1]);
        let n = ((len / STEP_PX).ceil() as usize).clamp(1, MAX_STEPS);
        let points: Vec<[f32; 2]> = (1..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]
            })
            .collect();
        let hits = self.brush_hits(&points, w, h);
        if let Some(stroke) = &mut self.erase_stroke {
            stroke.last = Some(to);
            hits.into_iter().for_each(|hit| stroke.add(hit));
        }
        true
    }

    pub(super) fn erase_drag_end(&mut self) -> bool {
        let Some(stroke) = self.erase_stroke.take() else {
            return false;
        };
        // 拖到一半按 Esc 收掉工具：整筆不算
        if self.input.armed == Some(Armed::Erase) && !(stroke.tops.is_empty() && stroke.lines.is_empty()) {
            self.finish_erase(stroke);
        }
        true
    }

    /// 這一筆已經劃過這個物體或這條草圖線（畫面上標出來）。
    pub(super) fn erase_marks_top(&self, top_id: &str) -> bool {
        self.erase_stroke.as_ref().is_some_and(|s| s.tops.iter().any(|t| t == top_id))
    }

    pub(super) fn erase_marks_line(&self, sketch_id: &str, line: &str) -> bool {
        self.erase_stroke.as_ref().is_some_and(|s| {
            s.tops.iter().any(|t| t == sketch_id)
                || s.lines.iter().any(|(id, ids)| id == sketch_id && ids.iter().any(|l| l == line))
        })
    }

    fn finish_erase(&mut self, stroke: EraseStroke) {
        let (solids, lines) = (stroke.tops.len(), stroke.lines.iter().map(|(_, l)| l.len()).sum::<usize>());
        let key = match (solids, lines) {
            (_, 0) => "msg.erase.solids",
            (0, _) => "msg.erase.lines",
            _ => "msg.erase.done",
        };
        self.sub_sel = None;
        self.hover_sub = None;
        self.hovered_top_id = None;
        self.exec(Command::Erase { ids: stroke.tops, sketch_entities: stroke.lines });
        if !self.status_is_err() {
            self.set_ok(self.tr_args(key, &[("solids", &solids.to_string()), ("lines", &lines.to_string())]));
        }
    }

    /// 換顏料桶沾的材質；`None` 是選擇器目前的材質與顏色。
    pub(super) fn load_brush(&mut self, source: Option<BrushSource>) {
        self.mat.brush = source;
        self.mat.live_preview = None;
        self.set_ok(self.tr("msg.paint.loaded").to_owned());
    }

    fn paint(&mut self, top_id: String) {
        if !self.doc().get(&top_id).is_some_and(has_solid) {
            self.set_err(self.tr("err.paint.need_solid").to_owned());
            return;
        }
        let ids = vec![top_id];
        match self.mat.brush.clone() {
            Some(BrushSource::Builtin(id)) => self.apply_builtin_texture(&id, ids),
            Some(BrushSource::Library(id)) => self.apply_library_material(&id, ids),
            None => self.exec(Command::SetMaterial {
                ids,
                mat: self.mat.picker.current_spec(),
                color: Some(self.mat.picker.color_hex.clone()),
            }),
        }
    }
}

#[cfg(test)]
mod tests;
