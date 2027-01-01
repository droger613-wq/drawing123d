//! 智慧縮放：在物體上直接修改長、寬、高。尺寸數值、箭頭把手、確認鈕與下方面板，
//! 行為與文字對齊 V16 `appScale.ts`、`scaleOverlay.ts`。確認時以單一指令寫入。
//! 邊界同 arrange_ctrl：共用 ArrangeCtx／ArrangeView，跨域效果走出口佇列。

use crate::arrange_ctrl::{Arrange, ArrangeCtx, ArrangeExit, ArrangeView};
use crate::panels::{bottom_area, hint_text, panel_title};
use doc::SceneNode;
use egui::{vec2, Align2, Color32, Context, Id, Key, Margin, Order, Rect, RichText, Sense, Stroke};
use geom::resize::Resize;
use geom::{geom_key, BBox};
use glam::{DMat4, DQuat, DVec3, Vec3};
use session::Command;
use ui_kit::icons::Icons;
use viewport::resize::{axis_param, dim_line, handle_side, pick_handle_side, HandleId};
use viewport_egui::{PointMarker, ThickLineSegment};

const DIM: [f32; 4] = [0.08, 0.60, 0.20, 1.0];
const AXIS: [[f32; 4]; 3] = [[0.91, 0.25, 0.17, 1.0], [0.18, 0.68, 0.25, 1.0], [0.18, 0.44, 0.88, 1.0]];
const ACTIVE: [f32; 4] = [1.0, 0.82, 0.12, 1.0];
/// 軸向名稱的翻譯 key（與面板 `panel.scale` 共用）。
const NAME_KEYS: [&str; 3] = ["panel.scale.len_x", "panel.scale.len_y", "panel.scale.len_z"];

struct Drag {
    axis: usize,
    /// 拖的是哪一側箭頭（true = max 面、false = min 面）；對邊固定。
    positive: bool,
    /// 按下當下的軸線（拖拉中固定不動）。
    origin: DVec3,
    dir: DVec3,
    t0: f64,
    start: Resize,
}

struct LabelEdit {
    axis: usize,
    buf: String,
    focus: bool,
}

pub(crate) struct ResizeTool {
    pub(crate) id: String,
    pub(crate) rev: u64,
    /// 草圖模式（v0.21.1）：值是草圖平面 transform 的 X/Y scale。
    /// 尺寸線顯示的是平面上的實際寬／高，確認時倍率原樣、位移要除以
    /// scale 換回圖元局部座標，烘進圖元（平面本身不動）。
    /// `None` 是實體／群組（乘 transform scale 的既有行為）。
    sketch_scale: Option<[f64; 2]>,
    /// 轉過的自由曲面／網格照世界 XYZ 量（見 `Doc::scales_on_world_axes`）。
    world_axes: bool,
    /// 尺寸線座標到世界（不含縮放），取開始時的姿態；`world_axes` 時只有平移。
    frame: DMat4,
    state: Resize,
    hover: Option<HandleId>,
    drag: Option<Drag>,
    edit: Option<LabelEdit>,
}

impl ResizeTool {
    pub(crate) fn is_sketch(&self) -> bool {
        self.sketch_scale.is_some()
    }

    pub(crate) fn leave(&mut self) {
        self.hover = None;
    }

    /// 草圖四邊都有箭頭（寬／高各兩側）；實體維持三支正向箭頭。
    fn opposite(&self) -> bool {
        self.is_sketch()
    }

    pub(crate) fn state_is_identity(&self) -> bool {
        self.state.is_identity()
    }

    /// 目前預覽相對原狀的世界變換。
    pub(crate) fn world_delta(&self) -> DMat4 {
        self.frame
            * DMat4::from_translation(DVec3::from_array(self.state.offset()))
            * DMat4::from_scale(DVec3::from_array(self.state.factor()))
            * self.frame.inverse()
    }
}

