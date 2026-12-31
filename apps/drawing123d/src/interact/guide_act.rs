//! 解說的一步裡人物要做的事：一個人物一列，選走到哪裡、手上拿什麼、伸手碰什麼、做哪段動作。

use super::guide_panel::{GAP, GuideCtx, GuideExit, Pick, Row, TOUCH};
use doc::SceneView;
use eframe::egui::{Button, DragValue, RichText, Slider, Ui, vec2};
use geom::anim::AnimTarget;
use geom::figure::{ACT_MAX, FigureAct, Grip, Hold};
use ui_kit::LIGHT_CAD;

/// 每個選單的寬度。
const PICK: f32 = 130.0;

/// 手上的東西那個選單的選項；「不變」是沒有選。
#[derive(Clone, PartialEq)]
enum Hand {
    Take(AnimTarget),
    Back,
}

/// 拖動中、還沒寫進文件的握法。
pub(crate) struct GripEdit {
    step: String,
    figure: String,
    grip: Grip,
}

impl GuideCtx<'_> {
    /// 場景裡可以碰、可以拿的物件：最上層的，以及 3D 畫面選到的那一個。
    fn things(&self, view: &SceneView<'_>, step_here: bool) -> Vec<(AnimTarget, String)> {
        let mut out: Vec<_> = view.nodes.iter().map(|n| (AnimTarget::node(n.id()), n.name().to_owned())).collect();
        if let Some(target) = self.target.as_ref().filter(|t| step_here && !out.iter().any(|(o, _)| o == *t))
            && let Some(name) = view.object_name(target)
        {
            out.insert(0, (target.clone(), name));
        }
        out
    }

    /// 這一步的人物列在步驟下面，一個一列；目前這一步還能再加人物。
    pub(super) fn acts_ui(&mut self, ui: &mut Ui, row: &Row, on: bool) {
        let Some(view) = row.view else { return };
        let people: Vec<(String, String)> =
            self.doc.figures_in(view).into_iter().map(|f| (f.node.id.clone(), f.node.name.clone())).collect();
        for (i, act) in row.step.acts.iter().enumerate() {
            ui.push_id(("act", i), |ui| self.act_ui(ui, row, view, i, act, &people));
        }
        let free: Vec<&String> = people.iter().map(|p| &p.0).filter(|id| row.step.acts.iter().all(|a| a.figure != **id)).collect();
        if !on || row.step.acts.len() >= ACT_MAX {
            return;
        }
        // 3D 畫面選到的人物優先
        let picked = self.target.as_ref().map(AnimTarget::leaf_id).filter(|id| free.iter().any(|f| f == id));
        let Some(figure) = picked.map(str::to_owned).or_else(|| free.first().map(|f| (*f).clone())) else { return };
        if self.button(ui, true, "panel.guide.act_add").on_hover_text(self.i18n.t("panel.guide.act_add_tip")).clicked() {
            self.change(&row.step.id, |s| s.acts.push(FigureAct { figure, ..Default::default() }));
        }
    }

    fn act_ui(&mut self, ui: &mut Ui, row: &Row, view: &SceneView<'_>, index: usize, act: &FigureAct, people: &[(String, String)]) {
        let mut next = act.clone();
        let mut gone = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let name = people.iter().find(|p| p.0 == act.figure).map(|p| p.1.clone());
            let used = |id: &str| id != act.figure && row.step.acts.iter().any(|a| a.figure == id);
            let list: Vec<_> = people.iter().filter(|p| !used(&p.0)).cloned().collect();
            let now = Pick { value: Some(act.figure.clone()), lost: name.is_none(), name: name.unwrap_or_default(), none: None, list: &list };
            if let Some(Some(figure)) = self.choose(ui, "figure", PICK, now) {
                // 動作和手上的東西是原來那個人的
                next = FigureAct { figure, go: act.go.clone(), reach: act.reach.clone(), ..Default::default() };
            }
            self.go_ui(ui, row, view, act, &mut next);
            let here = row.step.scene == self.doc.scenes().active();
            let things = self.things(view, here);
            self.hold_ui(ui, view, act, &things, &mut next);
            self.reach_ui(ui, view, act, &things, &mut next);
            self.motion_ui(ui, view, act, &mut next);
            let left = Button::selectable(act.left, self.i18n.t("panel.guide.act_left")).min_size(vec2(0.0, TOUCH));
            if ui.add(left).on_hover_text(self.i18n.t("panel.guide.act_left_tip")).clicked() {
                next.left = !act.left;
            }
            let drop = ui.add(Button::new("✕").min_size(vec2(TOUCH, TOUCH)));
            gone = drop.on_hover_text(self.i18n.t("panel.guide.act_drop")).clicked();
            if on_short(&self.short, &act.figure) && self.state.current.as_ref() == Some(&row.step.id) {
                ui.label(RichText::new(self.i18n.t("panel.guide.act_short")).color(LIGHT_CAD.err_red).size(12.0));
            }
        });
        if let Hold::Take(grip) = &act.hold
            && let Some(grip) = self.grip_ui(ui, &row.step.id, &act.figure, grip)
        {
            self.change(&row.step.id, |s| s.acts[index].hold = Hold::Take(grip));
        }
        if gone {
            self.change(&row.step.id, |s| drop(s.acts.remove(index)));
        } else if next != *act {
            self.change(&row.step.id, |s| s.acts[index] = next);
        } else {
            return;
        }
        if self.blocked.is_none() {
            self.exits.push(GuideExit::Show(row.step.id.clone()));
        }
    }

    fn go_ui(&mut self, ui: &mut Ui, row: &Row, view: &SceneView<'_>, act: &FigureAct, next: &mut FigureAct) {
        ui.label(self.small("panel.guide.act_go"));
        let list: Vec<_> = view.interact.places.entries.iter().map(|e| (e.id.clone(), e.name.clone())).collect();
        let name = act.go.as_ref().map(|id| list.iter().find(|e| e.0 == *id).map(|e| e.1.clone()));
        let lost = matches!(name, Some(None));
        let none = Some(self.i18n.t("panel.guide.act_stay"));
        let now = Pick { value: act.go.clone(), name: name.flatten().unwrap_or_default(), lost, none, list: &list };
        if let Some(go) = self.choose(ui, "go", PICK, now) {
            next.go = go;
        }
        let here = self.blocked.is_none() && row.step.scene == self.doc.scenes().active();
        if self.button(ui, here, "panel.guide.act_spot").on_hover_text(self.i18n.t("panel.guide.act_spot_tip")).clicked() {
            self.exits.push(GuideExit::Spot(row.step.id.clone(), act.figure.clone()));
        }
    }

    fn hold_ui(&mut self, ui: &mut Ui, view: &SceneView<'_>, act: &FigureAct, things: &[(AnimTarget, String)], next: &mut FigureAct) {
        ui.label(self.small("panel.guide.act_hold"));
        let back = self.i18n.t("panel.guide.act_back").to_owned();
        let mut list = vec![(Hand::Back, back.clone())];
        let mine = |t: &AnimTarget| t.leaf_id() == act.figure;
        list.extend(things.iter().filter(|(t, _)| !mine(t)).map(|(t, name)| (Hand::Take(t.clone()), name.clone())));
        let (value, name) = match &act.hold {
            Hold::Keep => (None, Some(String::new())),
            Hold::Back => (Some(Hand::Back), Some(back)),
            Hold::Take(g) => (Some(Hand::Take(g.tool.clone())), view.object_name(&g.tool)),
        };
        let none = Some(self.i18n.t("panel.guide.act_keep"));
        let now = Pick { value, lost: name.is_none(), name: name.unwrap_or_default(), none, list: &list };
        if let Some(pick) = self.choose(ui, "hold", PICK, now) {
            next.hold = match pick {
                None => Hold::Keep,
                Some(Hand::Back) => Hold::Back,
                Some(Hand::Take(tool)) => Hold::Take(Grip::new(tool)),
            };
        }
    }

    fn reach_ui(&mut self, ui: &mut Ui, view: &SceneView<'_>, act: &FigureAct, things: &[(AnimTarget, String)], next: &mut FigureAct) {
        ui.label(self.small("panel.guide.act_reach"));
        let name = act.reach.as_ref().map(|t| view.object_name(t));
        let lost = matches!(name, Some(None));
        let none = Some(self.i18n.t("panel.guide.act_none"));
        let now = Pick { value: act.reach.clone(), name: name.flatten().unwrap_or_default(), lost, none, list: things };
        if let Some(reach) = self.choose(ui, "reach", PICK, now) {
            next.reach = reach;
        }
    }

    fn motion_ui(&mut self, ui: &mut Ui, view: &SceneView<'_>, act: &FigureAct, next: &mut FigureAct) {
        ui.label(self.small("panel.guide.act_motion"));
        let figures = self.doc.figures_in(view);
        let motions = figures.iter().find(|f| f.node.id == act.figure).map(|f| &f.rig.motions[..]).unwrap_or_default();
        let list: Vec<_> = motions.iter().map(|m| (m.id.clone(), m.name.clone())).collect();
        let name = act.motion.as_ref().map(|id| list.iter().find(|m| m.0 == *id).map(|m| m.1.clone()));
        let lost = matches!(name, Some(None));
        let none = Some(self.i18n.t("panel.guide.act_none"));
        let now = Pick { value: act.motion.clone(), name: name.flatten().unwrap_or_default(), lost, none, list: &list };
        if let Some(motion) = self.choose(ui, "motion", PICK, now) {
            next.motion = motion;
        }
    }

    /// 工具握在哪裡、轉幾度；放開才算改好。
    fn grip_ui(&mut self, ui: &mut Ui, step: &str, figure: &str, grip: &Grip) -> Option<Grip> {
        let mine = |e: &&mut GripEdit| e.step == step && e.figure == figure;
        let mut now = self.state.grip.as_mut().filter(mine).map_or_else(|| grip.clone(), |e| e.grip.clone());
        let (mut touched, mut done) = (false, false);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.label(self.small("panel.guide.grip")).on_hover_text(self.i18n.t("panel.guide.grip_tip"));
            let mut along = now.along * 100.0;
            let slider = Slider::new(&mut along, 0.0..=100.0).fixed_decimals(0).suffix("%");
            let r = ui.add(slider);
            // 數字四捨五入也算 changed，只認真的動過
            if r.dragged() || r.has_focus() || r.drag_stopped() || r.lost_focus() || r.clicked() {
                touched |= r.changed();
                now.along = along / 100.0;
            }
            done |= r.drag_stopped() || r.lost_focus() || r.clicked();
            for (k, key) in ["grip_spin", "grip_arm", "grip_side"].into_iter().enumerate() {
                let field = DragValue::new(&mut now.turn[k]).range(-360.0..=360.0).speed(1.0).max_decimals(0).suffix("°");
                let r = ui.add_sized(vec2(56.0, TOUCH), field).on_hover_text(self.i18n.t(&format!("panel.guide.{key}")));
                touched |= r.changed();
                done |= r.drag_stopped() || r.lost_focus();
            }
            if self.button(ui, true, "panel.guide.grip_flip").on_hover_text(self.i18n.t("panel.guide.grip_flip_tip")).clicked() {
                now.flip();
                (touched, done) = (true, true);
            }
        });
        if touched {
            self.state.grip = Some(GripEdit { step: step.to_owned(), figure: figure.to_owned(), grip: now });
        }
        if !done {
            return None;
        }
        let edit = self.state.grip.take_if(|e| e.step == step && e.figure == figure)?;
        (edit.grip != *grip).then_some(edit.grip)
    }
}

fn on_short(short: &[String], figure: &str) -> bool {
    short.iter().any(|id| id == figure)
}
