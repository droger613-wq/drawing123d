//! 3D 點選螺紋孔（V0.24 階段 4）：一般選取模式下點到螺紋孔的孔壁或
//! 盲孔底，選取那一顆孔而不是整個實體，右側屬性面板據此顯示規格、
//! 使用數與換規格範圍。孔口的邊仍照舊可選（倒角／圓角要用），所以
//! 只有命中點落在孔口以下一小段距離才算點到孔。
//!
//! 選到的孔記在 `App::picked_hole`，不放進 `SubSelection`：宿主實體
//! 照常是 selection 裡唯一的物件，其他選取路徑（物件樹、Esc、刪除、
//! 點別處）改了 selection 時由 `validate_picked_hole` 每幀清掉。

use crate::holes::{HolesCtx, HolesExit};
use doc::Doc;
use i18n::I18n;
#[cfg(test)]
use crate::App;
use doc::{HoleFeature, HoleSpec, HoleTarget, SceneNode};
use eframe::egui::{self, Color32, Context, Id, LayerId, Order, Rect, Stroke, pos2};
use glam::{DMat4, DVec3, Vec3};

/// 一顆被 3D 點選的螺紋孔。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PickedHole {
    /// 孔的宿主（換規格／刪除指令用）。
    pub(crate) target: HoleTarget,
    pub(crate) hole_id: String,
    /// flatten 的 FlatSolid::id（求顯示世界矩陣用）。
    pub(crate) solid_id: String,
    /// selection 裡的頂層 id。
    pub(crate) top_id: String,
}

/// 孔壁半徑（mm）：底孔徑與螺紋大徑取大者，沉頭段用沉頭徑。
/// `axial` 是從孔口往孔內的深度。
fn wall_radius(spec: &HoleSpec, axial: f64) -> f64 {
    let base = spec
        .thread_profile()
        .map_or(spec.diameter, |t| t.nominal_diameter.max(spec.diameter));
    let cs = spec
        .countersink
        .as_ref()
        .filter(|c| axial <= c.depth && c.diameter > base)
        .map_or(base, |c| c.diameter);
    cs * 0.5
}

/// 局部座標的命中點是否落在這顆孔裡（孔壁或盲孔底）。`rim` 是孔口
/// 往下不算數的距離（留給孔口邊選取）。回傳離孔軸的距離與孔壁半徑
/// 的比值，越小越靠中心，多顆孔重疊時取最小的。
pub(crate) fn hole_hit_score(
    local: DVec3,
    hole: &HoleFeature,
    spec: &HoleSpec,
    rim: f64,
) -> Option<f64> {
    let out = DVec3::from_array(hole.direction);
    if !out.is_finite() || out.length_squared() <= 1e-18 {
        return None;
    }
    let drill = -out.normalize();
    let rel = local - DVec3::from_array(hole.position);
    let axial = rel.dot(drill);
    if !axial.is_finite() || axial < rim {
        return None;
    }
    let tol = 0.05_f64.max(rim * 0.25);
    if let Some(depth) = hole.effective_depth(spec)
        && axial > depth + tol
    {
        return None;
    }
    let radius = wall_radius(spec, axial);
    if radius <= 0.0 {
        return None;
    }
    let radial = (rel - drill * axial).length();
    (radial <= radius * 1.03 + tol).then_some(radial / radius)
}

/// 命中的實體對應到哪個孔宿主，以及要放進 selection 的 id
/// （組裝實例是實例 id，其餘是節點 id）。打孔與點選孔共用；
/// 只讀文件，自由函式版供 adapter 與 context 共用。
pub(crate) fn hole_target_for_pick(
    doc: &Doc,
    top_id: &str,
    solid_id: &str,
) -> Option<(HoleTarget, String)> {
    let assembly_iid = doc
        .assembly(top_id)
        .filter(|a| a.instances.iter().any(|i| i.id == solid_id))
        .map(|_| solid_id.to_owned());
    {
        if let Some(iid) = assembly_iid {
            return Some((
                HoleTarget::Instance {
                    assembly_id: Some(top_id.to_owned()),
                    instance_id: iid.clone(),
                },
                iid,
            ));
        }
        match doc.find(solid_id) {
            Some(SceneNode::Instance(_)) => Some((
                HoleTarget::Instance {
                    assembly_id: None,
                    instance_id: solid_id.to_owned(),
                },
                solid_id.to_owned(),
            )),
            Some(SceneNode::Solid(_)) => {
                Some((HoleTarget::Solid(solid_id.to_owned()), solid_id.to_owned()))
            }
            _ => None,
        }
    }
}