fn dims_text_sketch(b: &BBox) -> String {
    let n = |a: usize| {
        let s = format!("{:.2}", b.max[a] - b.min[a]);
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    format!("{}×{}", n(0), n(1))
}

fn dims_text(b: &BBox) -> String {
    let n = |a: usize| {
        let s = format!("{:.2}", b.max[a] - b.min[a]);
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    format!("{}×{}×{}", n(0), n(1), n(2))
}

/// 尺寸標籤的畫面錨點：放在尺寸線的 1/4 處（`frac` 選離確認鈕遠的
/// 那一端；避開面中心伸出的箭頭，例如高度標籤原本在右邊正中，
/// 正好蓋住往右的寬度箭頭），再沿「外框中心 → 尺寸線中點」方向
/// 往外推 24px，離箭頭更遠。
fn label_anchor(ends: [egui::Pos2; 2], center: egui::Pos2, frac: f32) -> egui::Pos2 {
    let at = ends[0] + (ends[1] - ends[0]) * frac;
    let mid = ends[0] + (ends[1] - ends[0]) * 0.5;
    let outward = mid - center;
    if outward.length() > 0.5 {
        at + outward.normalized() * 24.0
    } else {
        at
    }
}

impl ArrangeView<'_> {
    /// 最上層物體在 `frame` 座標中的外框；網格尚未算好時回傳 `None`。
    fn box_in_frame(&self, top_id: &str, frame: DMat4) -> Option<BBox> {
        let inv = frame.inverse();
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        for flat in self.core.doc.flatten(false).into_iter().filter(|f| f.top_id == top_id) {
            let dm = self.core.meshes.get(&geom_key(&flat.geom))?;
            let m = inv * flat.world;
            for p in dm.positions.chunks_exact(3) {
                let q = m.transform_point3(DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])));
                min = min.min(q);
                max = max.max(q);
            }
        }
        min.x.is_finite().then(|| BBox { min: min.to_array(), max: max.to_array() })
    }

}

impl ArrangeCtx<'_> {
    pub(crate) fn toggle_smart_scale(&mut self) {
        if matches!(*self.arrange, Some(Arrange::Resize(_))) {
            *self.arrange = None;
            return;
        }
        *self.arrange = None;
        let [id] = self.core.selection else {
            let empty = self.core.selection.is_empty();
            let key = if empty { "err.resize.need_selection" } else { "err.resize.only_one" };
            self.set_err(self.core.i18n.t(key).to_owned());
            return;
        };
        let id = id.clone();
        let Some(node) = self.core.doc.get(&id) else { return };
        let t = node.transform().clone();
        let q = DQuat::from_xyzw(t.q[0], t.q[1], t.q[2], t.q[3]).normalize();
        let world_axes = self.core.doc.scales_on_world_axes(&id);
        let q = if world_axes { DQuat::IDENTITY } else { q };
        let frame = DMat4::from_rotation_translation(q, DVec3::from_array(t.p));
        // 草圖：外框取圖元（＋2D 面輪廓）的局部外框乘平面 scale，Z 厚度 0
        // 所以只有寬／高兩組尺寸線與箭頭（viewport 對零厚度軸不給把手）。
        // 先把草圖外框算成 owned 值再放掉 node 借用，下面才能 set_err
        let sketch_bbox = match node {
            SceneNode::Sketch(sk) => {
                let mut bbox = geom::sketch::entities_bbox(&sk.entities);
                if let Some(contours) = &sk.face_contours {
                    for p in contours.iter().flatten() {
                        bbox = Some(match bbox {
                            None => [p[0], p[1], p[0], p[1]],
                            Some(b) => [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])],
                        });
                    }
                }
                Some(bbox)
            }
            _ => None,
        };
        let (base, sketch_scale) = if let Some(bbox) = sketch_bbox {
            let Some(b) = bbox else {
                self.set_err(self.core.i18n.t("err.resize.sketch_empty").to_owned());
                return;
            };
            if t.s[0].abs() <= 1e-12 || t.s[1].abs() <= 1e-12 {
                self.set_err(self.core.i18n.t("err.resize.sketch_empty").to_owned());
                return;
            }
            let lo = [(b[0] * t.s[0]).min(b[2] * t.s[0]), (b[1] * t.s[1]).min(b[3] * t.s[1])];
            let hi = [(b[0] * t.s[0]).max(b[2] * t.s[0]), (b[1] * t.s[1]).max(b[3] * t.s[1])];
            if hi[0] - lo[0] <= 1e-6 && hi[1] - lo[1] <= 1e-6 {
                self.set_err(self.core.i18n.t("err.resize.sketch_empty").to_owned());
                return;
            }
            (BBox { min: [lo[0], lo[1], 0.0], max: [hi[0], hi[1], 0.0] }, Some([t.s[0], t.s[1]]))
        } else {
            let Some(base) = self.view().box_in_frame(&id, frame) else {
                self.set_err(self.core.i18n.t("err.resize.not_ready").to_owned());
                return;
            };
            (base, None)
        };
        let tool = ResizeTool {
            id,
            rev: self.core.doc_rev,
            sketch_scale,
            world_axes,
            frame,
            state: Resize::new(base),
            hover: None,
            drag: None,
            edit: None,
        };
        self.exits.push(ArrangeExit::Enter(Arrange::Resize(Box::new(tool))));
    }

}

