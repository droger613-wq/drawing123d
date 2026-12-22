//! 動畫分頁的「沿路徑移動」（0.33.6 簡化）：[選取移動物件]→[選取移動路徑]，在畫面上
//! 點草圖線段組成路徑，可跨多張草圖、不同平面；路徑不需碰到物件（保留
//! 目前偏移），段與段斷開自動以直線補段接上，面板只留時長與速度。
//! 新增與修改都經 `automation::ops::anim`
//! 規劃成一筆指令（CLI 的 `anim_path_add` 用同一套檢查），每次確認一個復原步驟。

use super::AnimCtx;
use crate::anim_ctrl::AnimSection;
use automation::ops::anim as ops;
use eframe::egui::{self, Color32, Context, Id, LayerId, Order, RichText, Stroke, Ui};
use geom::anim::path::{orient_segments, resolve_path};
use geom::anim::{
    ActionKind, AnimScene, AnimTarget, DiagCode, Easing, PathMotion, PathOrient, PathSeg, math,
};
use glam::Vec3;
use session::Command;
use ui_kit::{LIGHT_CAD, num_field_value};
use viewport::subpick::{SketchPickKind, pick_sketch};

const PATH_COLOR: Color32 = Color32::from_rgb(0x0E, 0x7C, 0x86);
const BAD: Color32 = Color32::from_rgb(0xC0, 0x26, 0x26);

/// 沿路徑移動的編輯狀態（新增或修改一個動作）。
// 路徑編輯的暫態：選取中的線段與目標物件，確認才寫入文件；
// 取消不留半成品，與 panels 的放置流程同原則。
pub(crate) struct PathEdit {
    /// 修改既有動作時是 (段落 id, 動作 id)；新增時是 None。
    editing: Option<(String, String)>,
    targets: Vec<AnimTarget>,
    pub(crate) segs: Vec<PathSeg>,
    /// 在畫面上點草圖線段加入路徑。
    pub(crate) picking: bool,
    /// 加入線段時自動判斷每段走向；手動反轉某段後關閉。
    auto_orient: bool,
    join_tol: f64,
    closed_start: f64,
    /// None＝目標的包圍盒中心。
    base: Option<[f64; 3]>,
    align_start: bool,
    tangent: bool,
    forward: [f64; 3],
    up: [f64; 3],
    duration: f64,
    easing: Easing,
}

impl PathEdit {
    pub(crate) fn new(targets: Vec<AnimTarget>) -> Self {
        Self {
            editing: None,
            targets,
            segs: Vec::new(),
            picking: true,
            auto_orient: true,
            join_tol: geom::anim::default_join_tol(),
            closed_start: 0.0,
            base: None,
            // 路徑只要接近物件即可：保留目前偏移，不要求碰到。
            align_start: false,
            tangent: false,
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            duration: 2.0,
            easing: Easing::Linear,
        }
    }

    fn orient(&self) -> PathOrient {
        if self.tangent {
            PathOrient::Tangent {
                forward: self.forward,
                up: self.up,
                relative: false,
            }
        } else {
            PathOrient::Fixed
        }
    }

    /// 依插入直線分成幾串，各串重新判斷走向。
    pub(crate) fn reorient(&mut self, scene: &AnimScene) {
        if !self.auto_orient {
            return;
        }
        let mut start = 0;
        for i in 0..=self.segs.len() {
            if i == self.segs.len() || matches!(self.segs[i], PathSeg::Bridge) {
                if start < i {
                    orient_segments(&mut self.segs[start..i], scene);
                }
                start = i + 1;
            }
        }
    }
    /// 段與段斷開時自動插入直線補段，使用者選完物件與路徑即可加入。
    fn bridged_segments(&self, scene: &AnimScene) -> Vec<PathSeg> {
        let mut out: Vec<PathSeg> = Vec::new();
        let mut prev_end: Option<[f64; 3]> = None;
        for seg in &self.segs {
            match seg {
                PathSeg::Bridge => {
                    if prev_end.is_some() {
                        out.push(PathSeg::Bridge);
                    }
                }
                PathSeg::Entity { .. } => {
                    if let (Some(end), Some(pts)) = (prev_end, seg_points(scene, seg)) {
                        if let Some(first) = pts.first() {
                            let gap = math::dist(*first, end);
                            if gap > self.join_tol.max(1e-6)
                                && !matches!(out.last(), Some(PathSeg::Bridge))
                            {
                                out.push(PathSeg::Bridge);
                            }
                        }
                    }
                    out.push(seg.clone());
                    if let Some(pts) = seg_points(scene, seg) {
                        prev_end = pts.last().copied();
                    }
                }
            }
        }
        while matches!(out.last(), Some(PathSeg::Bridge)) {
            out.pop();
        }
        out
    }
}

