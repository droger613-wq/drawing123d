//! 爆炸圖方向箭頭、爆炸轉動畫與更新起始姿態（動畫工具區）。
//! 箭頭可在舞台上點選後用三軸環或 XYZ 欄位改方向。

use super::{WARN, rotate_around_axis, seg_dist};
use crate::App;
use automation::ops::anim as ops;
use eframe::egui::{self, Color32, RichText, Ui};
use geom::anim::ActionKind;
use session::Command;
use ui_kit::{LIGHT_CAD, num_field_value};

impl App {
    /// 爆炸方向箭頭開關與清單（0.33.5）：顯示每件的移動方向，點選後可在
    /// 畫面上點原點用三軸環改方向，或在這裡用 XYZ 欄位改。
    fn explode_arrows_ui(&mut self, ui: &mut Ui) {
        let label = self.tr("panel.anim.explode_arrows").to_owned();
        ui.checkbox(&mut self.anim.explode_arrows, label);
        if !self.anim.explode_arrows {
            return;
        }
        ui.label(
            RichText::new(self.tr("panel.anim.explode_arrows_hint"))
                .size(11.0)
                .color(LIGHT_CAD.muted),
        );
        let arrows = self.session.doc.explode_arrows();
        if arrows.is_empty() {
            ui.label(
                RichText::new(self.tr("panel.anim.explode_none"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
            return;
        }
        for (aid, id, name, _pos, dir, _dist, is_override) in &arrows {
            let selected = self.anim.explode_arrow_sel.as_ref() == Some(&(aid.clone(), id.clone()));
            let text = format!(
                "{}  ({:.2}, {:.2}, {:.2}){}",
                name,
                dir[0],
                dir[1],
                dir[2],
                if *is_override { " *" } else { "" }
            );
            if ui.selectable_label(selected, text).clicked() {
                self.anim.explode_arrow_sel = Some((aid.clone(), id.clone()));
            }
        }
        // 選取箭頭的 XYZ 方向欄位（套用才寫入，恢復預設清除覆寫）。
        let Some((aid, id)) = self.anim.explode_arrow_sel.clone() else {
            return;
        };
        let Some((_, _, _, _, dir, dist, _)) = arrows
            .iter()
            .find(|(a, i, ..)| *a == aid && *i == id)
            .cloned()
        else {
            return;
        };
        let mut edit = dir;
        ui.horizontal(|ui| {
            ui.label(self.tr("panel.assembly.explode_dir"));
            for (axis, v) in edit.iter_mut().enumerate() {
                if let (Some(new), _) = num_field_value(
                    ui,
                    ("explode_dir", aid.as_deref(), id.as_str(), axis),
                    *v,
                    -1.0..=1.0,
                    2,
                    "",
                    52.0,
                ) {
                    *v = new;
                }
            }
        });
        ui.horizontal(|ui| {
            let apply = self.tr("panel.assembly.explode_apply").to_owned();
            if ui.small_button(apply).clicked() {
                self.exec(Command::SetExplodeOverride {
                    assembly_id: aid.clone(),
                    instance_id: id.clone(),
                    dir: Some(edit),
                    dist: Some(dist),
                });
            }
            let restore = self.tr("panel.assembly.explode_default").to_owned();
            if ui.small_button(restore).clicked() {
                self.exec(Command::SetExplodeOverride {
                    assembly_id: aid.clone(),
                    instance_id: id.clone(),
                    dir: None,
                    dist: None,
                });
            }
        });
    }

    /// 爆炸方向箭頭 overlay（0.33.6 改善）：點箭頭選取該件，箭頭根部立刻
    /// 出現三軸旋轉圖示——紅 X／綠 Y／藍 Z 是照真實 3D 平面投影的環（不是
    /// 同心圓），環上標軸名，滑鼠靠近哪個環就加粗哪個；拖環繞該軸旋轉，
    /// 箭頭即時跟著轉，放開寫入（單筆 Undo）。
    // 箭頭是舞台上的直接操作入口：點選後三軸環或 XYZ 欄位改方向，
    // 與面板欄位同源，避免兩邊數值不一致。
    pub(crate) fn explode_arrows_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if !self.anim.explode_arrows {
            return;
        }
        let percent = self.explode_percent();
        let arrows = self.session.doc.explode_arrows();
        if arrows.is_empty() {
            return;
        }
        let painter = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("explode_arrows_overlay"),
            ))
            .with_clip_rect(stage);
        let to_screen = |app: &Self, p: [f64; 3]| -> Option<egui::Pos2> {
            app.camera
                .world_to_screen(
                    glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32),
                    stage.width(),
                    stage.height(),
                )
                .map(|[x, y]| stage.min + egui::vec2(x, y))
        };
        let pointer = ctx.input(|i| i.pointer.clone());
        // 拖曳中的方向草稿：選取箭頭即時以草稿方向顯示。
        let draft_dir = self.anim.explode_ring_drag.map(|(_, _, d)| d);
        struct Drawn {
            aid: Option<String>,
            id: String,
            name: String,
            root: [f64; 3],
            dir: [f64; 3],
            dist: f64,
            len: f64,
            a: egui::Pos2,
            b: egui::Pos2,
            selected: bool,
        }
        let mut drawn: Vec<Drawn> = Vec::new();
        for (aid, id, name, pos, dir, dist, _) in &arrows {
            let selected =
                self.anim.explode_arrow_sel.as_ref() == Some(&(aid.clone(), id.clone()));
            let dir = if selected {
                draft_dir.unwrap_or(*dir)
            } else {
                *dir
            };
            let root = [
                pos[0] + dir[0] * dist * percent / 100.0,
                pos[1] + dir[1] * dist * percent / 100.0,
                pos[2] + dir[2] * dist * percent / 100.0,
            ];
            let len = (dist * 0.6).clamp(15.0, 120.0);
            let tip = [
                root[0] + dir[0] * len,
                root[1] + dir[1] * len,
                root[2] + dir[2] * len,
            ];
            let (Some(a), Some(b)) = (to_screen(self, root), to_screen(self, tip)) else {
                continue;
            };
            drawn.push(Drawn {
                aid: aid.clone(),
                id: id.clone(),
                name: name.clone(),
                root,
                dir,
                dist: *dist,
                len,
                a,
                b,
                selected,
            });
        }
        // 選取件的三軸環（真實平面投影）先算好，拖曳判定優先於點選箭頭。
        let axes = [
            (0usize, Color32::from_rgb(0xD9, 0x3A, 0x2B), "X"),
            (1usize, Color32::from_rgb(0x1E, 0x9E, 0x4A), "Y"),
            (2usize, Color32::from_rgb(0x2B, 0x6C, 0xD9), "Z"),
        ];
        let sel = drawn.iter().find(|d| d.selected);
        let mut rings: Vec<(usize, Color32, &'static str, Vec<egui::Pos2>, egui::Pos2)> =
            Vec::new();
        if let Some(sel) = sel {
            let radius = (sel.len * 0.45).clamp(12.0, 90.0);
            for (axis, color, label) in axes {
                let (u, v) = match axis {
                    0 => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
                    1 => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                    _ => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                };
                let mut pts = Vec::new();
                for i in 0..=48 {
                    let t = i as f64 / 48.0 * std::f64::consts::TAU;
                    let p = [
                        sel.root[0] + radius * (t.cos() * u[0] + t.sin() * v[0]),
                        sel.root[1] + radius * (t.cos() * u[1] + t.sin() * v[1]),
                        sel.root[2] + radius * (t.cos() * u[2] + t.sin() * v[2]),
                    ];
                    if let Some(sp) = to_screen(self, p) {
                        pts.push(sp);
                    }
                }
                let mut axis_vec = [0.0; 3];
                axis_vec[axis] = 1.0;
                let tip3 = [
                    sel.root[0] + axis_vec[0] * radius * 1.25,
                    sel.root[1] + axis_vec[1] * radius * 1.25,
                    sel.root[2] + axis_vec[2] * radius * 1.25,
                ];
                let tip = to_screen(self, tip3).unwrap_or(sel.a);
                if pts.len() >= 8 {
                    rings.push((axis, color, label, pts, tip));
                }
            }
        }
        // 滑鼠最接近的環（按下或懸停時加粗提示）。
        let hover_axis = pointer.interact_pos().and_then(|p| {
            rings
                .iter()
                .map(|(axis, _, _, pts, _)| {
                    let d = pts
                        .windows(2)
                        .map(|w| seg_dist(p, w[0], w[1]))
                        .fold(f32::INFINITY, f32::min);
                    (*axis, d)
                })
                .filter(|(_, d)| *d <= 10.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(axis, _)| axis)
        });
        let dragging_axis = self.anim.explode_ring_drag.map(|(a, _, _)| a);
        // 畫箭頭與根部原點。
        for d in &drawn {
            let color = if d.selected {
                Color32::from_rgb(0xD9, 0x3A, 0x2B)
            } else {
                Color32::from_rgb(0xE8, 0x8B, 0x0C)
            };
            painter.arrow(
                d.a,
                d.b - d.a,
                egui::Stroke::new(if d.selected { 3.5 } else { 2.5 }, color),
            );
            painter.circle_filled(d.a, if d.selected { 7.0 } else { 5.0 }, color);
            painter.circle_stroke(
                d.a,
                if d.selected { 7.0 } else { 5.0 },
                egui::Stroke::new(1.5, Color32::WHITE),
            );
            painter.text(
                d.b + egui::vec2(6.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                &d.name,
                egui::FontId::proportional(11.5),
                color,
            );
        }
        // 畫三軸環、軸線與軸名，根部下方加一行操作提示。
        if let Some(sel) = sel {
            for (axis, color, label, pts, tip) in &rings {
                let active = dragging_axis == Some(*axis) || hover_axis == Some(*axis);
                let width = if active { 4.0 } else { 2.0 };
                for w in pts.windows(2) {
                    painter.line_segment([w[0], w[1]], egui::Stroke::new(width, *color));
                }
                painter.arrow(sel.a, *tip - sel.a, egui::Stroke::new(width, *color));
                painter.circle_filled(*tip, 9.0, *color);
                painter.text(
                    *tip,
                    egui::Align2::CENTER_CENTER,
                    *label,
                    egui::FontId::proportional(11.0),
                    Color32::WHITE,
                );
            }
            let hint = self.tr("panel.anim.explode_ring_hint").to_owned();
            let at = sel.a + egui::vec2(0.0, 14.0);
            let galley = painter.layout_no_wrap(
                hint,
                egui::FontId::proportional(11.5),
                Color32::from_gray(0x33),
            );
            let rect = egui::Rect::from_min_size(
                at - egui::vec2(galley.size().x / 2.0 + 6.0, 2.0),
                galley.size() + egui::vec2(12.0, 4.0),
            );
            painter.rect_filled(rect, 4.0, Color32::from_rgba_unmultiplied(255, 255, 255, 220));
            painter.galley(at - egui::vec2(galley.size().x / 2.0, 0.0), galley, Color32::BLACK);
        }
        // 拖環：按下最接近的環開始，角度差繞該軸旋轉（依軸朝向鏡頭與否修正正負）。
        if let Some(sel) = sel
            && pointer.primary_pressed()
            && let Some(axis) = hover_axis
            && let Some(p) = pointer.interact_pos()
        {
            let ang = (p.y - sel.a.y).atan2(p.x - sel.a.x);
            self.anim.explode_ring_drag = Some((axis, ang, sel.dir));
            ctx.request_repaint();
            return;
        }
        if let Some((axis, last_ang, draft)) = self.anim.explode_ring_drag {
            let Some(sel) = sel else {
                self.anim.explode_ring_drag = None;
                return;
            };
            if pointer.primary_down()
                && let Some(p) = pointer.interact_pos()
            {
                let ang = (p.y - sel.a.y).atan2(p.x - sel.a.x);
                let mut delta = (ang - last_ang) as f64;
                while delta > std::f64::consts::PI {
                    delta -= std::f64::consts::TAU;
                }
                while delta < -std::f64::consts::PI {
                    delta += std::f64::consts::TAU;
                }
                let cam = self.camera.pos;
                let to_cam = [
                    cam.x as f64 - sel.root[0],
                    cam.y as f64 - sel.root[1],
                    cam.z as f64 - sel.root[2],
                ];
                let sign = if to_cam[axis] > 0.0 { -1.0 } else { 1.0 };
                let rotated = rotate_around_axis(draft, axis, sign * delta);
                self.anim.explode_ring_drag = Some((axis, ang, rotated));
                ctx.request_repaint();
            } else {
                self.anim.explode_ring_drag = None;
                let orig = arrows
                    .iter()
                    .find(|(a, i, ..)| *a == sel.aid && *i == sel.id)
                    .map(|(_, _, _, _, d, _, _)| *d);
                if orig.is_some_and(|d| d != draft) {
                    let (aid, id, dist) = (sel.aid.clone(), sel.id.clone(), sel.dist);
                    self.exec(Command::SetExplodeOverride {
                        assembly_id: aid,
                        instance_id: id,
                        dir: Some(draft),
                        dist: Some(dist),
                    });
                }
            }
            return;
        }
        // 點箭頭或根部選取該件（三軸環隨即出現在根部）。
        if pointer.primary_clicked()
            && let Some(p) = pointer.interact_pos()
            && let Some(d) = drawn
                .iter()
                .find(|d| p.distance(d.a) <= 12.0 || seg_dist(p, d.a, d.b) <= 6.0)
        {
            self.anim.explode_arrow_sel = Some((d.aid.clone(), d.id.clone()));
            ctx.request_repaint();
        }
    }

    /// 爆炸圖轉動畫、更新動畫起始姿態。
    // 工具區只放跨段落的操作（爆炸轉動畫、更新起始姿態），
    // 單段落編輯留在 panel/timeline。
    pub(crate) fn anim_tools_ui(&mut self, ui: &mut Ui) {
        let (mut pct, mut dur) = self.anim.explode.unwrap_or((100.0, 1.0));
        let clip = self.anim_clip();
        // 選到的是爆炸產生的動作：可依新設定重新產生，先顯示會變的件數
        let regen = clip.as_ref().and_then(|c| {
            let id = self.anim.sel.first()?;
            let a = c.find_action(id)?;
            match &a.kind {
                ActionKind::Pose {
                    explode_percent: Some(_),
                    items,
                } => Some((c.id.clone(), a.id.clone(), items.clone())),
                _ => None,
            }
        });
        let sec = self.tr("panel.anim.seconds").to_owned();
        let title = self.tr("panel.anim.explode_title").to_owned();
        #[derive(PartialEq)]
        enum Act {
            New,
            Append,
            Regen,
        }
        let mut act = None;
        egui::CollapsingHeader::new(title)
            .id_salt("anim_explode_tools")
            .show(ui, |ui| {
                // 爆炸圖面板（0.33.5 起移到這裡，原在物件樹頂部）。
                self.explode_controls_ui(ui);
                ui.separator();
                self.explode_arrows_ui(ui);
                ui.separator();
                ui.label(
                    RichText::new(self.tr("panel.anim.explode_tip"))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                ui.horizontal(|ui| {
                    if let (Some(new), _) =
                        num_field_value(ui, "explode_pct", pct, 1.0..=300.0, 0, "%", 56.0)
                    {
                        pct = new;
                    }
                    if let (Some(new), _) =
                        num_field_value(ui, "explode_dur", dur, 0.05..=600.0, 2, &sec, 64.0)
                    {
                        dur = new;
                    }
                });
                let now = self.session.doc.explode_anim_offsets(pct);
                let movers = now
                    .iter()
                    .filter(|(_, v)| v.iter().any(|c| c.abs() > 1e-9))
                    .count();
                if movers == 0 {
                    ui.label(
                        RichText::new(self.tr("panel.anim.explode_none"))
                            .size(11.0)
                            .color(LIGHT_CAD.muted),
                    );
                    return;
                }
                ui.label(
                    RichText::new(self.tr_args(
                        "panel.anim.explode_count",
                        &[("count", &movers.to_string())],
                    ))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
                );
                ui.horizontal_wrapped(|ui| {
                    // 「加入段落」：加到目前段落最後（例如撞到之後爆炸）；
                    // 還沒有段落時直接產生新段落。
                    if ui
                        .button(RichText::new(self.tr("panel.anim.explode_append")).strong())
                        .on_hover_text(self.tr("panel.anim.explode_append_tip"))
                        .clicked()
                    {
                        act = Some(if clip.is_some() {
                            Act::Append
                        } else {
                            Act::New
                        });
                    }
                    if clip.is_some() && ui.button(self.tr("panel.anim.explode_new")).clicked() {
                        act = Some(Act::New);
                    }
                });
                if let Some((_, _, items)) = &regen {
                    let changed = now
                        .iter()
                        .filter(|(t, v)| {
                            let old = items
                                .iter()
                                .find(|i| &i.target == t)
                                .map(|i| i.motion.translate)
                                .unwrap_or([0.0; 3]);
                            (0..3).any(|k| (old[k] - v[k]).abs() > 1e-6)
                        })
                        .count()
                        + items
                            .iter()
                            .filter(|i| !now.iter().any(|(t, _)| *t == i.target))
                            .count();
                    ui.label(
                        RichText::new(self.tr_args(
                            "panel.anim.explode_regen_preview",
                            &[("count", &changed.to_string())],
                        ))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                    );
                    if ui
                        .add_enabled(
                            changed > 0,
                            egui::Button::new(self.tr("panel.anim.explode_regen")),
                        )
                        .clicked()
                    {
                        act = Some(Act::Regen);
                    }
                }
            });
        self.anim.explode = Some((pct, dur));
        if let Some(act) = act {
            let doc = &self.session.doc;
            let name = self.tr("panel.anim.explode_name").to_owned();
            let planned = match act {
                Act::New => ops::from_explode(
                    doc,
                    ops::FromExplode {
                        percent: Some(pct),
                        duration: Some(dur),
                        clip_id: None,
                        name: Some(&name),
                        action_id: None,
                    },
                ),
                Act::Append => ops::from_explode(
                    doc,
                    ops::FromExplode {
                        percent: Some(pct),
                        duration: Some(dur),
                        clip_id: clip.as_ref().map(|c| c.id.as_str()),
                        name: None,
                        action_id: None,
                    },
                ),
                Act::Regen => {
                    let (cid, aid, _) = regen.as_ref().expect("regen shown");
                    ops::from_explode(
                        doc,
                        ops::FromExplode {
                            percent: Some(pct),
                            duration: None,
                            clip_id: Some(cid),
                            name: None,
                            action_id: Some(aid),
                        },
                    )
                }
            };
            let before: Vec<String> = doc.anim_clips.iter().map(|c| c.id.clone()).collect();
            let is_new = act == Act::New;
            self.anim_run(planned);
            if is_new
                && let Some(id) = self
                    .session
                    .doc
                    .anim_clips
                    .iter()
                    .find(|c| !before.contains(&c.id))
                    .map(|c| c.id.clone())
            {
                self.anim_pick_clip(id);
            }
        }
        let Some(clip) = self.anim_clip() else {
            return;
        };
        // 起始姿態和目前模型位置不同的物件（整櫃移位、改擺放後）
        let scene = self.session.doc.anim_scene_nodes();
        let differ: Vec<String> =
            clip.start_poses
                .iter()
                .filter(|p| {
                    scene.nodes.get(&p.target).is_some_and(|n| {
                        (0..16).any(|k| (n.rest_local[k] - p.local[k]).abs() > 1e-9)
                    })
                })
                .map(|p| {
                    scene
                        .nodes
                        .get(&p.target)
                        .map(|n| n.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| p.target.leaf_id().to_owned())
                })
                .collect();
        if differ.is_empty() {
            return;
        }
        let mut names = differ
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("、");
        if differ.len() > 3 {
            names.push_str(&format!(" +{}", differ.len() - 3));
        }
        ui.label(
            RichText::new(self.tr_args(
                "panel.anim.start_differs",
                &[("count", &differ.len().to_string()), ("names", &names)],
            ))
            .size(11.0)
            .color(WARN),
        );
        if ui
            .button(self.tr("panel.anim.update_start"))
            .on_hover_text(self.tr("panel.anim.update_start_tip"))
            .clicked()
        {
            let planned = ops::clip_update_start(&self.session.doc, &clip.id);
            self.anim_run(planned);
        }
    }
}
