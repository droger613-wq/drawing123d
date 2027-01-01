//! 單面材質：把塗過的面拆成各自的網格來畫，以及用顏料桶塗一面、在面上拖曳調整貼圖。

use doc::{FlatSolid, SceneNode};
use eframe::egui;
use geom::face_paint::{face_axes, only_faces, painted_faces, with_paint};
use geom::{DisplayMesh, FacePaint, MaterialSpec, geom_key};
use glam::{DMat4, DVec2, DVec3};
use session::Command;
use std::collections::HashMap;
use viewport::subpick::{inspect_face, pick_scene_solid};
use viewport_gpu::RenderInstance;

use super::brush_tools::BrushSource;
use super::interact_ui::Cursor;
use super::state::App;
use crate::input::Armed;

/// 塗了同一個顏色的那一面。
struct Part {
    /// 第幾個塗色。
    paint: usize,
    key: String,
    /// 平面才用面座標貼圖；曲面照原本的方式投影。
    flat: bool,
}

/// 一個塗過面的實體拆開後的網格。
#[derive(Default)]
struct Painted {
    sig: String,
    base: String,
    /// 沒塗的部分；每一面都塗了就沒有。
    rest: Option<String>,
    parts: Vec<Part>,
}

impl Painted {
    fn keys(&self) -> impl Iterator<Item = &String> {
        self.rest.iter().chain(self.parts.iter().map(|p| &p.key))
    }
}

/// 正在面上拖曳貼圖。
struct Drag {
    plane: Plane,
    from: DVec2,
    start: FacePaint,
}

/// 面所在的平面（世界座標）與面座標的換算。
struct Plane {
    point: DVec3,
    normal: DVec3,
    to_local: DMat4,
    axes: (DVec3, DVec3),
}

impl Plane {
    fn new(world: &DMat4, paint: &FacePaint) -> Self {
        let (u, v) = face_axes(paint.normal);
        let normal = world.inverse().transpose().transform_vector3(DVec3::from_array(paint.normal)).normalize();
        Self {
            point: world.transform_point3(DVec3::from_array(paint.point)),
            normal,
            to_local: world.inverse(),
            axes: (DVec3::from_array(u), DVec3::from_array(v)),
        }
    }

    /// 視線碰到平面的那一點的面座標。
    fn hit(&self, orig: DVec3, dir: DVec3) -> Option<DVec2> {
        let t = (self.point - orig).dot(self.normal) / dir.dot(self.normal);
        let p = self.to_local.transform_point3(orig + dir * t);
        (t.is_finite() && t > 0.0).then(|| DVec2::new(p.dot(self.axes.0), p.dot(self.axes.1)))
    }
}

#[derive(Default)]
pub(crate) struct FacePaintState {
    /// 顏料桶塗單一面，不是整個物件。
    pub(crate) one_face: bool,
    /// 拖曳是轉貼圖，不是移動。
    turn: bool,
    shown: HashMap<String, Painted>,
    count: u64,
    /// 最近塗的或拖的面（實體，第幾個塗色）。
    current: Option<(String, usize)>,
    drag: Option<Drag>,
    /// 還沒放開的調整。
    live: Option<FacePaint>,
}

impl App {
    /// 塗過面的實體現在的塗色；正在調整的換成調整中的樣子。
    fn paints_now(&self, flat: &FlatSolid<'_>) -> Vec<FacePaint> {
        let mut paints = flat.paints.to_vec();
        if let (Some((id, i)), Some(live)) = (&self.faces.current, &self.faces.live)
            && id == flat.id
            && let Some(p) = paints.get_mut(*i)
        {
            p.clone_from(live);
        }
        paints
    }

    fn tile_of(&self, mat: Option<&MaterialSpec>) -> f64 {
        self.session.doc.resolve_custom(mat).map_or(100.0, |m| f64::from(m.texture_scale_mm))
    }