/// 一段在畫面上要畫的點（世界座標，已依走向排好）。
fn seg_points(scene: &AnimScene, seg: &PathSeg) -> Option<Vec<[f64; 3]>> {
    let PathSeg::Entity {
        sketch_id,
        entity_id,
        reversed,
    } = seg
    else {
        return None;
    };
    let src = scene.sketches.get(sketch_id)?;
    let (_, pts, _) = src.entities.iter().find(|(id, _, _)| id == entity_id)?;
    let mut pts = pts.clone();
    if *reversed {
        pts.reverse();
    }
    Some(pts)
}

fn v3(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

impl AnimCtx<'_> {
    pub(crate) fn anim_path_picking(&self) -> bool {
        self.state.path.as_ref().is_some_and(|p| p.picking) && self.state.rec.is_none()
    }

    /// 點選草圖線段加入路徑；點到空白或面時提示。
    pub(crate) fn anim_path_pick(&mut self, orig: Vec3, dir: Vec3, height: f32) {
        let sketches = self.collect_sketch_pick_targets();
        let hit = pick_sketch(
            orig,
            dir,
            |p| self.core.camera.world_per_px(p, height),
            &sketches,
        );
        let Some(hit) = hit else {
            self.queue_set_err(self.tr("panel.anim.path_pick_miss").to_owned());
            return;
        };
        let SketchPickKind::Entity(entity_id) = hit.kind else {
            self.queue_set_err(self.tr("panel.anim.path_pick_miss").to_owned());
            return;
        };
        let scene = self.doc().anim_scene();
        let Some(pe) = self.state.path.as_mut() else {
            return;
        };
        let seg = PathSeg::Entity {
            sketch_id: hit.sketch_id,
            entity_id,
            reversed: false,
        };
        let dup = pe.segs.iter().any(|s| match (s, &seg) {
            (
                PathSeg::Entity {
                    sketch_id: a,
                    entity_id: b,
                    ..
                },
                PathSeg::Entity {
                    sketch_id: c,
                    entity_id: d,
                    ..
                },
            ) => a == c && b == d,
            _ => false,
        });
        if dup {
            self.queue_set_err(self.tr("panel.anim.path_pick_dup").to_owned());
            return;
        }
        pe.segs.push(seg);
        pe.reorient(&scene);
        let n = pe.segs.len().to_string();
        self.queue_set_ok(self.tr_args("panel.anim.path_picked", &[("n", &n)]));
    }

    /// 目標的包圍盒中心（用目前已算好的網格；沒有網格時用物件原點）。
    fn anim_path_default_base(&self, targets: &[AnimTarget]) -> [f64; 3] {
        ops::default_base(self.doc(), targets, |f| {
            let dm = self.core.meshes.get(&geom::geom_key(&f.geom))?;
            let mut min = [f64::INFINITY; 3];
            let mut max = [f64::NEG_INFINITY; 3];
            for p in dm.positions.chunks_exact(3) {
                let w = f.world.transform_point3(glam::DVec3::new(
                    p[0] as f64,
                    p[1] as f64,
                    p[2] as f64,
                ));
                for (i, c) in [w.x, w.y, w.z].into_iter().enumerate() {
                    min[i] = min[i].min(c);
                    max[i] = max[i].max(c);
                }
            }
            min[0].is_finite().then_some((min, max))
        })
    }

    pub(crate) fn anim_path_build(&self, pe: &PathEdit) -> Result<PathMotion, automation::ApiError> {
        let base = pe
            .base
            .unwrap_or_else(|| self.anim_path_default_base(&pe.targets));
        ops::build_path(
            self.doc(),
            ops::PathBuild {
                targets: &pe.targets,
                segments: pe.bridged_segments(&self.doc().anim_scene()),
                auto_orient: false,
                auto_extend: false,
                join_tol: Some(pe.join_tol),
                closed_start: Some(pe.closed_start),
                base_world: base,
                align_start: pe.align_start,
                orient: pe.orient(),
            },
        )
    }

    /// 開始修改既有的沿路徑動作。
    pub(crate) fn anim_path_edit_existing(&mut self, clip_id: &str, action_id: &str) {
        let Some(a) = self.doc()
            .anim_clip(clip_id)
            .and_then(|c| c.find_action(action_id))
            .cloned()
        else {
            return;
        };
        let ActionKind::Path(pm) = &a.kind else {
            return;
        };
        let scene = self.doc().anim_scene_nodes();
        let base = a
            .targets
            .first()
            .and_then(|t| scene.rest_world(t))
            .map(|w| math::transform_point(&w, pm.base_local));
        let (tangent, forward, up) = match pm.orient {
            PathOrient::Tangent { forward, up, .. } => (true, forward, up),
            PathOrient::Fixed => (false, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        };
        let mut pe = PathEdit::new(a.targets.clone());
        pe.editing = Some((clip_id.to_owned(), action_id.to_owned()));
        pe.segs = pm.segments.clone();
        pe.picking = false;
        pe.auto_orient = false;
        pe.join_tol = pm.join_tol;
        pe.closed_start = pm.closed_start;
        pe.base = base;
        pe.align_start = pm.align_start;
        pe.tangent = tangent;
        pe.forward = forward;
        pe.up = up;
        pe.duration = a.duration;
        pe.easing = a.easing;
        self.state.path = Some(pe);
    }

    /// 診斷改成介面文字（中文直接用指令的錯誤訊息）。
    fn anim_path_status(
        &self,
        pe: &PathEdit,
        built: &Result<PathMotion, automation::ApiError>,
    ) -> (String, bool) {
        match built {
            Ok(pm) => {
                let scene = self.doc().anim_scene();
                let (path, _) = resolve_path(pm, &scene, "");
                let Some(path) = path else {
                    return (self.tr("panel.anim.path_invalid").to_owned(), false);
                };
                let mut s = self.tr_args(
                    "panel.anim.path_ok",
                    &[
                        ("length", &format!("{:.1}", path.length)),
                        ("count", &pm.segments.len().to_string()),
                    ],
                );
                if path.closed {
                    s.push_str(self.tr("panel.anim.path_closed"));
                }
                if !path.corners.is_empty() {
                    s.push_str(&self.tr_args(
                        "panel.anim.path_corners",
                        &[("count", &path.corners.len().to_string())],
                    ));
                }
                (s, true)
            }
            Err(e) if self.anim_zh() => (e.message.clone(), false),
            Err(_) => {
                // 非中文介面：自己依診斷組句子
                let scene = self.doc().anim_scene();
                let pm = PathMotion {
                    segments: pe.segs.clone(),
                    closed_start: pe.closed_start,
                    join_tol: pe.join_tol,
                    chord_tol: geom::anim::default_chord_tol(),
                    base_local: [0.0; 3],
                    align_start: pe.align_start,
                    orient: PathOrient::Fixed,
                };
                let (_, diags) = resolve_path(&pm, &scene, "");
                let msg = diags.iter().find_map(|d| match d.code {
                    DiagCode::PathGap => {
                        let p: Vec<&str> = d.detail.split('|').collect();
                        let n = |i: usize| {
                            p.get(i)
                                .and_then(|s| s.parse::<usize>().ok())
                                .map(|v| (v + 1).to_string())
                        };
                        Some(self.tr_args(
                            "panel.anim.path_gap",
                            &[
                                ("a", &n(0).unwrap_or_default()),
                                ("b", &n(1).unwrap_or_default()),
                                ("gap", p.get(2).copied().unwrap_or("")),
                            ],
                        ))
                    }
                    DiagCode::MissingPathEntity => {
                        Some(self.tr("panel.anim.path_missing").to_owned())
                    }
                    DiagCode::PathInvalid => Some(self.tr("panel.anim.path_invalid").to_owned()),
                    _ => None,
                });
                (
                    msg.unwrap_or_else(|| self.tr("err.anim.edit_failed").to_owned()),
                    false,
                )
            }
        }
    }

    /// 動畫分頁的「沿路徑移動」區塊（0.33.6 簡化）：
    /// [選取移動物件] → [選取移動路徑] → 時長／速度 → [加入段落]。
    /// 還沒有段落時，加入段落會自動先建立一個段落。
    pub(crate) fn anim_path_ui(&mut self, ui: &mut Ui) {
        let title = self.tr("panel.anim.path_title").to_owned();
        egui::CollapsingHeader::new(title)
            .id_salt("anim_path_tools")
            .open(
                (self.state.path.is_some() || self.state.focused(AnimSection::Path))
                    .then_some(true),
            )
            .show(ui, |ui| {
                ui.label(
                    RichText::new(self.tr("panel.anim.path_tip"))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                if self.state.path.is_none() {
                    let sel = self.anim_selection_targets();
                    if ui
                        .add_enabled(
                            !sel.is_empty(),
                            egui::Button::new(self.tr("panel.anim.path_pick_object")),
                        )
                        .on_disabled_hover_text(self.tr("panel.anim.path_pick_object_need"))
                        .clicked()
                    {
                        let mut pe = PathEdit::new(sel);
                        pe.picking = false;
                        self.state.path = Some(pe);
                    }
                    return;
                }
                self.anim_path_editor_ui(ui);
            });
    }

    fn anim_path_editor_ui(&mut self, ui: &mut Ui) {
        let scene_nodes = self.doc().anim_scene_nodes();
        let Some(mut pe) = self.state.path.take() else {
            return;
        };
        let tr = |k: &str| self.tr(k).to_owned();
        let sec = tr("panel.anim.seconds");
        let names = crate::anim_ctrl::target_names(
            &scene_nodes,
            &geom::anim::AnimAction {
                id: String::new(),
                name: String::new(),
                targets: pe.targets.clone(),
                frame: geom::anim::RefFrame::World,
                kind: ActionKind::Dwell,
                duration: 1.0,
                start: Default::default(),
                delay: 0.0,
                easing: Easing::Linear,
                disabled: false,
                reversed: false,
            },
        );
        // 1. 選取移動物件（可重新選取覆蓋）。
        ui.horizontal_wrapped(|ui| {
            let sel = self.anim_selection_targets();
            if ui
                .add_enabled(
                    !sel.is_empty(),
                    egui::Button::new(tr("panel.anim.path_pick_object")),
                )
                .on_disabled_hover_text(tr("panel.anim.path_pick_object_need"))
                .clicked()
            {
                pe.targets = sel;
            }
            ui.label(
                RichText::new(self.tr_args("panel.anim.path_targets", &[("names", &names)]))
                    .size(11.0),
            );
        });
        // 2. 選取移動路徑（在畫面上點草圖線段）。
        ui.horizontal_wrapped(|ui| {
            ui.toggle_value(&mut pe.picking, tr("panel.anim.path_pick_path"))
                .on_hover_text(tr("panel.anim.path_pick_tip"));
            if ui
                .add_enabled(
                    !pe.segs.is_empty(),
                    egui::Button::new(tr("panel.anim.path_remove_last")),
                )
                .clicked()
            {
                pe.segs.pop();
            }
            let n = pe
                .segs
                .iter()
                .filter(|s| matches!(s, PathSeg::Entity { .. }))
                .count();
            if n > 0 {
                ui.label(
                    RichText::new(
                        self.tr_args("panel.anim.path_seg_count", &[("n", &n.to_string())]),
                    )
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
                );
            }
        });
        if pe.segs.is_empty() {
            ui.label(
                RichText::new(tr("panel.anim.path_empty"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
        }
        // 路徑草圖本身被選成移動物件會形成循環參照，先擋下並講清楚。
        let self_ref = pe.segs.iter().any(|s| match s {
            PathSeg::Entity { sketch_id, .. } => pe
                .targets
                .iter()
                .any(|t| t.leaf_id() == sketch_id.as_str()),
            PathSeg::Bridge => false,
        });
        if self_ref {
            ui.label(
                RichText::new(tr("panel.anim.path_self_ref"))
                    .size(11.0)
                    .color(BAD),
            );
        }
        // 3. 時長與速度。
        egui::Grid::new("anim_path_opts")
            .num_columns(2)
            .spacing([6.0, 4.0])
            .show(ui, |ui| {
                ui.label(tr("panel.anim.f_duration"));
                if let (Some(new), _) = num_field_value(
                    ui,
                    "anim_path_duration",
                    pe.duration,
                    0.05..=600.0,
                    2,
                    &sec,
                    64.0,
                ) {
                    pe.duration = new;
                }
                ui.end_row();
                ui.label(tr("panel.anim.f_easing"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut pe.easing, Easing::Linear, tr("panel.anim.ease_linear"));
                    ui.radio_value(
                        &mut pe.easing,
                        Easing::EaseInOut,
                        tr("panel.anim.ease_in_out"),
                    );
                });
                ui.end_row();
            });

        let built = if pe.segs.is_empty() || self_ref {
            None
        } else {
            Some(self.anim_path_build(&pe))
        };
        if let Some(b) = &built {
            let (text, ok) = self.anim_path_status(&pe, b);
            ui.label(
                RichText::new(text)
                    .size(11.0)
                    .color(if ok { LIGHT_CAD.muted } else { BAD }),
            );
        }
        // 4. 加入段落（沒有段落時自動建立）。
        let mut done = false;
        ui.horizontal(|ui| {
            let ok = built.as_ref().is_some_and(|b| b.is_ok()) && !pe.targets.is_empty();
            let key = if pe.editing.is_some() {
                "panel.anim.path_apply"
            } else {
                "panel.anim.path_add"
            };
            if ui
                .add_enabled(ok, egui::Button::new(RichText::new(tr(key)).strong()))
                .clicked()
            {
                done = true;
            }
            if ui.button(tr("panel.anim.path_cancel")).clicked() {
                pe.picking = false;
                pe.segs.clear();
                pe.editing = None;
                pe.targets.clear();
            }
        });
        let cancelled = pe.targets.is_empty();
        if done && built.as_ref().is_some_and(|b| b.is_ok()) && self.anim_path_commit(&pe) {
            // 加入後不關閉：保留移動物件、清掉已加入的路徑段，
            // 可馬上再選下一段路徑一直追加到同一段落。
            self.state.collision_stop = false;
            pe.segs.clear();
            pe.picking = false;
            pe.editing = None;
            self.state.path = Some(pe);
            return;
        }
        if !cancelled {
            self.state.path = Some(pe);
        }
    }

    /// 新增或更新沿路徑動作；成功回傳 true（一個復原步驟）。
    // 路徑組裝與驗證在 ops 層，面板只收集選取；
    // 斷開的段自動直線補接，使用者不用先把路徑畫連續。
    pub(crate) fn anim_path_commit(&mut self, pe: &PathEdit) -> bool {
        let planned = match &pe.editing {
            Some((cid, aid)) => match self.doc()
                .anim_clip(cid)
                .and_then(|c| c.find_action(aid))
                .cloned()
            {
                Some(mut a) => self.anim_path_build(pe).and_then(|pm| {
                    a.kind = ActionKind::Path(pm);
                    a.duration = pe.duration;
                    a.easing = pe.easing;
                    ops::replace_action(self.doc(), cid, a)
                }),
                None => Err(automation::ApiError::new(
                    automation::Code::NotFound,
                    "找不到要修改的動作",
                )),
            },
            None => {
                // 還沒有段落：先自動建立一個，再把路徑動作加入（0.33.6）。
                // 出口佇列化後新段落還沒進文件快照：本地副本先插入
                // 新段落再規劃 path_add，驗證與指令形狀同原行為，
                // 兩筆 exec 依序排隊（建段落、加路徑各一筆 Undo）。
                let mut local_doc: Option<doc::Doc> = None;
                let cid = match self.state.clip.clone() {
                    Some(cid) => cid,
                    None => {
                        let name = self.tr("panel.anim.path_clip_name").to_owned();
                        match ops::clip_add(self.doc(), &name, None, None) {
                            Ok(cmd) => {
                                let Command::UpsertAnimClip { clip } = &cmd else {
                                    return false;
                                };
                                let cid = clip.id.clone();
                                let mut d = self.doc().clone();
                                d.anim_clips.push(clip.clone());
                                local_doc = Some(d);
                                self.queue_exec(cmd);
                                self.exits
                                    .push(super::AnimExit::SetClipIfExists(cid.clone()));
                                cid
                            }
                            Err(e) => {
                                self.anim_run(Err(e));
                                return false;
                            }
                        }
                    }
                };
                let base = pe
                    .base
                    .unwrap_or_else(|| self.anim_path_default_base(&pe.targets));
                ops::path_add(
                    local_doc.as_ref().unwrap_or_else(|| self.doc()),
                    ops::PathAdd {
                        clip_id: &cid,
                        build: ops::PathBuild {
                            targets: &pe.targets,
                            segments: pe.bridged_segments(&self.doc().anim_scene()),
                            auto_orient: false,
                            auto_extend: false,
                            join_tol: Some(pe.join_tol),
                            closed_start: Some(pe.closed_start),
                            base_world: base,
                            align_start: pe.align_start,
                            orient: pe.orient(),
                        },
                        name: None,
                        duration: Some(pe.duration),
                        start: None,
                        delay: None,
                        easing: Some(pe.easing),
                        reversed: false,
                    },
                )
            }
        };
        let ok = planned.is_ok();
        self.anim_run(planned);
        ok
    }

    /// 畫面上的路徑：段號、方向箭頭、斷點、直線補段與基準點。
    pub(crate) fn anim_path_overlay_ui(&self, ctx: &Context, stage: egui::Rect) {
        // 編輯中的路徑；沒有編輯時畫選取中的沿路徑動作
        let (segs, targets, base_local, base_world) = if let Some(pe) = &self.state.path {
            (pe.segs.clone(), pe.targets.clone(), None, pe.base)
        } else {
            let Some(a) = self
                .state
                .clip
                .as_ref()
                .and_then(|c| self.doc().anim_clip(c))
                .and_then(|c| c.find_action(self.state.sel.first()?))
            else {
                return;
            };
            let ActionKind::Path(pm) = &a.kind else {
                return;
            };
            (
                pm.segments.clone(),
                a.targets.clone(),
                Some(pm.base_local),
                None,
            )
        };
        if segs.is_empty() || self.state.rec.is_some() {
            return;
        }
        let scene = self.doc().anim_scene();
        let painter = ctx
            .layer_painter(LayerId::new(
                Order::Background,
                Id::unique("anim_path_overlay"),
            ))
            .with_clip_rect(stage);
        let to_screen = |p: [f64; 3]| {
            self.core.camera
                .world_to_screen(v3(p), stage.width(), stage.height())
                .map(|[x, y]| stage.min + egui::vec2(x, y))
        };
        let font = egui::FontId::proportional(12.0);
        let mut prev_end: Option<[f64; 3]> = None;
        let mut pending_bridge: Option<usize> = None;
        for (i, seg) in segs.iter().enumerate() {
            if matches!(seg, PathSeg::Bridge) {
                pending_bridge = Some(i);
                continue;
            }
            let Some(pts) = seg_points(&scene, seg) else {
                continue;
            };
            let (Some(first), Some(last)) = (pts.first().copied(), pts.last().copied()) else {
                continue;
            };
            if let Some(pe) = prev_end {
                let gap = math::dist(first, pe);
                if let (Some(a), Some(b)) = (to_screen(pe), to_screen(first)) {
                    // 斷開處自動以直線補段接上，畫虛線示意
                    if pending_bridge.is_some() || gap > 1e-6 {
                        painter.extend(egui::Shape::dashed_line(
                            &[a, b],
                            Stroke::new(2.0, PATH_COLOR),
                            6.0,
                            4.0,
                        ));
                    }
                }
            }
            pending_bridge = None;
            let screen: Vec<egui::Pos2> = pts.iter().filter_map(|p| to_screen(*p)).collect();
            if screen.len() >= 2 {
                painter.add(egui::Shape::line(
                    screen.clone(),
                    Stroke::new(3.0, PATH_COLOR),
                ));
                // 中點畫箭頭與段號
                let m = screen.len() / 2;
                let (a, b) = if m == 0 {
                    (screen[0], screen[1])
                } else {
                    (screen[m - 1], screen[m])
                };
                let d = (b - a).normalized();
                if d.is_finite() {
                    let n = egui::vec2(-d.y, d.x);
                    let tip = b + d * 4.0;
                    painter.add(egui::Shape::convex_polygon(
                        vec![tip, tip - d * 11.0 + n * 5.0, tip - d * 11.0 - n * 5.0],
                        PATH_COLOR,
                        Stroke::NONE,
                    ));
                    painter.text(
                        b + n * 12.0,
                        egui::Align2::CENTER_CENTER,
                        format!("{}", i + 1),
                        font.clone(),
                        PATH_COLOR,
                    );
                }
            }
            prev_end = Some(last);
        }
        // 起點與基準點
        let start = segs
            .iter()
            .find_map(|s| seg_points(&scene, s).and_then(|p| p.first().copied()));
        if let Some(p) = start.and_then(to_screen) {
            painter.circle_filled(p, 5.0, PATH_COLOR);
        }
        let base = base_world.or_else(|| {
            let w = scene.rest_world(targets.first()?)?;
            base_local.map(|b| math::transform_point(&w, b))
        });
        let base =
            base.or_else(|| (!targets.is_empty()).then(|| self.anim_path_default_base(&targets)));
        if let Some(b) = base.and_then(to_screen) {
            painter.circle_stroke(
                b,
                5.0,
                Stroke::new(2.0, Color32::from_rgb(0xE8, 0x7A, 0x1E)),
            );
            painter.line_segment(
                [b - egui::vec2(7.0, 0.0), b + egui::vec2(7.0, 0.0)],
                Stroke::new(1.0, Color32::from_rgb(0xE8, 0x7A, 0x1E)),
            );
            painter.line_segment(
                [b - egui::vec2(0.0, 7.0), b + egui::vec2(0.0, 7.0)],
                Stroke::new(1.0, Color32::from_rgb(0xE8, 0x7A, 0x1E)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use geom::{PrimKind, SketchEntity, Transform};
    use session::Command;

    fn sketch(app: &mut App, t: Transform, e: SketchEntity) -> String {
        app.exec(Command::AddSketch {
            t,
            host_id: None,
            name: None,
            entities: vec![e],
        });
        app.selection()[0].clone()
    }

    /// 方塊沿水平草圖直線再接垂直草圖的圓弧（另一張草圖、另一個平面）。
    fn scene(app: &mut App) -> (String, String, String, String) {
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        let boxid = app.selection()[0].clone();
        let h = sketch(
            app,
            Transform::default(),
            SketchEntity::Line {
                id: "e_1".into(),
                a: [0.0, 0.0],
                b: [200.0, 0.0],
            },
        );
        let h2 = std::f64::consts::FRAC_1_SQRT_2;
        let v = sketch(
            app,
            Transform {
                q: [h2, 0.0, 0.0, h2],
                ..Transform::default()
            },
            SketchEntity::Arc {
                id: "e_1".into(),
                c: [200.0, 100.0],
                r: 100.0,
                a0: -std::f64::consts::FRAC_PI_2,
                a1: 0.0,
            },
        );
        let cmd = ops::clip_add(app.doc(), "送料", None, None).unwrap();
        app.exec(cmd);
        let clip = app.doc().anim_clips[0].id.clone();
        app.anim.clip = Some(clip.clone());
        *app.selection_mut() = vec![boxid.clone()];
        (boxid, h, v, clip)
    }

    #[test]
    fn path_from_the_panel_crosses_sketches_and_can_be_edited() {
        let mut app = App::new();
        let (boxid, h, v, clip) = scene(&mut app);
        let mut pe = PathEdit::new(app.anim_selection_targets());
        // 弧先點、線後點也行：自動判斷走向前先照點選順序；這裡依路徑順序點
        pe.segs.push(PathSeg::Entity {
            sketch_id: h.clone(),
            entity_id: "e_1".into(),
            reversed: false,
        });
        pe.segs.push(PathSeg::Entity {
            sketch_id: v.clone(),
            entity_id: "e_1".into(),
            reversed: true,
        });
        let scene = app.doc().anim_scene();
        pe.reorient(&scene);
        assert!(
            matches!(
                pe.segs[1],
                PathSeg::Entity {
                    reversed: false,
                    ..
                }
            ),
            "自動改成接續的走向"
        );
        pe.tangent = true;
        pe.forward = [1.0, 0.0, 0.0];
        pe.duration = 3.0;
        assert!(app.anim_path_commit(&pe));
        let c = app.doc().anim_clip(&clip).unwrap().clone();
        assert_eq!(c.actions.len(), 1);
        let ActionKind::Path(pm) = &c.actions[0].kind else {
            panic!("不是沿路徑動作")
        };
        assert!(!pm.align_start, "路徑不需碰到物件，保留偏移");
        // 終點：基準點在弧終點，方塊轉 −90°（繞 Y）
        let (_, poses, diags) = app.doc().anim_pose(&clip, 3.0).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        let m = poses.local[&AnimTarget::node(&boxid)];
        // 前進軸 +X 轉成朝上 +Z（欄優先或列優先都檢查）
        assert!(
            (m[2] - 1.0).abs() < 1e-6 || (m[8] - 1.0).abs() < 1e-6,
            "{m:?}"
        );

        // 斷開：反轉第二段後接不上，自動插入直線補段即可加入
        let mut bad = PathEdit::new(app.anim_selection_targets());
        bad.segs = pm.segments.clone();
        if let PathSeg::Entity { reversed, .. } = &mut bad.segs[1] {
            *reversed = true;
        }
        let built = app.anim_path_build(&bad).unwrap();
        assert!(
            built.segments.iter().any(|s| matches!(s, PathSeg::Bridge)),
            "斷開處自動補直線：{:?}",
            built.segments
        );

        // 修改既有動作：改時長並只留第一段，一個復原步驟
        let aid = c.actions[0].id.clone();
        app.anim_path_edit_existing(&clip, &aid);
        let mut pe = app.anim.path.take().unwrap();
        assert_eq!(pe.segs.len(), 2);
        pe.segs.truncate(1);
        pe.duration = 1.5;
        assert!(app.anim_path_commit(&pe));
        let a = app.doc().anim_clip(&clip).unwrap().actions[0].clone();
        assert_eq!(a.duration, 1.5);
        assert!(matches!(&a.kind, ActionKind::Path(p) if p.segments.len() == 1));
        app.exec(Command::Undo);
        assert_eq!(app.doc().anim_clip(&clip).unwrap(), &c);
    }

    #[test]
    fn path_panel_and_overlay_draw() {
        let mut app = App::new();
        let (_, h, _, _) = scene(&mut app);
        let mut pe = PathEdit::new(app.anim_selection_targets());
        pe.segs.push(PathSeg::Entity {
            sketch_id: h,
            entity_id: "e_1".into(),
            reversed: false,
        });
        pe.segs.push(PathSeg::Bridge);
        app.anim.path = Some(pe);
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.anim_path_ui(ui);
            app.anim_path_overlay_ui(
                ui.ctx(),
                egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0)),
            );
        });
        out.textures_delta.clear();
        assert!(app.anim.path.is_some(), "沒按加入就保留編輯狀態");
        assert!(app.anim_path_picking());
    }
}