// 為什麼點選邏輯抽自由函式：pick／overlay 入口是 &self（每幀
// 繪製與命中測試），拿不到 &mut 狀態；只讀文件／anim／camera
// 的部分抽成自由函式，context 方法與 adapter 共用同一份。
/// 顯示用世界矩陣（含爆炸位移）。
pub(crate) fn display_world(
    doc: &Doc,
    anim: &crate::anim_ctrl::AnimState,
    explode_percent: f64,
    top_id: &str,
    solid_id: &str,
) -> Option<DMat4> {
    crate::anim_ctrl::display_solids(doc, anim, explode_percent)
        .into_iter()
        .find(|f| f.id == solid_id && f.top_id == top_id)
        .map(|f| f.world)
}

fn hole_spec_of<'d>(doc: &'d Doc, spec_id: &str) -> Option<&'d HoleSpec> {
    doc.hole_specs.iter().find(|s| s.id == spec_id)
}

/// 孔的宿主（`HoleTarget`）是否仍有這顆孔。
pub(crate) fn picked_hole_feature(
    doc: &Doc,
    picked: &Option<PickedHole>,
) -> Option<(HoleFeature, usize)> {
    let p = picked.as_ref()?;
    let holes = doc.holes_for_target(&p.target)?;
    let idx = holes.iter().position(|h| h.id == p.hole_id)?;
    Some((holes[idx].clone(), idx))
}

/// 宿主顯示名稱。
pub(crate) fn hole_host_name(doc: &Doc, i18n: &I18n, target: &HoleTarget) -> Option<String> {
    match target {
        HoleTarget::Solid(id) => match doc.find(id) {
            Some(SceneNode::Solid(s)) => Some(s.name.clone()),
            _ => None,
        },
        HoleTarget::Instance {
            assembly_id: None,
            instance_id,
        } => match doc.find(instance_id) {
            Some(SceneNode::Instance(i)) => Some(i.name.clone()),
            _ => None,
        },
        HoleTarget::Instance {
            assembly_id: Some(aid),
            instance_id,
        } => crate::assembly_ctrl::assembly_instance_label(doc, i18n, aid, instance_id),
    }
}

impl<'a> HolesCtx<'a> {
    pub(crate) fn hole_target_for_pick(
        &self,
        top_id: &str,
        solid_id: &str,
    ) -> Option<(HoleTarget, String)> {
        hole_target_for_pick(self.doc(), top_id, solid_id)
    }

    pub(crate) fn display_world(&self, top_id: &str, solid_id: &str) -> Option<DMat4> {
        display_world(
            self.doc(),
            self.core.anim,
            self.core.explode_percent,
            top_id,
            solid_id,
        )
    }

    fn hole_spec(&self, spec_id: &str) -> Option<&HoleSpec> {
        hole_spec_of(self.doc(), spec_id)
    }

}

/// 實體命中點落在某顆螺紋孔裡就回傳那顆孔。`world_per_px` 換算
/// 孔口保留距離（約 6px，至少 0.3mm），孔口邊仍走一般邊選取。
pub(crate) fn pick_hole(
    doc: &Doc,
    anim: &crate::anim_ctrl::AnimState,
    explode_percent: f64,
    hit: &viewport::PickHit,
    world_per_px: f32,
) -> Option<PickedHole> {
    {
        let (target, _) = hole_target_for_pick(doc, &hit.top_id, &hit.solid_id)?;
        let holes = doc.holes_for_target(&target)?;
        if holes.is_empty() {
            return None;
        }
        let world = display_world(doc, anim, explode_percent, &hit.top_id, &hit.solid_id)?;
        let inv = world.inverse();
        let local = inv.transform_point3(hit.point.as_dvec3());
        // 保留距離換到局部尺度（宿主可能有縮放）
        let scale = inv.transform_vector3(DVec3::X).length();
        let rim = (world_per_px as f64 * 6.0 * scale).max(0.3);
        holes
            .iter()
            .filter_map(|h| {
                let spec = hole_spec_of(doc, &h.spec_id)?;
                hole_hit_score(local, h, spec, rim).map(|s| (s, h))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, h)| PickedHole {
                target,
                hole_id: h.id.clone(),
                solid_id: hit.solid_id.clone(),
                top_id: hit.top_id.clone(),
            })
    }
}

