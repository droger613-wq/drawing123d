//! 裝骨架的 adapter：開始、在 3D 畫面拖關節、完成寫回文件。

use super::interact_ui::Cursor;
use super::state::App;
use crate::interact::dot::Screen;
use crate::interact::figure_rig::{Part, RigDraft};
use doc::{SceneNode, t_to_mat};
use geom::figure::Body;
use glam::{DMat4, DVec3, Vec3};
use session::Command;
use viewport::subpick::SolidPickTarget;
use viewport_egui::{PointMarker, ThickLineSegment};

impl App {
    /// 人物的座標換到世界座標；還不是群組時兩者相同。物件不在最上層了就是 `None`。
    pub(super) fn figure_place(&self, ids: &[String]) -> Option<DMat4> {
        let doc = &self.session.doc;
        let all: Option<Vec<&SceneNode>> = ids.iter().map(|id| doc.get(id)).collect();
        match all?[..] {
            [] => None,
            [SceneNode::Group(g)] => Some(t_to_mat(&g.t)),
            _ => Some(DMat4::IDENTITY),
        }
    }

    /// 選取的物件能不能裝骨架：都在最上層，而且還不是人物。
    pub(super) fn figure_bare(&self) -> Vec<String> {
        let ids = &self.session.selection;
        let known = self.session.doc.figures();
        let bare = |id: &String| self.session.doc.get(id).is_some() && known.iter().all(|f| f.node.id != *id);
        if ids.iter().all(bare) { ids.clone() } else { Vec::new() }
    }

    /// 選取的物件裡每個實體的外框，以及全部的點。
    fn figure_parts(&self, ids: &[String], place: DMat4) -> (Vec<Part>, Vec<DVec3>) {
        let mut points = Vec::new();
        let back = place.inverse();
        let targets = self.collect_solid_pick_targets();
        let mine = targets.iter().filter(|t| ids.iter().any(|id| id == t.top_id));
        let mut one = |t: &SolidPickTarget<'_>| {
            let to = back * t.model.as_dmat4();
            let from = points.len();
            points.extend(t.mesh.positions.chunks_exact(3).map(|p| to.transform_point3(DVec3::new(p[0].into(), p[1].into(), p[2].into()))));
            let (lo, hi) = points[from..].iter().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
            let name = self.session.doc.find(t.solid_id).map_or("", SceneNode::name).to_owned();
            Part { id: t.solid_id.to_owned(), name, lo, hi }
        };
        let parts = mine.map(one).collect();
        (parts, points)
    }

    /// 替 `ids` 裝骨架；已經裝過就從原來的關節開始調。
    pub(super) fn figure_rig_start(&mut self, ids: Vec<String>) {
        let (parts, points) = self.figure_place(&ids).map(|place| self.figure_parts(&ids, place)).unwrap_or_default();
        if parts.is_empty() {
            self.set_err(self.tr("err.core_session.figure_empty").to_owned());
            return;
        }
        let mut draft = RigDraft::new(ids, self.tr("panel.figure.title").to_owned(), parts, &points);
        let figures = self.session.doc.figures();
        if let Some(f) = figures.iter().find(|f| draft.ids.contains(&f.node.id)) {
            draft.body = Body::of(f.rig).unwrap_or(draft.body);
            draft.keep_fixed(f.node);
        }
        // 選取著會出現移動把手，擋到關節
        self.session.selection.clear();
        self.figures.play.stop_all();
        self.figures.rig = Some(draft);
    }

    pub(super) fn figure_rig_done(&mut self) {
        let Some(draft) = self.figures.rig.take() else { return };
        self.exec(Command::BuildFigure { plan: Box::new(draft.plan()) });
    }

    /// 物件被刪掉、復原或換場景後，草稿就不能用了。
    pub(super) fn figure_rig_check(&mut self) {
        let gone = |d: &RigDraft| self.figure_place(&d.ids).is_none();
        if self.figures.rig.as_ref().is_some_and(gone) {
            self.figures.rig = None;
        }
    }

    // ---------- 3D 畫面 ----------

    /// 現在能不能拖關節；回傳人物的座標。
    fn figure_rig_live(&self) -> Option<(&RigDraft, DMat4)> {
        let draft = self.figures.rig.as_ref().filter(|_| self.figures.open && self.places_blocked().is_none())?;
        Some((draft, self.figure_place(&draft.ids)?))
    }

    fn figure_rig_hit(&self, c: Cursor) -> Option<(usize, DMat4)> {
        let (draft, place) = self.figure_rig_live()?;
        Some((draft.hit(&Screen { camera: &self.camera, w: c.w, h: c.h }, [c.x, c.y], &place)?, place))
    }

    fn figure_rig_forward(&self) -> Vec3 {
        (self.camera.target - self.camera.pos).normalize_or(Vec3::Y)
    }

    pub(super) fn figure_rig_hover(&mut self, c: Cursor) -> bool {
        let hit = self.figure_rig_hit(c).map(|(i, _)| i);
        if let Some(draft) = &mut self.figures.rig {
            draft.hover = hit;
        }
        if hit.is_some() {
            self.hover_sub = None;
            self.hovered_top_id = None;
            self.face_snap_hover = None;
        }
        hit.is_some()
    }

    /// 擺關節時點畫面不選取物件。
    pub(super) fn figure_rig_click(&self) -> bool {
        self.figure_rig_live().is_some()
    }

    pub(super) fn figure_rig_drag_start(&mut self, c: Cursor) -> bool {
        let Some((point, place)) = self.figure_rig_hit(c) else { return self.figure_rig_live().is_some() };
        let (ray, forward) = (self.camera.ray_from_screen(c.x, c.y, c.w, c.h), self.figure_rig_forward());
        if let Some(draft) = &mut self.figures.rig {
            draft.begin(point, &place, ray, forward);
        }
        true
    }

    pub(super) fn figure_rig_drag_move(&mut self, c: Cursor) -> bool {
        let Some((_, place)) = self.figure_rig_live() else { return false };
        let (ray, forward) = (self.camera.ray_from_screen(c.x, c.y, c.w, c.h), self.figure_rig_forward());
        if let Some(draft) = &mut self.figures.rig {
            draft.update(&place, ray, forward);
        }
        true
    }

    pub(super) fn figure_rig_drag_end(&mut self) -> bool {
        let live = self.figure_rig_live().is_some();
        self.figures.rig.as_mut().is_some_and(RigDraft::end) || live
    }

    pub(super) fn figure_rig_overlays(&self, lines: &mut Vec<ThickLineSegment>, marks: &mut Vec<PointMarker>) {
        if let Some((draft, place)) = self.figure_rig_live() {
            draft.draw(&place, lines, marks);
        }
    }
}

#[cfg(test)]
#[path = "figure_rig_ui_tests.rs"]
mod tests;