impl ArrangeView<'_> {
    fn resize_tool(&self) -> Option<&ResizeTool> {
        match &self.arrange {
            Some(Arrange::Resize(t)) => Some(t),
            _ => None,
        }
    }


}

impl ArrangeCtx<'_> {
    pub(crate) fn resize_hover(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.exits.push(ArrangeExit::ClearHover);
        let Some(Arrange::Resize(t)) = &mut *self.arrange else { return };
        t.hover = pick_handle_side(&self.core.camera, t.frame, &t.state.current(), w, h, x, y, t.opposite());
    }

    pub(crate) fn resize_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let Some(Arrange::Resize(t)) = &mut *self.arrange else { return };
        let current = t.state.current();
        let Some(id) = pick_handle_side(&self.core.camera, t.frame, &current, w, h, x, y, t.opposite()) else { return };
        let (origin, dir, _) = handle_side(&self.core.camera, t.frame, &current, id, h);
        let (ro, rd) = self.core.camera.ray_from_screen(x, y, w, h);
        let Some(t0) = axis_param(origin, dir, ro, rd) else { return };
        t.edit = None;
        t.drag = Some(Drag { axis: id.axis, positive: id.positive, origin, dir, t0, start: t.state });
    }

    pub(crate) fn resize_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32, alt: bool) {
        let step = if self.core.snap_enabled && !alt { self.core.snap_step } else { 0.0 };
        let (ro, rd) = self.core.camera.ray_from_screen(x, y, w, h);
        let Some(Arrange::Resize(t)) = &mut *self.arrange else { return };
        let Some(d) = &t.drag else { return };
        let Some(at) = axis_param(d.origin, d.dir, ro, rd) else { return };
        let raw = d.start.size(d.axis) + (at - d.t0);
        let snapped = if step > 0.0 { (raw / step).round() * step } else { raw };
        let size = if snapped > 0.0 { snapped } else { raw }.max(0.01);
        let mut next = d.start;
        next.drag_size_side(d.axis, size, d.positive);
        t.state = next;
    }

    pub(crate) fn resize_drag_end(&mut self) {
        if let Some(Arrange::Resize(t)) = &mut *self.arrange {
            t.drag = None;
        }
    }

    pub(crate) fn resize_confirm(&mut self) {
        let Some(Arrange::Resize(t)) = &*self.arrange else { return };
        let (id, state, sketch_scale, world_axes) = (t.id.clone(), t.state, t.sketch_scale, t.world_axes);
        *self.arrange = None;
        if state.is_identity() {
            self.set_ok(self.core.i18n.t("msg.resize.unchanged").to_owned());
            return;
        }
        // 草圖：倍率烘進圖元，位移從平面座標換回圖元局部座標；
        // 非等比撞到圓弧／半徑約束時 session 會擋下並說明（不改文件）。
        let cmd = match sketch_scale {
            Some(s) => {
                let f = state.factor();
                let o = state.offset();
                Command::SketchSmartScale {
                    id,
                    factor: [f[0], f[1]],
                    offset: [o[0] / s[0], o[1] / s[1]],
                }
            }
            None if world_axes => Command::SmartScaleWorld { id, factor: state.factor(), offset: state.offset() },
            None => Command::SmartScale { id, factor: state.factor(), offset: state.offset() },
        };
        let (from, to) = if sketch_scale.is_some() {
            (dims_text_sketch(&state.base()), dims_text_sketch(&state.current()))
        } else {
            (dims_text(&state.base()), dims_text(&state.current()))
        };
        let msg = self.core.i18n.t_args("msg.resize.changed", &[("from", &from), ("to", &to)]);
        // 成功訊息要在 exec 之後、且確認狀態非錯誤才顯示（非等比
        // 草圖縮放可能被 session 擋下）；context 內看不到 exec 結果，
        // 所以用 ExecThenOk 出口把判斷留給 adapter，時序不變。
        self.exits.push(ArrangeExit::ExecThenOk(cmd, msg));
    }

}