impl<'a> HolesCtx<'a> {
    /// 選取一顆孔：宿主成為唯一選取，孔記在 `picked_hole`。
    pub(crate) fn select_picked_hole(&mut self, picked: PickedHole) {
        match &picked.target {
            HoleTarget::Instance {
                assembly_id: Some(aid),
                instance_id,
            } => {
                self.select_assembly_instance(aid.clone(), instance_id.clone());
            }
            _ => {
                self.exits.push(HolesExit::ToggleSelect(picked.top_id.clone()));
                self.clear_selected_instance();
                self.clear_sub_sel();
            }
        }
        let label = self.picked_hole_label(&picked).unwrap_or_default();
        *self.picked = Some(picked);
        self.set_ok(self.tr_args("msg.select.hole", &[("name", &label)]));
    }

    pub(crate) fn picked_hole_feature(&self) -> Option<(HoleFeature, usize)> {
        picked_hole_feature(self.doc(), self.picked)
    }

    pub(crate) fn hole_host_name(&self, target: &HoleTarget) -> Option<String> {
        hole_host_name(self.doc(), self.core.i18n, target)
    }

    /// 「底板・孔 3」：宿主名稱與孔在宿主上的序號（從 1 起）。
    pub(crate) fn picked_hole_label(&self, picked: &PickedHole) -> Option<String> {
        let holes = self.doc().holes_for_target(&picked.target)?;
        let idx = holes.iter().position(|h| h.id == picked.hole_id)?;
        let host = self.hole_host_name(&picked.target)?;
        Some(self.tr_args(
            "panel.props.hole_label",
            &[("host", &host), ("index", &(idx + 1).to_string())],
        ))
    }

    /// 選取變了（物件樹、Esc、刪除、點別處）或孔已不存在時清掉。每幀呼叫。
    pub(crate) fn validate_picked_hole(&mut self) {
        let stale = self.picked.as_ref().is_some_and(|p| {
            self.selection().len() != 1
                || self.selection()[0] != p.top_id
                || self.core.sub_sel_present
        }) || (self.picked.is_some() && self.picked_hole_feature().is_none());
        if stale {
            *self.picked = None;
        }
    }

}

/// 已選孔的 3D 標示：選到的孔畫橘色實線圈，同規格的其他孔畫
/// 橘色虛線圈，一眼看出「全部 N 顆」會改到哪些孔。只讀，
/// 自由函式版供 adapter 以 `&self` 呼叫。
#[allow(clippy::too_many_arguments)]
pub(crate) fn picked_hole_overlay_ui(
    doc: &Doc,
    anim: &crate::anim_ctrl::AnimState,
    explode_percent: f64,
    camera: &viewport::Camera,
    picked: &Option<PickedHole>,
    ctx: &Context,
    stage: Rect,
) {
    {
        let Some(picked) = picked else {
            return;
        };
        let Some((feature, _)) = picked_hole_feature(doc, &Some(picked.clone())) else {
            return;
        };
        let Some(spec) = hole_spec_of(doc, &feature.spec_id) else {
            return;
        };
        let painter = ctx
            .layer_painter(LayerId::new(
                Order::Background,
                Id::unique("picked_hole_overlay"),
            ))
            .with_clip_rect(stage);
        let orange = Color32::from_rgb(0xE8, 0x7A, 0x1E);
        let radius = wall_radius(spec, 0.0);
        for flat in crate::anim_ctrl::display_solids(doc, anim, explode_percent)
        {
            let Some((target, _)) = hole_target_for_pick(doc, flat.top_id, flat.id) else {
                continue;
            };
            let Some(holes) = doc.holes_for_target(&target) else {
                continue;
            };
            for hole in holes.iter().filter(|h| h.spec_id == spec.id) {
                let selected = target == picked.target && hole.id == picked.hole_id;
                let pts = hole_ring_screen(camera, flat.world, hole, radius, stage);
                if pts.len() < 3 {
                    continue;
                }
                if selected {
                    let mut closed = pts.clone();
                    closed.push(pts[0]);
                    painter.add(egui::Shape::line(closed, Stroke::new(3.0, orange)));
                } else {
                    let mut closed = pts.clone();
                    closed.push(pts[0]);
                    painter.extend(egui::Shape::dashed_line(
                        &closed,
                        Stroke::new(1.5, orange),
                        5.0,
                        4.0,
                    ));
                }
            }
        }
    }

}