    /// 每幀檢查：塗色或形狀變了的實體重新拆開。
    pub(super) fn sync_face_paints(&mut self) {
        let mut alive = HashMap::new();
        let mut made: Vec<(String, DisplayMesh)> = Vec::new();
        for flat in self.session.doc.flatten(false).iter().filter(|f| !f.paints.is_empty()) {
            let base = geom_key(&flat.geom);
            let Some(mesh) = self.meshes.get(&base) else {
                alive.extend(self.faces.shown.remove(flat.id).map(|p| (flat.id.to_owned(), p)));
                continue;
            };
            let paints = self.paints_now(flat);
            let tiles: Vec<f64> = paints.iter().map(|p| self.tile_of(p.mat.as_ref())).collect();
            let places: Vec<_> = paints.iter().map(|p| (p.point, p.normal, p.place)).collect();
            let sig = format!("{base}|{tiles:?}|{places:?}");
            let painted = match self.faces.shown.remove(flat.id) {
                Some(p) if p.sig == sig => p,
                _ => {
                    self.faces.count += 1;
                    let name = format!("__painted_{}", self.faces.count);
                    let parts = split(mesh, &paints, &tiles);
                    let mut out = Painted { sig, base, ..Default::default() };
                    for (which, flat, part) in parts {
                        let key = format!("{name}_{}", made.len());
                        match which {
                            Some(paint) => out.parts.push(Part { paint, key: key.clone(), flat }),
                            None => out.rest = Some(key.clone()),
                        }
                        made.push((key, part));
                    }
                    out
                }
            };
            alive.insert(flat.id.to_owned(), painted);
        }
        self.faces.shown = alive;
        let used: std::collections::HashSet<&String> = self.faces.shown.values().flat_map(Painted::keys).collect();
        self.meshes.retain(|k, _| !k.starts_with("__painted_") || used.contains(k));
        self.meshes.extend(made);
    }

    /// 剖面裁切時，塗過的面也要各自裁切：（實體加編號，網格）。
    pub(super) fn painted_pieces(&self, id: &str, key: &str) -> Vec<(String, String)> {
        let Some(p) = self.faces.shown.get(id).filter(|p| p.base == key) else { return Vec::new() };
        p.keys().map(|k| (format!("{id}#{k}"), k.clone())).collect()
    }

    /// 把 `instances[start..]` 裡這個實體的整塊網格換成拆開的。
    pub(super) fn split_painted(&self, flat: &FlatSolid<'_>, instances: &mut Vec<RenderInstance>, start: usize) {
        let Some(p) = self.faces.shown.get(flat.id) else { return };
        // 正在試整個物件的新材質：套用後單面的顏色會被蓋掉，預覽也一樣
        if self.mat.live_preview.as_ref().is_some_and(|(ids, ..)| ids.iter().any(|id| id == flat.top_id || id == flat.id)) {
            return;
        }
        let cut = self.analysis.clipped.get(flat.id).filter(|_| self.analysis.section_view);
        let key = |k: &String| cut.map_or_else(|| Some(k.clone()), |_| self.analysis.clipped.get(&format!("{}#{k}", flat.id)).cloned());
        let paints = self.paints_now(flat);
        let solid = RenderInstance::from_material(
            String::new(), glam::Mat4::IDENTITY, &flat.color, flat.mat, self.session.doc.resolve_custom(flat.mat), false, false,
        );
        for mut inst in instances.split_off(start) {
            if inst.geom_key != p.base && cut != Some(&inst.geom_key) {
                instances.push(inst);
                continue;
            }
            // 殘影與複製預覽比原本淡，塗過的面跟著淡
            let fade = (inst.opacity / solid.opacity.max(1e-3)).min(1.0);
            for part in &p.parts {
                let (Some(paint), Some(shown)) = (paints.get(part.paint), key(&part.key)) else { continue };
                let custom = self.session.doc.resolve_custom(paint.mat.as_ref());
                let mut one = RenderInstance::from_material(
                    shown, inst.model, &paint.color, paint.mat.as_ref(), custom, inst.selected, inst.hovered,
                );
                one.opacity *= fade;
                one.texture_set = self.texture_set_for(custom);
                one.use_uv = part.flat;
                instances.push(one);
            }
            if let Some(rest) = p.rest.as_ref().and_then(key) {
                inst.geom_key = rest;
                instances.push(inst);
            }
        }
    }

    /// 游標下的面與它的塗色（沒塗過是 `None`）。
    fn paint_under(&self, c: Cursor) -> Option<(viewport::PickHit, Option<usize>)> {
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let hit = pick_scene_solid(orig, dir, &self.collect_solid_pick_targets())?;
        let Some(SceneNode::Solid(s)) = self.doc().find(&hit.solid_id) else { return Some((hit, None)) };
        let key = self.doc().flatten(false).into_iter().find(|f| f.id == hit.solid_id).map(|f| geom_key(&f.geom));
        let paint = self.meshes.get(&key?).and_then(|m| *painted_faces(m, &s.paints).get(hit.face_index as usize)?);
        Some((hit, paint))
    }

    /// 顏料桶沾的材質與顏色；內建貼圖與材質庫的先放進文件。
    fn brush_look(&mut self) -> Option<(Option<MaterialSpec>, String)> {
        let id = match self.mat.brush.clone() {
            None => return Some((Some(self.mat.picker.current_spec()), self.mat.picker.color_hex.clone())),
            Some(BrushSource::Builtin(id)) => {
                let m = self.builtin_material(&id)?;
                let id = m.id.clone();
                self.add_material(m, Vec::new());
                id
            }
            Some(BrushSource::Library(id)) => {
                let item = self.mat.library.lib.get(&id).cloned()?;
                let id = item.material.id.clone();
                self.add_material(item.material, item.textures);
                id
            }
        };
        let color = self.doc().custom_material(&id)?.display_hex();
        Some((Some(MaterialSpec { preset: "default".into(), overlay: false, custom: Some(id) }), color))
    }