impl ArrangeView<'_> {
    pub(crate) fn resize_overlays(&self, vp_h: f32, lines: &mut Vec<ThickLineSegment>, points: &mut Vec<PointMarker>) {
        let Some(t) = self.resize_tool() else { return };
        let b = t.state.current();
        let world = |p: DVec3| t.frame.transform_point3(p).as_vec3();
        let mut line = |a: Vec3, b: Vec3, color, width_px| lines.push(ThickLineSegment { a, b, color, width_px, depth_test: false });
        for axis in 0..3 {
            if b.max[axis] - b.min[axis] <= 1e-6 {
                continue;
            }
            let (ends, base) = dim_line(&b, axis);
            line(world(ends[0]), world(ends[1]), DIM, 1.8);
            for i in 0..2 {
                line(world(base[i]), world(ends[i]), DIM, 1.0);
            }
            // 草圖每軸兩側都有箭頭（四邊），實體只有正向一支。
            let sides: &[bool] = if t.opposite() { &[true, false] } else { &[true] };
            for &positive in sides {
                let id = HandleId { axis, positive };
                let on = t.drag.as_ref().map(|d| HandleId { axis: d.axis, positive: d.positive }).or(t.hover) == Some(id);
                let color = if on { ACTIVE } else { AXIS[axis] };
                let (origin, dir, tip) = handle_side(&self.core.camera, t.frame, &b, id, vp_h);
                let (origin, dir, tip) = (origin.as_vec3(), dir.as_vec3(), tip.as_vec3());
                let len = origin.distance(tip);
                let side = dir.cross(tip - self.core.camera.pos).normalize_or_zero() * len * 0.2;
                let neck = tip - dir * len * 0.42;
                line(origin, neck, color, 4.0);
                for (a, b) in [(neck + side, tip), (neck - side, tip), (neck - side, neck + side)] {
                    line(a, b, color, 3.0);
                }
                points.push(PointMarker { pos: origin, color, size_px: 7.0, depth_test: false });
            }
        }
    }

    pub(crate) fn resize_cursor_hint(t: &ResizeTool) -> &'static str {
        if t.drag.is_some() {
            "panel.resize.hint_release"
        } else if t.hover.is_some() {
            "panel.resize.hint_drag"
        } else {
            "panel.resize.hint_idle"
        }
    }

}

