//! 浮在畫面上的輸入回饋：框選矩形、草圖尺寸欄、游標旁提示。

//! 只負責畫面回饋與尺寸欄輸入，不直接改 doc：尺寸確認後把放置點
//! 交回草圖點擊流程，寫入仍走 apply_sketch_action 的 Command 入口。
use super::dim::{dim_labels, live_dims, typed_point};
use super::state::{SceneDrag, SketchDim, num};
use crate::feature_ctrl::FeatureKind;
use crate::sketch_ctrl::SketchTool;
use crate::App;
use doc::SceneNode;
use egui::{
    Align2, Color32, Context, Id, Key, LayerId, Margin, Order, Rect, RichText, Stroke, vec2,
};
use geom::sketch::SketchSnapKind;
use glam::DVec3;
use ui_kit::normalize_ime_digits;
use viewport::subpick::SketchSnapHit;

impl App {
    // ---------- 浮在畫面上的輸入回饋 ----------

    pub(crate) fn input_overlays_ui(&mut self, ctx: &Context, stage: Rect) {
        self.annotation_labels_ui(ctx, stage);
        self.selection_box_ui(ctx, stage);
        self.sketch_dim_ui(ctx, stage);
        self.cursor_hint_ui(ctx, stage);
    }

    /// 需在整個介面繪製完後呼叫。
    pub(crate) fn remember_focus(&mut self, ctx: &Context) {
        self.input.field_focused = ctx.egui_wants_keyboard_input();
    }