    /// 文件裡還沒有才加，已經有的不動（塗一面只算一個復原步驟）。
    fn add_material(&mut self, material: geom::CustomMaterial, textures: Vec<geom::StoredTexture>) {
        if self.doc().custom_material(&material.id).is_none() {
            self.exec(Command::UpsertCustomMaterial { material, textures, apply_ids: Vec::new() });
        }
    }

    /// 顏料桶塗游標下的那一面。
    pub(super) fn paint_face(&mut self, c: Cursor) {
        let Some((hit, _)) = self.paint_under(c) else {
            self.set_err(self.tr("err.paint.need_solid").to_owned());
            return;
        };
        let id = hit.solid_id.clone();
        let Some((world, key)) = self.doc().flatten(false).iter().find(|f| f.id == id && f.instance_id.is_none()).map(|f| (f.world, geom_key(&f.geom))) else {
            self.set_err(self.tr("err.paint.face_solid_only").to_owned());
            return;
        };
        let Some((mat, color)) = self.brush_look() else { return };
        let Some(SceneNode::Solid(s)) = self.doc().find(&id) else { return };
        let Some((mesh, info)) = self.meshes.get(&key).and_then(|m| Some((m, inspect_face(m, hit.face_index, glam::Mat4::IDENTITY)?))) else { return };
        let point = world.inverse().transform_point3(hit.point.as_dvec3());
        let normal = if info.planar { info.normal } else { normal_at(mesh, hit.face_index, point).unwrap_or(info.normal) };
        let new = FacePaint { point: point.to_array(), normal: normal.as_dvec3().to_array(), color, mat, place: Default::default() };
        let paints = with_paint(mesh, &s.paints, new);
        self.faces.current = Some((id.clone(), paints.len() - 1));
        self.exec(Command::SetFacePaints { id, paints });
    }

    fn adjusting_faces(&self) -> bool {
        self.faces.one_face && self.input.armed == Some(Armed::Paint)
    }

    /// 在塗過的平面上開始拖：移動或旋轉貼圖。
    pub(super) fn paint_drag_start(&mut self, c: Cursor) -> bool {
        if !self.adjusting_faces() {
            return false;
        }
        let Some((hit, Some(i))) = self.paint_under(c).filter(|(h, _)| h.planar) else { return false };
        let Some(SceneNode::Solid(s)) = self.doc().find(&hit.solid_id) else { return false };
        let (Some(start), Some(world)) = (s.paints.get(i).cloned(), self.doc().world_of(&hit.solid_id)) else { return false };
        let plane = Plane::new(&world, &start);
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let Some(from) = plane.hit(orig.as_dvec3(), dir.as_dvec3()) else { return false };
        self.faces.current = Some((hit.solid_id, i));
        self.faces.drag = Some(Drag { plane, from, start });
        true
    }

    pub(super) fn paint_drag_move(&mut self, c: Cursor) -> bool {
        let Some(drag) = &self.faces.drag else { return false };
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let Some(to) = drag.plane.hit(orig.as_dvec3(), dir.as_dvec3()) else { return true };
        let mut paint = drag.start.clone();
        paint.place = moved(&drag.start, drag.from, to, self.faces.turn);
        self.faces.live = Some(paint);
        true
    }

    pub(super) fn paint_drag_end(&mut self) -> bool {
        let dragged = self.faces.drag.take().is_some();
        if dragged {
            self.keep_adjusted();
        }
        dragged
    }

    /// 調整好的位置寫進文件。
    fn keep_adjusted(&mut self) {
        let (Some((id, i)), Some(live)) = (self.faces.current.clone(), self.faces.live.take()) else { return };
        let Some(SceneNode::Solid(s)) = self.doc().find(&id) else { return };
        let mut paints = s.paints.clone();
        if let Some(p) = paints.get_mut(i).filter(|p| p.place != live.place) {
            *p = live;
            self.exec(Command::SetFacePaints { id, paints });
        }
    }