impl ArrangeCtx<'_> {
    /// 尺寸數值標籤、確認／取消鈕與下方面板。
    pub(crate) fn resize_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let Some(Arrange::Resize(mut t)) = self.arrange.take() else { return };
        let b = t.state.current();
        let screen = |p: DVec3| {
            let s = self.core.camera.world_to_screen(t.frame.transform_point3(p).as_vec3(), stage.width(), stage.height())?;
            Some(stage.min + vec2(s[0], s[1]))
        };
        let center = screen((DVec3::from_array(b.min) + DVec3::from_array(b.max)) * 0.5);
        let anchors: [Option<egui::Pos2>; 3] = std::array::from_fn(|axis| {
            if b.max[axis] - b.min[axis] <= 1e-6 {
                return None;
            }
            let (ends, _) = dim_line(&b, axis);
            // X 標籤靠左、Y 標籤靠上、Z 標籤靠下：都避開面中心箭頭
            // 與右下（草圖）／右上（實體）的確認鈕。
            let frac = if axis == 1 { 0.75 } else { 0.25 };
            let at = label_anchor([screen(ends[0])?, screen(ends[1])?], center?, frac);
            stage.shrink(4.0).contains(at).then_some(at)
        });
        // 確認鈕放在外框與箭頭的最右側外面，才不會蓋住把手
        // 高度線頂端跑出畫面時仍顯示，位置由 `constrain_to` 拉回畫面內
        let z_top = self.core.camera.world_to_screen(t.frame.transform_point3(dim_line(&b, 2).0[1]).as_vec3(), stage.width(), stage.height());
        let top = z_top.map(|s| stage.min + vec2(s[0], s[1])).map(|z_end| {
            let corners = (0..8).map(|i| {
                DVec3::from_array(std::array::from_fn(|a| if i >> a & 1 == 0 { b.min[a] } else { b.max[a] }))
            });
            let sides: &[bool] = if t.opposite() { &[true, false] } else { &[true] };
            let tips = (0..3)
                .flat_map(|a| sides.iter().map(move |&positive| HandleId { axis: a, positive }))
                .map(|id| handle_side(&self.core.camera, t.frame, &b, id, stage.height()).2);
            let right = corners
                .map(|p| t.frame.transform_point3(p))
                .chain(tips)
                .filter_map(|p| self.core.camera.world_to_screen(p.as_vec3(), stage.width(), stage.height()))
                .fold(0.0_f32, |m, s| m.max(s[0]));
            egui::pos2(z_end.x.max(stage.min.x + right), z_end.y)
        });
        let green = Color32::from_rgb(20, 154, 51);
        let frame = || {
            egui::Frame::NONE.fill(Color32::WHITE).stroke(Stroke::new(1.2, green)).corner_radius(5.0).inner_margin(Margin::symmetric(5, 2))
        };

        let mut commit = None;
        for (axis, at) in anchors.into_iter().enumerate() {
            let Some(at) = at else { continue };
            let value = self.core.unit.format_mm(t.state.size(axis));
            egui::Area::new(Id::unique(("resize_dim", axis)))
                .order(Order::Middle)
                .pivot(Align2::CENTER_CENTER)
                .fixed_pos(at)
                .show(ctx, |ui| {
                    frame().show(ui, |ui| {
                        ui.horizontal(|ui| match &mut t.edit {
                            Some(e) if e.axis == axis => {
                                let r = ui.add(egui::TextEdit::singleline(&mut e.buf).desired_width(52.0));
                                if std::mem::take(&mut e.focus) {
                                    ui_kit::focus_field(ui.ctx(), &r, e.buf.chars().count(), true);
                                }
                                ui_kit::disable_ime_while_focused(ui, &r);
                                if r.changed() {
                                    e.buf = ui_kit::normalize_length_input(&e.buf);
                                }
                                ui.label(RichText::new(self.core.unit.code()).size(11.5).weak());
                                if r.lost_focus() {
                                    let enter = ui.input(|i| i.key_pressed(Key::Enter));
                                    commit = Some(enter.then(|| (axis, geom::units::parse_length(&e.buf, self.core.unit))));
                                }
                            }
                            _ => {
                                let text = RichText::new(&value).size(12.5).color(green).strong();
                                let r = ui.add(egui::Label::new(text).sense(Sense::click()));
                                if r.on_hover_text(self.core.i18n.t_args("panel.resize.edit_tip", &[("name", self.core.i18n.t(NAME_KEYS[axis]))])).clicked() {
                                    t.edit = Some(LabelEdit { axis, buf: value.clone(), focus: true });
                                }
                            }
                        });
                    });
                });
        }
        if let Some(done) = commit {
            t.edit = None;
            match done {
                Some((axis, Some(v))) if t.state.set_size(axis, v) => {}
                Some(_) => self.set_err(self.core.i18n.t("err.resize.size_positive").to_owned()),
                None => {}
            }
        }

        let (mut confirm, mut cancel) = (false, false);
        let tile = |ui: &mut egui::Ui, icon: &str, tip: &str| {
            let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, 5.0, Color32::from_rgb(224, 236, 250));
            }
            icons.paint(ui, r.shrink(2.0), icon, 1.0);
            resp.on_hover_text(tip).clicked()
        };
        if let Some(at) = top {
            egui::Area::new(Id::unique("resize_check"))
                .order(Order::Middle)
                .pivot(Align2::LEFT_BOTTOM)
                .fixed_pos(at + vec2(18.0, -14.0))
                .constrain_to(stage)
                .show(ctx, |ui| {
                    frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            confirm |= tile(ui, "check", self.core.i18n.t("panel.resize.confirm_tip"));
                            cancel |= tile(ui, "cross", self.core.i18n.t("panel.resize.cancel_tip"));
                        });
                    });
                });
        }
        let sketch = t.is_sketch();
        bottom_area(ctx, "resize_panel", stage, |ui| {
            panel_title(ui, icons, "smartscale", self.core.i18n.t("tool.smartscale.label"));
            hint_text(ui, self.core.i18n.t(if sketch { "panel.resize.sketch_hint" } else { "panel.resize.hint" }));
            confirm |= ui
                .add(egui::Button::new(RichText::new(self.core.i18n.t("panel.button.confirm")).color(Color32::WHITE)).fill(Color32::from_rgb(47, 116, 208)))
                .clicked();
            cancel |= ui.button(self.core.i18n.t("panel.button.cancel")).clicked();
        });

        if !cancel {
            *self.arrange = Some(Arrange::Resize(t));
            if confirm {
                self.resize_confirm();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{label_anchor, Arrange};
    use crate::App;
    use egui::pos2;
    use session::Command;

    fn ready(app: &mut App) {
        let geom = app.doc().flatten(true)[0].geom.clone().into_owned();
        let geom::Geom::Nurbs { surface, .. } = &geom else { panic!("應為自由曲面") };
        let mesh = nurbs::tessellate(surface, nurbs::DISPLAY_TOLERANCE).unwrap();
        app.meshes.insert(geom::geom_key(&geom), mesh);
    }

    /// 轉過的自由曲面：尺寸線照世界 XYZ，確認後只有該軸變長，畫面網格立刻可用。
    #[test]
    fn rotated_freeform_is_measured_along_world_axes() {
        let surface = geom::nurbs::NurbsSurfaceData {
            split: false,
            degree_u: 1,
            degree_v: 1,
            knots_u: vec![0.0, 0.0, 1.0, 1.0],
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            count_u: 2,
            count_v: 2,
            points: vec![[0.0, 0.0, 0.0], [0.0, 20.0, 0.0], [50.0, 0.0, 0.0], [50.0, 20.0, 0.0]],
            weights: vec![1.0; 4],
        };
        let mut app = App::new();
        app.exec(Command::AddNurbs { surface, capped: false });
        let ids = app.selection().clone();
        app.exec(Command::Rotate { ids, axis: [0.0, 0.0, 1.0], angle_deg: 30.0, pivot: [0.0; 3] });
        ready(&mut app);

        app.toggle_smart_scale();
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let (wide, deep) = (50.0 * cos + 20.0 * sin, 50.0 * sin + 20.0 * cos);
        let Some(Arrange::Resize(t)) = &mut app.arrange else { panic!("應開啟智慧縮放") };
        assert!((t.state.size(0) - wide).abs() < 1e-3 && (t.state.size(1) - deep).abs() < 1e-3);
        assert!(t.state.set_size(0, wide * 2.0));
        app.resize_confirm();
        assert!(!app.status_is_err());

        let flat = app.doc().flatten(true).remove(0);
        let mesh = app.meshes.get(&geom::geom_key(&flat.geom)).expect("確認後應立即有新方向的網格");
        assert!(((mesh.bbox.max[0] - mesh.bbox.min[0]) - wide).abs() < 1e-3);
        let world = flat.world;
        assert!((world.x_axis.x - 2.0).abs() < 1e-9 && (world.y_axis.y - 1.0).abs() < 1e-9);
    }

    #[test]
    fn dim_label_sits_quarter_along_and_outside_the_arrow() {
        // 高度標籤（右邊垂直尺寸線）：原本在正中 (300,150) 蓋住往右的
        // 寬度箭頭；現在在上 1/4 處再往右推，離箭頭所在的 y=150 有 50px。
        let at = label_anchor([pos2(300.0, 250.0), pos2(300.0, 50.0)], pos2(200.0, 150.0), 0.75);
        assert_eq!(at, pos2(324.0, 100.0));
        // 寬度標籤（下邊水平尺寸線）：避開下邊正中的高度箭頭 (x=200)。
        let at = label_anchor([pos2(100.0, 200.0), pos2(300.0, 200.0)], pos2(200.0, 150.0), 0.25);
        assert_eq!(at, pos2(150.0, 224.0));
    }
}
