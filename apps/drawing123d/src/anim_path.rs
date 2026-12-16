//! 動畫分頁的「沿路徑移動」（0.32.0 M1c）：在畫面上點草圖線段組成路徑，
//! 可跨多張草圖、不同平面，段落清單可調順序、走向、插入直線補段，
//! 畫面上標出段號、方向與基準點。新增與修改都經 `automation::ops::anim`
//! 規劃成一筆指令（CLI 的 `anim_path_add` 用同一套檢查），每次確認一個復原步驟。

use crate::App;
use automation::ops::anim as ops;
use eframe::egui::{self, Color32, Context, Id, LayerId, Order, RichText, Stroke, Ui};
use geom::anim::path::{auto_extend, orient_segments, resolve_path, reverse_segments};
use geom::anim::{
    ActionKind, AnimScene, AnimTarget, DiagCode, Easing, PathMotion, PathOrient, PathSeg, math,
};
use glam::Vec3;
use ui_kit::LIGHT_CAD;
use viewport::subpick::{SketchPickKind, pick_sketch};

const PATH_COLOR: Color32 = Color32::from_rgb(0x0E, 0x7C, 0x86);
const BAD: Color32 = Color32::from_rgb(0xC0, 0x26, 0x26);
const AXES: [(&str, [f64; 3]); 6] = [
    ("+X", [1.0, 0.0, 0.0]),
    ("−X", [-1.0, 0.0, 0.0]),
    ("+Y", [0.0, 1.0, 0.0]),
    ("−Y", [0.0, -1.0, 0.0]),
    ("+Z", [0.0, 0.0, 1.0]),
    ("−Z", [0.0, 0.0, -1.0]),
];

/// 沿路徑移動的編輯狀態（新增或修改一個動作）。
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
            align_start: true,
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

impl App {
    pub(crate) fn anim_path_picking(&self) -> bool {
        self.anim.path.as_ref().is_some_and(|p| p.picking) && self.anim.rec.is_none()
    }

    /// 點選草圖線段加入路徑；點到空白或面時提示。
    pub(crate) fn anim_path_pick(&mut self, orig: Vec3, dir: Vec3, height: f32) {
        let sketches = self.collect_sketch_pick_targets();
        let hit = pick_sketch(
            orig,
            dir,
            |p| self.camera.world_per_px(p, height),
            &sketches,
        );
        let Some(hit) = hit else {
            self.set_err(self.tr("panel.anim.path_pick_miss").to_owned());
            return;
        };
        let SketchPickKind::Entity(entity_id) = hit.kind else {
            self.set_err(self.tr("panel.anim.path_pick_miss").to_owned());
            return;
        };
        let scene = self.session.doc.anim_scene();
        let Some(pe) = self.anim.path.as_mut() else {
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
            self.set_err(self.tr("panel.anim.path_pick_dup").to_owned());
            return;
        }
        pe.segs.push(seg);
        pe.reorient(&scene);
        let n = pe.segs.len().to_string();
        self.set_ok(self.tr_args("panel.anim.path_picked", &[("n", &n)]));
    }