    /// 顏料桶作用中時材質面板上方的選項。
    pub(super) fn face_paint_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(self.i18n.t("panel.paint.target"));
            ui.selectable_value(&mut self.faces.one_face, false, self.i18n.t("panel.paint.whole"));
            ui.selectable_value(&mut self.faces.one_face, true, self.i18n.t("panel.paint.one_face"));
        });
        if !self.faces.one_face {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(self.i18n.t("panel.paint.drag"));
            ui.selectable_value(&mut self.faces.turn, false, self.i18n.t("panel.paint.move"));
            ui.selectable_value(&mut self.faces.turn, true, self.i18n.t("panel.paint.turn"));
        });
        let Some((id, i)) = self.faces.current.clone() else { return };
        let saved = match self.doc().find(&id) {
            Some(SceneNode::Solid(s)) => s.paints.get(i).cloned(),
            _ => None,
        };
        let Some(saved) = saved else {
            self.faces.current = None;
            return;
        };
        let mut paint = self.faces.live.clone().unwrap_or(saved);
        let before = paint.place;
        let mut done = false;
        ui.horizontal_wrapped(|ui| {
            let mut value = |ui: &mut egui::Ui, text: &str, v: &mut f64, speed: f64, range: std::ops::RangeInclusive<f64>, suffix: &str| {
                ui.label(text);
                let r = ui.add(egui::DragValue::new(v).speed(speed).range(range).max_decimals(2).suffix(suffix));
                done |= r.drag_stopped() || r.lost_focus();
            };
            let mut percent = paint.place.scale * 100.0;
            value(ui, self.i18n.t("panel.paint.angle"), &mut paint.place.angle, 1.0, -360.0..=360.0, "°");
            value(ui, self.i18n.t("panel.paint.scale"), &mut percent, 1.0, 1.0..=100_000.0, "%");
            paint.place.scale = percent / 100.0;
            if ui.button(self.i18n.t("panel.paint.reset")).clicked() {
                paint.place = Default::default();
                done = true;
            }
        });
        if paint.place != before {
            self.faces.live = Some(paint);
        }
        if done && self.faces.drag.is_none() {
            self.keep_adjusted();
        }
    }
}

/// 曲面上離 `p` 最近的三角形朝哪裡。
fn normal_at(mesh: &DisplayMesh, face: u32, p: DVec3) -> Option<glam::Vec3> {
    let r = mesh.faces.get(face as usize)?;
    let at = |i: u32| DVec3::from_array(std::array::from_fn(|k| f64::from(mesh.positions[i as usize * 3 + k])));
    let tris = mesh.indices[r.start as usize * 3..(r.start + r.count) as usize * 3].chunks_exact(3);
    tris.map(|t| [at(t[0]), at(t[1]), at(t[2])])
        .min_by(|a, b| geom::face_paint::distance(a, p).total_cmp(&geom::face_paint::distance(b, p)))
        .map(|t| (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero().as_vec3())
}

/// 從 `from` 拖到 `to`（面座標）後貼圖在哪裡；旋轉繞著塗的那一點。
fn moved(start: &FacePaint, from: DVec2, to: DVec2, turn: bool) -> geom::TexturePlace {
    let mut place = start.place;
    let offset = DVec2::from_array(place.offset);
    if turn {
        // 繞面上被塗的那一點轉，那一點的圖案留在原位
        let (u, v) = face_axes(start.normal);
        let p = DVec3::from_array(start.point);
        let center = DVec2::new(p.dot(DVec3::from_array(u)), p.dot(DVec3::from_array(v)));
        let by = (from - center).angle_to(to - center);
        let by = if by.is_finite() { by } else { 0.0 };
        place.angle = (place.angle + by.to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
        place.offset = (center + DVec2::from_angle(by).rotate(offset - center)).to_array();
    } else {
        place.offset = (offset + to - from).to_array();
    }
    place
}

/// 依塗色把網格拆開：（第幾個塗色，是不是平面，網格）；沒塗的部分是 `None`。邊線只放在其中一塊。
fn split(mesh: &DisplayMesh, paints: &[FacePaint], tiles: &[f64]) -> Vec<(Option<usize>, bool, DisplayMesh)> {
    let faces = painted_faces(mesh, paints);
    let mut out = Vec::new();
    for which in std::iter::once(None).chain((0..paints.len()).map(Some)) {
        let keep = |f: usize| faces[f] == which;
        let planar = |f: usize| inspect_face(mesh, f as u32, glam::Mat4::IDENTITY).is_some_and(|i| i.planar);
        let flat = which.is_some() && (0..faces.len()).filter(|f| keep(*f)).all(planar);
        let uv = which.filter(|_| flat).map(|i| move |p| paints[i].uv(p, tiles[i]));
        let part = only_faces(mesh, keep, uv.as_ref().map(|f| f as &dyn Fn(geom::Vec3) -> [f32; 2]));
        if !part.indices.is_empty() {
            out.push((which, flat, part));
        }
    }
    if let Some((.., first)) = out.first_mut() {
        first.edges.clone_from(&mesh.edges);
        first.edge_ranges.clone_from(&mesh.edge_ranges);
    }
    out
}

#[cfg(test)]
#[path = "face_paint_tests.rs"]
mod tests;