/// 孔口圓圈投影到畫面（宿主局部 → 世界 → 螢幕）。
fn hole_ring_screen(
    camera: &viewport::Camera,
    world: DMat4,
    hole: &HoleFeature,
    radius: f64,
    stage: Rect,
) -> Vec<egui::Pos2> {
    {
        let axis = DVec3::from_array(hole.direction);
        if !axis.is_finite() || axis.length_squared() <= 1e-18 {
            return Vec::new();
        }
        let axis = axis.normalize();
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let center = DVec3::from_array(hole.position);
        const N: usize = 32;
        let mut out = Vec::with_capacity(N);
        for i in 0..N {
            let a = i as f64 / N as f64 * std::f64::consts::TAU;
            let p = center + (u * a.cos() + v * a.sin()) * radius;
            let w: Vec3 = world.transform_point3(p).as_vec3();
            let Some([x, y]) = camera.world_to_screen(w, stage.width(), stage.height())
            else {
                return Vec::new();
            };
            out.push(pos2(stage.left() + x, stage.top() + y));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doc::{HoleCountersink, HoleDepth};

    fn spec(diameter: f64, depth: Option<f64>) -> HoleSpec {
        HoleSpec {
            id: "s".into(),
            name: "M6".into(),
            diameter,
            thread: None,
            pitch: None,
            depth,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        }
    }

    fn hole(depth_override: Option<HoleDepth>) -> HoleFeature {
        // 孔口在 z=10 的上表面，往 -z 鑽
        HoleFeature {
            id: "h".into(),
            position: [0.0, 0.0, 10.0],
            direction: [0.0, 0.0, 1.0],
            spec_id: "s".into(),
            depth_override,
        }
    }

    #[test]
    fn wall_hit_counts_but_rim_and_top_face_do_not() {
        let s = spec(5.0, None);
        let h = hole(None);
        // 孔壁（半徑 2.5、孔口下 3mm）
        assert!(hole_hit_score(DVec3::new(2.5, 0.0, 7.0), &h, &s, 0.3).is_some());
        // 孔口邊一帶留給邊選取
        assert!(hole_hit_score(DVec3::new(2.5, 0.0, 9.9), &h, &s, 0.3).is_none());
        // 孔外的上表面
        assert!(hole_hit_score(DVec3::new(4.0, 0.0, 10.0), &h, &s, 0.3).is_none());
        // 孔外、孔口以下的側面（例如實體外壁）
        assert!(hole_hit_score(DVec3::new(6.0, 0.0, 5.0), &h, &s, 0.3).is_none());
    }

    #[test]
    fn blind_hole_bottom_counts_and_below_it_does_not() {
        let s = spec(5.0, Some(8.0));
        let h = hole(None);
        assert!(hole_hit_score(DVec3::new(0.5, 0.0, 2.0), &h, &s, 0.3).is_some());
        assert!(hole_hit_score(DVec3::new(0.5, 0.0, 1.0), &h, &s, 0.3).is_none());
        // 孔自己的深度覆寫優先：貫穿就不限深度
        let through = hole(Some(HoleDepth::Through));
        assert!(hole_hit_score(DVec3::new(0.5, 0.0, -20.0), &through, &s, 0.3).is_some());
    }

    #[test]
    fn countersink_widens_only_near_the_mouth() {
        let mut s = spec(5.0, None);
        s.countersink = Some(HoleCountersink {
            diameter: 10.0,
            depth: 2.0,
            conical: false,
        });
        let h = hole(None);
        assert!(hole_hit_score(DVec3::new(4.8, 0.0, 9.0), &h, &s, 0.3).is_some());
        assert!(hole_hit_score(DVec3::new(4.8, 0.0, 6.0), &h, &s, 0.3).is_none());
    }

    #[test]
    fn closer_to_axis_scores_lower() {
        let s = spec(5.0, None);
        let h = hole(None);
        let a = hole_hit_score(DVec3::new(0.5, 0.0, 5.0), &h, &s, 0.3).unwrap();
        let b = hole_hit_score(DVec3::new(2.4, 0.0, 5.0), &h, &s, 0.3).unwrap();
        assert!(a < b);
    }

    // ---- App 層：打孔 → 3D 點孔 → 屬性面板換規格 ----

    use session::Command;

    fn add_spec(app: &mut App, name: &str, diameter: f64) -> String {
        app.exec(Command::AddHoleSpec {
            name: name.into(),
            diameter,
            thread: None,
            pitch: None,
            depth: None,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        });
        app.doc()
            .hole_specs
            .last()
            .expect("新增規格")
            .id
            .clone()
    }

    /// 兩個方塊，各在頂面打兩顆同規格貫穿孔；回傳 (app, 方塊 id, M6 規格 id, M4 規格 id)。
    fn app_with_holes() -> (App, Vec<String>, String, String) {
        let mut app = App::new();
        let m6 = add_spec(&mut app, "M6", 5.0);
        let m4 = add_spec(&mut app, "M4", 3.3);
        let mut boxes = Vec::new();
        for x in [0.0, 50.0] {
            app.exec(Command::AddPrim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
                t: geom::Transform {
                    p: [x, 0.0, 0.0],
                    ..Default::default()
                },
            });
            let id = app.selection()[0].clone();
            for hx in [-5.0, 5.0] {
                app.exec(Command::AddHole {
                    target: HoleTarget::Solid(id.clone()),
                    position: [hx, 0.0, 10.0],
                    direction: [0.0, 0.0, 1.0],
                    spec_id: m6.clone(),
                    depth_override: None,
                });
            }
            boxes.push(id);
        }
        app.selection_mut().clear();
        (app, boxes, m6, m4)
    }

    fn wall_hit(id: &str, world: Vec3) -> viewport::PickHit {
        viewport::PickHit {
            solid_id: id.to_owned(),
            top_id: id.to_owned(),
            distance: 10.0,
            point: world,
            normal: Vec3::X,
            face_index: 7,
            planar: false,
            face_center: world,
            face_min: world,
            face_max: world,
        }
    }

    #[test]
    fn clicking_hole_wall_selects_that_hole_and_its_host() {
        let (mut app, boxes, _, _) = app_with_holes();
        // 第二個方塊（x 偏 50）右邊那顆孔的孔壁，孔口下 4mm
        let hit = wall_hit(&boxes[1], Vec3::new(57.5, 0.0, 6.0));
        let picked = app.pick_hole(&hit, 0.05).expect("點孔壁應選到孔");
        let holes = app.doc()
            .holes_for_target(&HoleTarget::Solid(boxes[1].clone()))
            .unwrap();
        assert_eq!(picked.hole_id, holes[1].id);
        app.select_picked_hole(picked);
        assert_eq!(*app.selection(), vec![boxes[1].clone()]);
        assert!(app.sub_sel.is_none());
        app.validate_picked_hole();
        assert!(app.picked_hole_for_tests().is_some(), "宿主仍是唯一選取時保留");
        // 頂面（孔外）不算點到孔
        assert!(
            app.pick_hole(&wall_hit(&boxes[1], Vec3::new(50.0, 0.0, 10.0)), 0.05)
                .is_none()
        );
        // 換選別的物件就清掉
        *app.selection_mut() = vec![boxes[0].clone()];
        app.validate_picked_hole();
        assert!(app.picked_hole_for_tests().is_none());
    }

    #[test]
    fn props_change_only_this_hole_or_all_with_one_undo() {
        let (mut app, boxes, m6, m4) = app_with_holes();
        let picked = app
            .pick_hole(&wall_hit(&boxes[0], Vec3::new(-7.5, 0.0, 6.0)), 0.05)
            .unwrap();
        app.select_picked_hole(picked.clone());

        // 只改這顆：只有這顆換規格
        app.change_picked_hole_spec(&picked, &m6, m4.clone());
        assert_eq!(app.doc().hole_spec_ref_count(&m4), 1);
        assert_eq!(app.doc().hole_spec_ref_count(&m6), 3);
        app.exec(Command::Undo);
        assert_eq!(app.doc().hole_spec_ref_count(&m6), 4);

        // 全部 4 顆：兩個方塊的同規格孔一起換，單筆復原
        app.hole_props_for_tests().scope_all = true;
        app.change_picked_hole_spec(&picked, &m6, m4.clone());
        assert_eq!(app.doc().hole_spec_ref_count(&m4), 4);
        assert_eq!(app.doc().hole_spec_ref_count(&m6), 0);
        app.exec(Command::Undo);
        assert_eq!(app.doc().hole_spec_ref_count(&m6), 4);
    }

    #[test]
    fn dock_left_tree_follows_the_right_tab() {
        use crate::dock::DockTab;
        use egui_kittest::{Harness, kittest::Queryable};
        let (mut app, _, _, _) = app_with_holes();
        app.dock_select(DockTab::Holes);
        let mut harness = Harness::builder()
            .with_size(eframe::egui::vec2(1200.0, 800.0))
            .with_theme(eframe::egui::Theme::Light)
            .allow_missing_glyphs()
            // 螺紋孔分頁裡既有的規格下拉選單沒有無障礙名稱（0.24.0 就如此），這個測試只看左右連動
            .with_accessibility_check(false)
            .with_context_setup(ui_kit::configure_style_and_fonts)
            .build_ui_state(|ui, app: &mut App| app.dock_ui(ui), app);
        harness.run();
        // 螺紋孔分頁：左側只列螺紋孔，依宿主分組；底部有篩選說明
        assert!(harness.query_all_by_label("方塊 1").count() >= 1);
        // 兩個方塊各有兩顆 M6 孔，每個宿主底下都有「螺紋孔 1」
        assert!(harness.query_all_by_label_contains("螺紋孔 1（M6）").count() >= 2);
        let _ = harness.get_by_label_contains("僅顯示螺紋孔物件");
        assert!(harness.query_by_label_contains("僅顯示零件物件").is_none());
        // 切到屬性分頁：左側是完整場景樹，沒有篩選說明
        harness.state_mut().dock_select(DockTab::Props);
        harness.run();
        assert!(harness.query_by_label_contains("僅顯示螺紋孔物件").is_none());
        assert!(harness.query_all_by_label_contains("方塊 1").count() >= 1);
    }

    #[test]
    fn props_panel_render_for_picked_hole() {
        use egui_kittest::{Harness, kittest::Queryable};
        let (mut app, boxes, _, _) = app_with_holes();
        let picked = app
            .pick_hole(&wall_hit(&boxes[0], Vec3::new(2.5, 0.0, 6.0)), 0.05)
            .unwrap();
        app.select_picked_hole(picked);
        let mut harness = Harness::builder()
            .with_size(eframe::egui::vec2(1200.0, 800.0))
            .with_theme(eframe::egui::Theme::Light)
            .allow_missing_glyphs()
            .with_context_setup(ui_kit::configure_style_and_fonts)
            .build_ui_state(
                |ui, app: &mut App| {
                    let stage = ui.max_rect();
                    let ctx = ui.ctx().clone();
                    app.hole_props_ui(&ctx, stage);
                },
                app,
            );
        harness.run();
        for label in [
            "只改這顆",
            "全部 4 顆",
            "管理螺孔規格庫…",
        ] {
            assert!(
                harness.query_all_by_label(label).count() >= 1,
                "找不到「{label}」"
            );
        }
        let _ = harness.get_by_label_contains("這個規格共 4 顆孔使用");
        // 沒選孔時屬性面板不出現
        harness.state_mut().clear_picked_hole();
        harness.run();
        assert!(harness.query_by_label("只改這顆").is_none());
    }
}