    /// 目標的包圍盒中心（用目前已算好的網格；沒有網格時用物件原點）。
    fn anim_path_default_base(&self, targets: &[AnimTarget]) -> [f64; 3] {
        ops::default_base(&self.session.doc, targets, |f| {
            let dm = self.meshes.get(&geom::geom_key(&f.geom))?;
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

    fn anim_path_build(&self, pe: &PathEdit) -> Result<PathMotion, automation::ApiError> {
        let base = pe
            .base
            .unwrap_or_else(|| self.anim_path_default_base(&pe.targets));
        ops::build_path(
            &self.session.doc,
            ops::PathBuild {
                targets: &pe.targets,
                segments: pe.segs.clone(),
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
        let Some(a) = self
            .session
            .doc
            .anim_clip(clip_id)
            .and_then(|c| c.find_action(action_id))
            .cloned()
        else {
            return;
        };
        let ActionKind::Path(pm) = &a.kind else {
            return;
        };
        let scene = self.session.doc.anim_scene_nodes();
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
        self.anim.path = Some(pe);
    }

    /// 診斷改成介面文字（中文直接用指令的錯誤訊息）。
    fn anim_path_status(
        &self,
        pe: &PathEdit,
        built: &Result<PathMotion, automation::ApiError>,
    ) -> (String, bool) {
        match built {
            Ok(pm) => {
                let scene = self.session.doc.anim_scene();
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
                let scene = self.session.doc.anim_scene();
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

    /// 動畫分頁的「沿路徑移動」區塊。
    pub(crate) fn anim_path_ui(&mut self, ui: &mut Ui) {
        let clip = self.anim.clip.clone();
        let title = self.tr("panel.anim.path_title").to_owned();
        egui::CollapsingHeader::new(title)
            .id_salt("anim_path_tools")
            .open(self.anim.path.is_some().then_some(true))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(self.tr("panel.anim.path_tip"))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                if self.anim.path.is_none() {
                    let sel = self.anim_selection_targets();
                    ui.horizontal_wrapped(|ui| {
                        let can = clip.is_some() && !sel.is_empty();
                        if ui
                            .add_enabled(can, egui::Button::new(self.tr("panel.anim.path_new")))
                            .on_disabled_hover_text(self.tr("panel.anim.path_new_need"))
                            .clicked()
                        {
                            self.anim.path = Some(PathEdit::new(sel.clone()));
                        }
                        // 選到的是沿路徑動作：可以修改路徑
                        let existing = clip.as_ref().and_then(|cid| {
                            let aid = self.anim.sel.first()?;
                            let c = self.session.doc.anim_clip(cid)?;
                            matches!(c.find_action(aid)?.kind, ActionKind::Path(_))
                                .then(|| (cid.clone(), aid.clone()))
                        });
                        if let Some((cid, aid)) = existing
                            && ui.button(self.tr("panel.anim.path_edit")).clicked()
                        {
                            self.anim_path_edit_existing(&cid, &aid);
                        }
                    });
                    return;
                }
                self.anim_path_editor_ui(ui);
            });
    }

    fn anim_path_editor_ui(&mut self, ui: &mut Ui) {
        let scene_full = self.session.doc.anim_scene();
        let scene_nodes = self.session.doc.anim_scene_nodes();
        let Some(mut pe) = self.anim.path.take() else {
            return;
        };
        let tr = |k: &str| self.i18n.t(k).to_owned();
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
        ui.label(
            RichText::new(self.tr_args("panel.anim.path_targets", &[("names", &names)])).size(11.0),
        );
        ui.horizontal_wrapped(|ui| {
            ui.toggle_value(&mut pe.picking, tr("panel.anim.path_pick"))
                .on_hover_text(tr("panel.anim.path_pick_tip"));
            if ui
                .button(tr("panel.anim.path_bridge"))
                .on_hover_text(tr("panel.anim.path_bridge_tip"))
                .clicked()
            {
                pe.segs.push(PathSeg::Bridge);
            }
            if ui
                .add_enabled(
                    !pe.segs.is_empty(),
                    egui::Button::new(tr("panel.anim.path_extend")),
                )
                .on_hover_text(tr("panel.anim.path_extend_tip"))
                .clicked()
            {
                auto_extend(&mut pe.segs, &scene_full, pe.join_tol);
                pe.reorient(&scene_full);
            }
            if ui
                .add_enabled(
                    pe.segs.len() > 1,
                    egui::Button::new(tr("panel.anim.path_reverse_all")),
                )
                .clicked()
            {
                pe.segs = reverse_segments(&pe.segs);
            }
        });
        // 段落清單
        let mut action: Option<(usize, i8)> = None; // -1 上移、1 下移、0 反轉、2 刪除
        for (i, seg) in pe.segs.iter().enumerate() {
            ui.horizontal(|ui| {
                let label = match seg {
                    PathSeg::Entity {
                        sketch_id,
                        entity_id,
                        reversed,
                    } => {
                        let name = self
                            .session
                            .doc
                            .find(sketch_id)
                            .map(|n| n.name().to_owned())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| sketch_id.clone());
                        let ok = seg_points(&scene_full, seg).is_some();
                        let text = format!(
                            "{}. {name} · {entity_id} {}",
                            i + 1,
                            if *reversed { "←" } else { "→" }
                        );
                        if ok {
                            RichText::new(text)
                        } else {
                            RichText::new(text).color(BAD)
                        }
                    }
                    PathSeg::Bridge => {
                        RichText::new(format!("{}. {}", i + 1, tr("panel.anim.path_bridge_row")))
                    }
                };
                ui.label(label.size(11.5));
                if ui.small_button("↑").clicked() && i > 0 {
                    action = Some((i, -1));
                }
                if ui.small_button("↓").clicked() && i + 1 < pe.segs.len() {
                    action = Some((i, 1));
                }
                if matches!(seg, PathSeg::Entity { .. })
                    && ui
                        .small_button("⇄")
                        .on_hover_text(tr("panel.anim.path_flip"))
                        .clicked()
                {
                    action = Some((i, 0));
                }
                if ui.small_button("✕").clicked() {
                    action = Some((i, 2));
                }
            });
        }
        if pe.segs.is_empty() {
            ui.label(
                RichText::new(tr("panel.anim.path_empty"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
        }
        match action {
            Some((i, -1)) => pe.segs.swap(i, i - 1),
            Some((i, 1)) => pe.segs.swap(i, i + 1),
            Some((i, 0)) => {
                if let PathSeg::Entity { reversed, .. } = &mut pe.segs[i] {
                    *reversed = !*reversed;
                }
                pe.auto_orient = false;
            }
            Some((i, _)) => {
                pe.segs.remove(i);
            }
            None => {}
        }

        // 選項
        let default_base = self.anim_path_default_base(&pe.targets);
        egui::Grid::new("anim_path_opts")
            .num_columns(2)
            .spacing([6.0, 4.0])
            .show(ui, |ui| {
                ui.label(tr("panel.anim.path_start"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut pe.align_start, true, tr("panel.anim.path_align"))
                        .on_hover_text(tr("panel.anim.path_align_tip"));
                    ui.radio_value(&mut pe.align_start, false, tr("panel.anim.path_keep"))
                        .on_hover_text(tr("panel.anim.path_keep_tip"));
                });
                ui.end_row();

                ui.label(tr("panel.anim.path_base"));
                ui.vertical(|ui| {
                    let mut custom = pe.base.is_some();
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut custom, false, tr("panel.anim.path_base_bbox"));
                        ui.radio_value(&mut custom, true, tr("panel.anim.path_base_custom"));
                    });
                    if custom && pe.base.is_none() {
                        pe.base = Some(default_base);
                    } else if !custom {
                        pe.base = None;
                    }
                    if let Some(b) = pe.base.as_mut() {
                        ui.horizontal(|ui| {
                            for c in b.iter_mut() {
                                ui.add(
                                    egui::DragValue::new(c)
                                        .speed(1.0)
                                        .max_decimals(3)
                                        .suffix(" mm"),
                                );
                            }
                        });
                    }
                });
                ui.end_row();

                ui.label(tr("panel.anim.path_orient"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut pe.tangent, false, tr("panel.anim.path_fixed"));
                    ui.radio_value(&mut pe.tangent, true, tr("panel.anim.path_tangent"))
                        .on_hover_text(tr("panel.anim.path_tangent_tip"));
                });
                ui.end_row();
                if pe.tangent {
                    for (label, v) in [
                        ("panel.anim.path_forward", &mut pe.forward),
                        ("panel.anim.path_up", &mut pe.up),
                    ] {
                        ui.label(tr(label));
                        ui.horizontal(|ui| {
                            for (name, a) in AXES {
                                if ui.selectable_label(*v == a, name).clicked() {
                                    *v = a;
                                }
                            }
                        });
                        ui.end_row();
                    }
                }

                ui.label(tr("panel.anim.path_tol"));
                ui.add(
                    egui::DragValue::new(&mut pe.join_tol)
                        .range(0.0..=10.0)
                        .speed(0.01)
                        .max_decimals(3)
                        .suffix(" mm"),
                )
                .on_hover_text(tr("panel.anim.path_tol_tip"));
                ui.end_row();

                ui.label(tr("panel.anim.path_closed_start"));
                ui.add(egui::Slider::new(&mut pe.closed_start, 0.0..=0.999).fixed_decimals(3))
                    .on_hover_text(tr("panel.anim.path_closed_start_tip"));
                ui.end_row();

                ui.label(tr("panel.anim.f_duration"));
                ui.add(
                    egui::DragValue::new(&mut pe.duration)
                        .range(0.05..=600.0)
                        .speed(0.05)
                        .fixed_decimals(2)
                        .suffix(format!(" {sec}")),
                );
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

        let built = if pe.segs.is_empty() {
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
        let mut done = false;
        ui.horizontal(|ui| {
            let ok = built.as_ref().is_some_and(|b| b.is_ok());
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
            return; // 完成：關閉編輯
        }
        if !cancelled {
            self.anim.path = Some(pe);
        }
    }

    /// 新增或更新沿路徑動作；成功回傳 true（一個復原步驟）。
    pub(crate) fn anim_path_commit(&mut self, pe: &PathEdit) -> bool {
        let planned = match &pe.editing {
            Some((cid, aid)) => match self
                .session
                .doc
                .anim_clip(cid)
                .and_then(|c| c.find_action(aid))
                .cloned()
            {
                Some(mut a) => self.anim_path_build(pe).and_then(|pm| {
                    a.kind = ActionKind::Path(pm);
                    a.duration = pe.duration;
                    a.easing = pe.easing;
                    ops::replace_action(&self.session.doc, cid, a)
                }),
                None => Err(automation::ApiError::new(
                    automation::Code::NotFound,
                    "找不到要修改的動作",
                )),
            },
            None => {
                let cid = self.anim.clip.clone().unwrap_or_default();
                let base = pe
                    .base
                    .unwrap_or_else(|| self.anim_path_default_base(&pe.targets));
                ops::path_add(
                    &self.session.doc,
                    ops::PathAdd {
                        clip_id: &cid,
                        build: ops::PathBuild {
                            targets: &pe.targets,
                            segments: pe.segs.clone(),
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
        let (segs, targets, base_local, base_world) = if let Some(pe) = &self.anim.path {
            (pe.segs.clone(), pe.targets.clone(), None, pe.base)
        } else {
            let Some(a) = self
                .anim
                .clip
                .as_ref()
                .and_then(|c| self.session.doc.anim_clip(c))
                .and_then(|c| c.find_action(self.anim.sel.first()?))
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
        if segs.is_empty() || self.anim.rec.is_some() {
            return;
        }
        let scene = self.session.doc.anim_scene();
        let painter = ctx
            .layer_painter(LayerId::new(
                Order::Background,
                Id::unique("anim_path_overlay"),
            ))
            .with_clip_rect(stage);
        let to_screen = |p: [f64; 3]| {
            self.camera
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
                    if pending_bridge.is_some() {
                        painter.extend(egui::Shape::dashed_line(
                            &[a, b],
                            Stroke::new(2.0, PATH_COLOR),
                            6.0,
                            4.0,
                        ));
                    } else if gap > 1e-6 {
                        painter.circle_stroke(a, 6.0, Stroke::new(2.0, BAD));
                        painter.circle_stroke(b, 6.0, Stroke::new(2.0, BAD));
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
    use geom::{PrimKind, SketchEntity, Transform};
    use session::Command;

    fn sketch(app: &mut App, t: Transform, e: SketchEntity) -> String {
        app.exec(Command::AddSketch {
            t,
            host_id: None,
            name: None,
            entities: vec![e],
        });
        app.session.selection[0].clone()
    }

    /// 方塊沿水平草圖直線再接垂直草圖的圓弧（另一張草圖、另一個平面）。
    fn scene(app: &mut App) -> (String, String, String, String) {
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        let boxid = app.session.selection[0].clone();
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
        let cmd = ops::clip_add(&app.session.doc, "送料", None, None).unwrap();
        app.exec(cmd);
        let clip = app.session.doc.anim_clips[0].id.clone();
        app.anim.clip = Some(clip.clone());
        app.session.selection = vec![boxid.clone()];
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
        let scene = app.session.doc.anim_scene();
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
        let c = app.session.doc.anim_clip(&clip).unwrap().clone();
        assert_eq!(c.actions.len(), 1);
        let ActionKind::Path(pm) = &c.actions[0].kind else {
            panic!("不是沿路徑動作")
        };
        assert!(pm.align_start);
        // 終點：基準點在弧終點，方塊轉 −90°（繞 Y）
        let (_, poses, diags) = app.session.doc.anim_pose(&clip, 3.0).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        let m = poses.local[&AnimTarget::node(&boxid)];
        // 前進軸 +X 轉成朝上 +Z（欄優先或列優先都檢查）
        assert!(
            (m[2] - 1.0).abs() < 1e-6 || (m[8] - 1.0).abs() < 1e-6,
            "{m:?}"
        );

        // 斷開：反轉第二段後接不上，不能加入
        let mut bad = PathEdit::new(app.anim_selection_targets());
        bad.segs = pm.segments.clone();
        if let PathSeg::Entity { reversed, .. } = &mut bad.segs[1] {
            *reversed = true;
        }
        let err = app.anim_path_build(&bad).unwrap_err();
        assert!(err.message.contains("第 1 段與第 2 段"), "{}", err.message);
        assert!(!app.anim_path_commit(&bad));
        assert_eq!(app.session.doc.anim_clip(&clip).unwrap().actions.len(), 1);
        // 插入直線補段就能用
        bad.segs.insert(1, PathSeg::Bridge);
        assert!(app.anim_path_build(&bad).is_ok());

        // 修改既有動作：改時長並只留第一段，一個復原步驟
        let aid = c.actions[0].id.clone();
        app.anim_path_edit_existing(&clip, &aid);
        let mut pe = app.anim.path.take().unwrap();
        assert_eq!(pe.segs.len(), 2);
        pe.segs.truncate(1);
        pe.duration = 1.5;
        assert!(app.anim_path_commit(&pe));
        let a = app.session.doc.anim_clip(&clip).unwrap().actions[0].clone();
        assert_eq!(a.duration, 1.5);
        assert!(matches!(&a.kind, ActionKind::Path(p) if p.segments.len() == 1));
        app.exec(Command::Undo);
        assert_eq!(app.session.doc.anim_clip(&clip).unwrap(), &c);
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