    fn selection_box_ui(&self, ctx: &Context, stage: Rect) {
        let Some(SceneDrag::Box { from, to, .. }) = &self.input.drag else {
            return;
        };
        let area = Rect::from_two_pos(
            stage.min + vec2(from[0], from[1]),
            stage.min + vec2(to[0], to[1]),
        );
        let painter = ctx
            .layer_painter(LayerId::new(Order::Foreground, Id::unique("selection_box")))
            .with_clip_rect(stage);
        if to[0] < from[0] {
            let edge = Color32::from_rgb(44, 140, 60);
            painter.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(63, 163, 77, 30));
            let corners = [
                area.left_top(),
                area.right_top(),
                area.right_bottom(),
                area.left_bottom(),
                area.left_top(),
            ];
            painter.extend(egui::Shape::dashed_line(
                &corners,
                Stroke::new(1.0, edge),
                5.0,
                3.0,
            ));
        } else {
            painter.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(47, 116, 208, 30));
            painter.rect_stroke(
                area,
                0.0,
                Stroke::new(1.0, Color32::from_rgb(47, 116, 208)),
                egui::StrokeKind::Inside,
            );
        }
    }

    // 尺寸欄跟著滑鼠即時更新，但使用者打過的欄位就停住：
    // 否則打字打到一半數值被滑鼠位置蓋掉，輸入永遠完成不了。
    fn sketch_dim_ui(&mut self, ctx: &Context, stage: Rect) {
        let Some(ss) = &self.sketch_session else {
            self.input.dim = None;
            return;
        };
        let (tool, pts) = (ss.tool, ss.draft_pts.clone());
        let labels = dim_labels(tool, pts.len());
        let (Some(cur), Some(world)) = (
            ss.hover_snap.as_ref().map(|h| h.local),
            self.doc().world_of(&ss.sketch_id),
        ) else {
            return;
        };
        if labels.is_empty() || pts.is_empty() {
            self.input.dim = None;
            return;
        }
        let key = (tool, pts.len());
        let mut dim = match self.input.dim.take() {
            Some(d) if d.key == key => d,
            _ => SketchDim {
                key,
                bufs: Default::default(),
                typed: [false; 2],
                focused: [false; 2],
                take_focus: false,
            },
        };
        let live = live_dims(tool, &pts, cur);
        let anchor = pts[pts.len() - 1];
        let anchor = world
            .transform_point3(DVec3::new(anchor[0], anchor[1], 0.0))
            .as_vec3();
        let Some(screen) = self
            .camera
            .world_to_screen(anchor, stage.width(), stage.height())
        else {
            self.input.dim = Some(dim);
            return;
        };
        let take_focus = std::mem::take(&mut dim.take_focus);
        let (mut enter, mut cancel) = (false, false);
        let i18n = self.i18n();
        egui::Area::new(Id::unique("sketch_dims"))
            .order(Order::Foreground)
            .fixed_pos(stage.min + vec2(screen[0] + 18.0, screen[1] + 22.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                for (i, (label, unit)) in labels.iter().enumerate() {
                    egui::Frame::NONE
                        .fill(Color32::WHITE)
                        .stroke(Stroke::new(1.0, Color32::from_rgb(10, 165, 189)))
                        .corner_radius(5.0)
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(i18n.t(label)).size(12.0));
                                // 焦點中的欄位不再跟著滑鼠改值；長度以顯示單位呈現
                                if !dim.typed[i] && !dim.focused[i] {
                                    dim.bufs[i] = if *unit == "mm" {
                                        self.unit().format_mm(live[i])
                                    } else {
                                        num(live[i])
                                    };
                                }
                                let r = ui.add_sized(
                                    [58.0, 20.0],
                                    egui::TextEdit::singleline(&mut dim.bufs[i]),
                                );
                                ui_kit::disable_ime_while_focused(ui, &r);
                                if i == 0 && take_focus {
                                    ui_kit::focus_field(
                                        ui.ctx(),
                                        &r,
                                        dim.bufs[i].chars().count(),
                                        false,
                                    );
                                } else if r.gained_focus() {
                                    // Tab／點擊進入欄位時全選，直接打字即取代
                                    ui_kit::focus_field(
                                        ui.ctx(),
                                        &r,
                                        dim.bufs[i].chars().count(),
                                        true,
                                    );
                                }
                                dim.focused[i] = r.has_focus();
                                if r.changed() {
                                    dim.bufs[i] = if *unit == "mm" {
                                        ui_kit::normalize_length_input(&dim.bufs[i])
                                    } else {
                                        normalize_ime_digits(&dim.bufs[i])
                                    };
                                    dim.typed[i] = true;
                                }
                                if r.lost_focus() {
                                    enter |= ui.input(|inp| inp.key_pressed(Key::Enter));
                                    cancel |= ui.input(|inp| inp.key_pressed(Key::Escape));
                                }
                                ui.label(
                                    RichText::new(if *unit == "mm" {
                                        self.unit().code()
                                    } else {
                                        *unit
                                    })
                                    .size(11.5)
                                    .weak(),
                                );
                            });
                        });
                }
            });
        if cancel {
            if let Some(ss) = &mut self.sketch_session {
                ss.cancel_step();
            }
        } else if enter {
            let value = |i: usize| {
                dim.typed[i]
                    .then(|| {
                        if labels.get(i).is_some_and(|(_, u)| *u == "mm") {
                            geom::units::parse_length(&dim.bufs[i], self.unit())
                        } else {
                            dim.bufs[i].trim().parse::<f64>().ok()
                        }
                    })
                    .flatten()
                    .filter(|v| v.is_finite())
            };
            let point = typed_point(tool, &pts, cur, [value(0), value(1)]);
            let sid = self.sketch_session.as_ref().map(|ss| ss.sketch_id.clone());
            if let Some(sid) = sid
                && let Some(SceneNode::Sketch(sk)) = self.doc().find(&sid).cloned()
            {
                let at = world
                    .transform_point3(DVec3::new(point[0], point[1], 0.0))
                    .as_vec3();
                // 輸入值是精確座標：容差給 0，避免被吸到起點
                let action = self.with_sketch_session_i18n(|ss, i18n| {
                    ss.hover_snap = Some(SketchSnapHit {
                        local: point,
                        world: at,
                        kind: SketchSnapKind::Free,
                    });
                    ss.on_click(&sk, 0.0, i18n, false)
                });
                if let Some(action) = action {
                    self.apply_sketch_action(sid, action);
                }
            }
        } else {
            self.input.dim = Some(dim);
        }
    }

    // 提示優先權與輸入分派一致（放置→待選工具→草圖→特徵），
    // 畫面上說的下一步必須是真的會被吃掉的那個操作。
    fn cursor_hint_text(&self) -> Option<String> {
        if let Some(p) = &self.panels.place {
            return Some(self.tr_args(
                "panel.hint.place_cursor",
                &[("name", self.tr(p.kind.label_key()))],
            ));
        }
        if let Some(a) = self.input.armed {
            return Some(a.prompt(self.i18n()).to_owned());
        }
        if let Some(h) = self.arrange_cursor_hint() {
            return Some(h.to_owned());
        }
        if let Some(ss) = &self.sketch_session {
            return (ss.tool != SketchTool::Select)
                .then(|| ss.tool.hint(ss.hint_step(), self.i18n()).to_owned());
        }
        if let Some(fs) = &self.feature_session {
            let key = match fs.kind {
                FeatureKind::ExtrudeSketch { .. } | FeatureKind::FaceExtrude { .. } => {
                    "panel.hint.feature_extrude"
                }
                FeatureKind::RevolveSketch { .. } => "panel.hint.feature_revolve",
                FeatureKind::Fillet { .. } => "panel.hint.feature_fillet",
                FeatureKind::Chamfer { .. } => "panel.hint.feature_chamfer",
                FeatureKind::EdgeTweak { .. } => "panel.hint.feature_edgetweak",
                FeatureKind::Shell { .. } => "panel.hint.feature_shell",
                FeatureKind::TextExtrude { .. } => "panel.hint.feature_text",
            };
            return Some(self.tr(key).to_owned());
        }
        self.scale_panel_open()
            .then(|| self.tr("panel.hint.scale_input").to_owned())
    }

    fn cursor_hint_ui(&self, ctx: &Context, stage: Rect) {
        if !self.input.pointer_on_stage || self.chrome.nav.is_some() {
            return;
        }
        let Some(pos) = ctx
            .input(|i| i.pointer.hover_pos())
            .filter(|p| stage.contains(*p))
        else {
            return;
        };
        let Some(text) = self.cursor_hint_text() else {
            return;
        };
        egui::Area::new(Id::unique("cursor_hint"))
            .order(Order::Tooltip)
            .interactable(false)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(pos + vec2(18.0, -12.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(223, 247, 226, 247))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(143, 212, 154)))
                    .corner_radius(6.0)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(text)
                                    .size(12.0)
                                    .color(Color32::from_rgb(29, 94, 43)),
                            )
                            .extend(),
                        );
                    });
            });
    }
}
