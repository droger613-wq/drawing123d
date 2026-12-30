//! 放置節點時吸附到這個物件和其他物件的接觸處：中心、角點、邊中點與邊上任意位置。
//!
//! 接觸處夾在兩個物體中間，通常被擋住，所以放置期間直接把輪廓畫在最上層。

use super::interact_ui::{Cursor, leaf_target};
use super::state::App;
use crate::interact::{Contacts, dot};
use geom::anim::{AnimScene, AnimTarget};
use glam::{DMat4, Vec3};
use std::rc::Rc;
use viewport::axis;
use viewport::contact::{Contact, ContactSnap, contacts, nearest};
use viewport::facesnap::FaceSnapKind;
use viewport_egui::{PointMarker, ThickLineSegment};

const COLOR: [f32; 4] = [1.0, 0.72, 0.05, 1.0];
/// 吸附半徑（畫面像素），和其他特徵點一致。
const RADIUS_PX: f32 = 16.0;

/// 吸附的結果。
pub(super) struct DotSnap {
    pub(super) point: Option<Vec3>,
    /// 吸到接觸處時有值。
    pub(super) contact: Option<ContactSnap>,
}

impl App {
    /// 放置中的物件和其他物件的接觸處；文件、對象或網格變了才重算。
    pub(super) fn interact_contacts(&mut self) -> Rc<Vec<Contact>> {
        let Some(target) = self.interact.draft.as_ref().filter(|d| d.along.is_none()).map(|d| d.node.target.clone()) else {
            return Rc::default();
        };
        let key = (self.doc_rev, target, self.meshes.len());
        if let Some(c) = self.interact.contacts.as_ref().filter(|c| c.key == key) {
            return c.list.clone();
        }
        let scene = self.interact_scene();
        let list = Rc::new(self.find_contacts(&scene, &key.1));
        self.interact.contacts = Some(Contacts { key, list: list.clone() });
        list
    }

    fn find_contacts(&self, scene: &AnimScene, target: &AnimTarget) -> Vec<Contact> {
        let targets = self.collect_solid_pick_targets();
        let (mine, others): (Vec<_>, Vec<_>) = targets
            .iter()
            .partition(|t| leaf_target(scene, t.top_id, t.solid_id).is_some_and(|l| scene.is_ancestor_or_self(target, &l)));
        contacts(&mine, &others)
    }

    /// 節點中心點在游標處該停的位置，並標出吸到的點。接觸處的特徵點優先；
    /// 只是靠近接觸面的邊時，讓給其他吸附點。
    pub(super) fn interact_snap(&mut self, c: Cursor, alt: bool) -> DotSnap {
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let point = self.pivot_drag_point(orig, dir, c.x, c.y, c.w, c.h, alt);
        if alt {
            return DotSnap { point, contact: None };
        }
        let list = self.interact_contacts();
        let taken = self.face_snap_hover.is_some();
        let hit = nearest(&list, &self.camera, c.w, c.h, [c.x, c.y], RADIUS_PX)
            .filter(|s| !(taken && s.at.kind == FaceSnapKind::ContactEdge));
        match hit {
            Some(s) => {
                self.face_snap_hover = Some(s.at);
                DotSnap { point: Some(s.at.point), contact: Some(s) }
            }
            None => DotSnap { point, contact: None },
        }
    }
}

/// 節點放在接觸處：藍色 Z 軸對齊接觸面的法向或接觸線；吸在邊上時紅色 X 軸沿著那條邊。
pub(super) fn on_contact(frame: &DMat4, s: &ContactSnap) -> DMat4 {
    let mut frame = *frame;
    if let Some(along) = s.along.filter(|_| !s.line) {
        frame.x_axis = axis::upward(along).as_dvec3().extend(0.0);
    }
    dot::aligned(&frame, s.at.point, axis::upward(s.axis))
}

/// 畫出接觸面的輪廓與中心。
pub(super) fn draw(list: &[Contact], lines: &mut Vec<ThickLineSegment>, marks: &mut Vec<PointMarker>) {
    for c in list {
        let edge = |[a, b]: &[Vec3; 2]| ThickLineSegment { a: *a, b: *b, color: COLOR, width_px: 3.0, depth_test: false };
        lines.extend(c.edges.iter().map(edge));
        dot::center(marks, c.center, COLOR, 9.0);
    }
}
