//! v0.24 草圖約束介面（交接文件 §4 階段 2）：智慧尺寸、參考尺寸、
//! 過度約束三選一、約束狀態（自由度、圖元著色）與約束符號顯示模式。
//!
//! 智慧尺寸的點選規則（設計稿 02）：
//! - 先找點（端點、圓心），點兩個點 → 兩點距離；
//! - 點線段本體 → 線長；線長輸入框還開著時再點另一條線 → 兩線角度；
//! - 點圓 → 直徑（存成 Radius，顯示 Ø 與兩倍值）；點圓弧 → 半徑。
//!
//! 尺寸一決定就先檢查會不會過度約束（`geom::sketch_diagnosis::overconstraint`）。
//! 會的話輸入框下方出現三個選項：改為參考尺寸、改用它（停用衝突的那條）、取消。

use crate::sketch_ctrl::{
    SketchClickAction, SketchSession, SketchTool, SketchUiAction, constraint_kind,
    constraint_label, dim_display, mid2, point_ref_pos,
};
use egui::{Color32, CornerRadius, Frame, Key, Margin, Modifiers, Stroke, Ui};
use geom::SketchEntity;
use geom::sketch::{entity_id, nearest_entity, polar2, sub2};
use geom::sketch_constraints::{
    DimAxis, EndPoint, PointRef, SketchConstraint, find_point_near, measure,
};
use geom::sketch_diagnosis::{SketchDiagnosis, analyze, overconstraint};
use glam::Vec3;
use i18n::I18n;
use std::hash::{Hash, Hasher};
use ui_kit::LIGHT_CAD;
use viewport_egui::{PointMarker, ThickLineSegment};

/// 自動推斷約束的 id 前綴（`collect_auto_constraints` 與 geom 的 auto_* 產生的都是這個）。
pub const AUTO_PREFIX: &str = "c_auto_";

pub const COLOR_FIXED: Color32 = Color32::from_rgb(17, 24, 39);
pub const COLOR_FREE: Color32 = Color32::from_rgb(37, 99, 235);
pub const COLOR_CONFLICT: Color32 = Color32::from_rgb(220, 38, 38);
pub const COLOR_SELECTED: Color32 = Color32::from_rgb(234, 88, 12);
const COLOR_DEFINED: Color32 = Color32::from_rgb(22, 163, 74);

/// 等輸入值的智慧尺寸。
#[derive(Clone, Debug)]
pub struct PendingDim {
    /// 要加的約束（驅動、值是目前量到的）。
    pub constraint: SketchConstraint,
    /// 從線段本體量出來的長度：記住線 id，再點另一條線就改成角度。
    pub line: Option<String>,
    /// 圓量直徑（存半徑、顯示兩倍）。
    pub diameter: bool,
    pub buf: String,
    /// 會過度約束時，跟它相依的約束 id（標紅、「改用它」停用其中一條）。
    pub conflict: Option<Vec<String>>,
    /// 輸入框錨點（草圖局部座標）。
    pub anchor: [f64; 2],
    /// 下一幀把焦點給輸入框。
    pub focus: bool,
}

/// 約束符號顯示模式。尺寸數字與衝突的約束不受影響，一律顯示。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SymbolMode {
    /// 只顯示跟選取圖元有關的關係符號（預設）。
    #[default]
    Selected,
    All,
    Hidden,
}

/// 圖元在診斷下的狀態（圖上著色用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityState {
    Fixed,
    Free,
    Conflict,
}

fn set_value(c: &mut SketchConstraint, v: f64) {
    if let SketchConstraint::Distance { value, .. }
    | SketchConstraint::Angle { value, .. }
    | SketchConstraint::Radius { value, .. } = c
    {
        *value = v;
    }
}

/// 顯示值（mm 或度；直徑顯示兩倍）。
pub(crate) fn shown_value(c: &SketchConstraint, diameter: bool) -> f64 {
    let (v, _) = dim_display(c).unwrap_or((0.0, ""));
    if diameter { v * 2.0 } else { v }
}

/// 約束 id：`c_dim_N`，不撞既有的。
fn new_dim_id(cons: &[SketchConstraint]) -> String {
    (1..)
        .map(|n| format!("c_dim_{n}"))
        .find(|id| !cons.iter().any(|c| c.id() == id))
        .unwrap_or_default()
}

/// 約束的短名（衝突卡片的「停用「距離 62.00」」用）。
pub fn short_name(c: &SketchConstraint, i18n: &I18n, unit: geom::LengthUnit) -> String {
    let label = constraint_label(constraint_kind(c), i18n);
    match dim_display(c) {
        Some((v, "°")) => format!("{label} {v:.1}°"),
        Some((v, _)) => format!("{label} {}", unit.format_mm(v)),
        None => label.to_owned(),
    }
}

/// 衝突時「改用它」要停用哪一條：相依的約束裡最後一條驅動尺寸；沒有尺寸就最後一條。
pub fn preferred_partner<'a>(
    partners: &'a [String],
    cons: &[SketchConstraint],
) -> Option<&'a String> {
    let is_dim = |id: &String| {
        cons.iter()
            .any(|c| c.id() == id && c.is_dimension() && c.is_driving())
    };
    let order = |id: &String| cons.iter().position(|c| c.id() == id).unwrap_or(0);
    partners
        .iter()
        .filter(|id| is_dim(id))
        .max_by_key(|id| order(id))
        .or_else(|| partners.iter().max_by_key(|id| order(id)))
}

impl SketchSession {
    /// 狀態列與工具列提示用的步驟數。
    pub fn hint_step(&self) -> usize {
        match self.tool {
            SketchTool::Offset => usize::from(self.offset_pending_id.is_some()),
            SketchTool::Dimension => usize::from(self.dim_first.is_some()),
            _ => self.draft_pts.len(),
        }
    }

    /// 智慧尺寸工具的點擊。
    pub(crate) fn dim_click(
        &mut self,
        ents: &[SketchEntity],
        cons: &[SketchConstraint],
        p: [f64; 2],
        tol: f64,
        i18n: &I18n,
    ) -> SketchClickAction {
        // 1. 點優先（端點、圓心）。
        if let Some(pr) = find_point_near(ents, p, tol) {
            if let Some(first) = self.dim_first.take() {
                if first != pr {
                    let (Some(pa), Some(pb)) =
                        (point_ref_pos(ents, &first), point_ref_pos(ents, &pr))
                    else {
                        return SketchClickAction::None;
                    };
                    let c = SketchConstraint::Distance {
                        id: new_dim_id(cons),
                        a: first,
                        b: pr,
                        value: 0.0,
                        enabled: true,
                        reference: false,
                        axis: DimAxis::Aligned,
                    };
                    return self.start_pending(c, None, false, mid2(pa, pb), ents, cons, i18n);
                }
                // 同一點點兩次：維持等第二點。
                self.dim_first = Some(first);
                return SketchClickAction::None;
            }
            self.pending_dim = None;
            self.dim_first = Some(pr);
            return SketchClickAction::Msg(i18n.t("panel.sketch.hint_dimension_second").into());
        }
        // 2. 圖元本體。
        let Some(e) = nearest_entity(ents, p, tol) else {
            self.dim_first = None;
            self.pending_dim = None;
            return SketchClickAction::None;
        };
        self.dim_first = None;
        let id = entity_id(e).to_owned();
        match e {
            SketchEntity::Line { a, b, .. } => {
                if let Some(pd) = &self.pending_dim
                    && let Some(l1) = pd.line.clone()
                    && l1 != id
                    && let Some(SketchEntity::Line { a: a1, b: b1, .. }) =
                        ents.iter().find(|x| entity_id(x) == l1)
                {
                    let c = SketchConstraint::Angle {
                        id: new_dim_id(cons),
                        a: l1,
                        b: id,
                        value: 0.0,
                        enabled: true,
                        reference: false,
                    };
                    let anchor = mid2(mid2(*a1, *b1), mid2(*a, *b));
                    return self.start_pending(c, None, false, anchor, ents, cons, i18n);
                }
                let c = SketchConstraint::Distance {
                    id: new_dim_id(cons),
                    a: PointRef {
                        entity: id.clone(),
                        point: EndPoint::Start,
                    },
                    b: PointRef {
                        entity: id.clone(),
                        point: EndPoint::End,
                    },
                    value: 0.0,
                    enabled: true,
                    reference: false,
                    axis: DimAxis::Aligned,
                };
                self.start_pending(c, Some(id), false, mid2(*a, *b), ents, cons, i18n)
            }
            SketchEntity::Circle { c: ctr, r, .. } | SketchEntity::Arc { c: ctr, r, .. } => {
                let diameter = matches!(e, SketchEntity::Circle { .. });
                let anchor = polar2(*ctr, *r, std::f64::consts::FRAC_PI_4);
                let c = SketchConstraint::Radius {
                    id: new_dim_id(cons),
                    circle: id,
                    value: 0.0,
                    enabled: true,
                    reference: false,
                };
                self.start_pending(c, None, diameter, anchor, ents, cons, i18n)
            }
            _ => {
                self.pending_dim = None;
                SketchClickAction::Err(i18n.t("err.sketch.dim_unsupported").into())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start_pending(
        &mut self,
        mut c: SketchConstraint,
        line: Option<String>,
        diameter: bool,
        anchor: [f64; 2],
        ents: &[SketchEntity],
        cons: &[SketchConstraint],
        i18n: &I18n,
    ) -> SketchClickAction {
        let Some(m) = measure(ents, &c).filter(|m| m.is_finite()) else {
            self.pending_dim = None;
            return SketchClickAction::Err(i18n.t("err.sketch.dim_unsupported").into());
        };
        if m <= 1e-9 {
            self.pending_dim = None;
            return SketchClickAction::Err(i18n.t("err.sketch.dim_zero").into());
        }
        set_value(&mut c, m);
        let conflict = overconstraint(ents, cons, &c);
        self.pending_dim = Some(PendingDim {
            buf: if matches!(c, SketchConstraint::Angle { .. }) { format!("{:.2}", shown_value(&c, diameter)) } else { self.unit.format_mm(shown_value(&c, diameter)) },
            constraint: c,
            line,
            diameter,
            conflict,
            anchor,
            focus: true,
        });
        SketchClickAction::None
    }

    /// Tab：距離在 長度／水平距／垂直距 之間切換（量出來是 0 的方向跳過）。
    pub fn dim_cycle_axis(&mut self, ents: &[SketchEntity], cons: &[SketchConstraint]) {
        let unit = self.unit;
        let Some(pd) = self.pending_dim.as_mut() else {
            return;
        };
        let SketchConstraint::Distance { axis, .. } = &pd.constraint else {
            return;
        };
        let mut next = *axis;
        for _ in 0..3 {
            next = next.next();
            let mut c = pd.constraint.clone();
            if let SketchConstraint::Distance { axis, .. } = &mut c {
                *axis = next;
            }
            if let Some(m) = measure(ents, &c).filter(|m| *m > 1e-9) {
                set_value(&mut c, m);
                pd.conflict = overconstraint(ents, cons, &c);
                pd.buf = unit.format_mm(shown_value(&c, pd.diameter));
                pd.constraint = c;
                pd.focus = true;
                return;
            }
        }
    }

    /// 輸入框的值換成約束值（直徑除 2、角度轉弧度）；不合法回 `None`。
    fn pending_value(&self, pd: &PendingDim) -> Option<f64> {
        Self::pending_value_with_unit(pd, self.unit)
    }

    fn pending_value_with_unit(pd: &PendingDim, unit: geom::LengthUnit) -> Option<f64> {
        let v = if matches!(pd.constraint, SketchConstraint::Angle { .. }) {
            pd.buf.trim().parse::<f64>().ok()
        } else {
            geom::units::parse_length(&pd.buf, unit)
        }
        .filter(|v| v.is_finite() && *v > 0.0)?;
        match pd.constraint {
            SketchConstraint::Angle { .. } => {
                Some(v.to_radians()).filter(|r| *r <= std::f64::consts::PI)
            }
            SketchConstraint::Radius { .. } if pd.diameter => Some(v / 2.0),
            _ => Some(v),
        }
    }

    fn finish_pending(&mut self) {
        self.pending_dim = None;
        self.dim_first = None;
    }

    /// 圖上的尺寸輸入框（含過度約束三選一）。呼叫端把它放在 `PendingDim::anchor` 的螢幕位置。
    pub fn pending_dim_ui(
        &mut self,
        ui: &mut Ui,
        ents: &[SketchEntity],
        cons: &[SketchConstraint],
        i18n: &I18n,
    ) -> SketchUiAction {
        let mut act = SketchUiAction::None;
        if self.pending_dim.is_none() {
            return act;
        }
        let te_id = ui.make_persistent_id("sketch_dim_input");
        // Tab 給我們切換方向，不讓 egui 拿去換焦點。
        let tab = ui.memory(|m| m.has_focus(te_id))
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab));
        if tab {
            self.dim_cycle_axis(ents, cons);
        }
        let unit = self.unit;
        let Some(pd) = self.pending_dim.as_mut() else {
            return act;
        };
        let unit_code = unit.code();
        let (prefix, unit_label, axis_key) = match &pd.constraint {
            SketchConstraint::Distance { axis, .. } => (
                "",
                unit_code,
                match axis {
                    DimAxis::Aligned => "panel.sketch.dim_axis_aligned",
                    DimAxis::Horizontal => "panel.sketch.dim_axis_h",
                    DimAxis::Vertical => "panel.sketch.dim_axis_v",
                },
            ),
            SketchConstraint::Angle { .. } => ("∠", "°", "panel.sketch.constraint_angle"),
            _ if pd.diameter => ("Ø", unit_code, "panel.sketch.dim_diameter"),
            _ => ("R", unit_code, "panel.sketch.constraint_radius"),
        };
        let conflict = pd.conflict.is_some();
        let mut enter = false;
        let mut esc = false;
        Frame::new()
            .fill(Color32::WHITE)
            .stroke(Stroke::new(
                1.5,
                if conflict {
                    COLOR_CONFLICT
                } else {
                    LIGHT_CAD.accent
                },
            ))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_max_width(340.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(i18n.t(axis_key))
                            .size(11.5)
                            .color(LIGHT_CAD.muted),
                    );
                    if !prefix.is_empty() {
                        ui.label(egui::RichText::new(prefix).size(14.0));
                    }
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut pd.buf)
                            .id(te_id)
                            .desired_width(72.0)
                            .font(egui::TextStyle::Body),
                    );
                    if pd.focus {
                        resp.request_focus();
                        pd.focus = false;
                    }
                    if resp.changed() {
                        pd.buf = ui_kit::normalize_length_input(&pd.buf);
                    }
                    ui.label(unit_label);
                    if resp.lost_focus() {
                        enter = ui.input(|i| i.key_pressed(Key::Enter));
                        esc = ui.input(|i| i.key_pressed(Key::Escape));
                    }
                });
                ui.label(
                    egui::RichText::new(i18n.t("panel.sketch.dim_input_tip"))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                if let Some(partners) = &pd.conflict {
                    ui.add_space(4.0);
                    let target = match &pd.constraint {
                        SketchConstraint::Distance { a, .. } if pd.line.is_some() => i18n.t_args(
                            "panel.sketch.conflict_title_length",
                            &[("entity", &a.entity)],
                        ),
                        SketchConstraint::Distance { .. } => {
                            i18n.t("panel.sketch.conflict_title_distance").to_owned()
                        }
                        SketchConstraint::Angle { .. } => {
                            i18n.t("panel.sketch.conflict_title_angle").to_owned()
                        }
                        SketchConstraint::Radius { circle, .. } => {
                            i18n.t_args("panel.sketch.conflict_title_radius", &[("entity", circle)])
                        }
                        _ => String::new(),
                    };
                    ui.label(egui::RichText::new(target).strong().color(COLOR_CONFLICT));
                    let measured = if matches!(pd.constraint, SketchConstraint::Angle { .. }) { format!("{:.2}", shown_value(&pd.constraint, pd.diameter)) } else { unit.format_mm(shown_value(&pd.constraint, pd.diameter)) };
                    ui.label(
                        egui::RichText::new(i18n.t_args(
                            "panel.sketch.conflict_body",
                            &[
                                ("value", &measured),
                                ("count", &partners.len().max(1).to_string()),
                            ],
                        ))
                        .size(12.0),
                    );
                    let btn = |ui: &mut Ui, text: String| {
                        ui.add(egui::Button::new(text).min_size(egui::vec2(0.0, 30.0)))
                            .clicked()
                    };
                    if btn(ui, i18n.t("panel.sketch.conflict_reference").to_owned()) {
                        let mut c = pd.constraint.clone();
                        c.set_reference(true);
                        act = SketchUiAction::AddConstraint(c);
                    }
                    if let Some(partner) = preferred_partner(partners, cons)
                        && let Some(pc) = cons.iter().find(|c| c.id() == partner)
                    {
                        let name = short_name(pc, i18n, unit);
                        if btn(
                            ui,
                            i18n.t_args("panel.sketch.conflict_replace", &[("name", &name)]),
                        ) {
                            match Self::pending_value_with_unit(pd, unit) {
                                Some(v) => {
                                    let mut c = pd.constraint.clone();
                                    set_value(&mut c, v);
                                    act = SketchUiAction::AddConstraintReplacing {
                                        constraint: c,
                                        disable: vec![partner.clone()],
                                    };
                                }
                                None => pd.focus = true,
                            }
                        }
                    }
                    if btn(ui, i18n.t("panel.sketch.conflict_cancel").to_owned()) {
                        esc = true;
                    }
                }
            });
        if enter && !conflict {
            match Self::pending_value_with_unit(pd, unit) {
                Some(v) => {
                    let mut c = pd.constraint.clone();
                    set_value(&mut c, v);
                    act = SketchUiAction::AddConstraint(c);
                }
                None => pd.focus = true,
            }
        } else if enter {
            pd.focus = true;
        }
        if esc {
            self.finish_pending();
        }
        if !matches!(act, SketchUiAction::None) {
            self.finish_pending();
        }
        act
    }

    /// 智慧尺寸的圖上預覽：第一點標記，等輸入的尺寸畫出量測線。
    pub(crate) fn dim_preview(
        &self,
        ents: &[SketchEntity],
        to_w: &dyn Fn([f64; 2]) -> Vec3,
        out_lines: &mut Vec<ThickLineSegment>,
        out_pts: &mut Vec<PointMarker>,
    ) {
        if self.tool != SketchTool::Dimension {
            return;
        }
        let col = [0.92, 0.35, 0.05, 1.0];
        if let Some(first) = &self.dim_first
            && let Some(p) = point_ref_pos(ents, first)
        {
            out_pts.push(PointMarker {
                pos: to_w(p),
                color: col,
                size_px: 10.0,
                depth_test: false,
            });
        }
        let Some(pd) = &self.pending_dim else { return };
        if let SketchConstraint::Distance { a, b, axis, .. } = &pd.constraint
            && let (Some(pa), Some(pb)) = (point_ref_pos(ents, a), point_ref_pos(ents, b))
        {
            let q = match axis {
                DimAxis::Aligned => pb,
                DimAxis::Horizontal => [pb[0], pa[1]],
                DimAxis::Vertical => [pa[0], pb[1]],
            };
            out_lines.push(ThickLineSegment {
                a: to_w(pa),
                b: to_w(q),
                color: col,
                width_px: 2.6,
                depth_test: false,
            });
            if q != pb {
                let d = sub2(pb, q);
                if d[0].abs() + d[1].abs() > 1e-9 {
                    out_lines.push(ThickLineSegment {
                        a: to_w(q),
                        b: to_w(pb),
                        color: [0.92, 0.35, 0.05, 0.45],
                        width_px: 1.2,
                        depth_test: false,
                    });
                }
            }
            for p in [pa, pb] {
                out_pts.push(PointMarker {
                    pos: to_w(p),
                    color: col,
                    size_px: 9.0,
                    depth_test: false,
                });
            }
        }
    }

    /// 更新約束診斷快取（圖元或約束沒變就不重算）。
    pub fn refresh_diag(&mut self, ents: &[SketchEntity], cons: &[SketchConstraint]) {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{ents:?}{cons:?}").hash(&mut h);
        let key = h.finish();
        if self.diag.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        self.diag = Some((key, analyze(ents, cons)));
    }

    pub fn diagnosis(&self) -> Option<&SketchDiagnosis> {
        self.diag.as_ref().map(|(_, d)| d)
    }

    /// 要標紅的約束：衝突的、跟它們相依的，以及等輸入的尺寸會撞到的。
    pub fn conflict_constraint_ids(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(d) = self.diagnosis() {
            for id in &d.conflicting {
                out.push(id.clone());
                if let Some((_, deps)) = d.depends_on.iter().find(|(c, _)| c == id) {
                    out.extend(deps.iter().cloned());
                }
            }
        }
        if let Some(pd) = &self.pending_dim
            && let Some(p) = &pd.conflict
        {
            out.extend(p.iter().cloned());
        }
        out.sort();
        out.dedup();
        out
    }

    /// 圖元著色狀態：參照到衝突約束的是紅色，其餘依診斷的固定／可動。
    pub fn entity_states(
        &self,
        cons: &[SketchConstraint],
    ) -> std::collections::HashMap<String, EntityState> {
        let mut out = std::collections::HashMap::new();
        let Some(d) = self.diagnosis() else {
            return out;
        };
        for id in &d.fixed {
            out.insert(id.clone(), EntityState::Fixed);
        }
        for id in &d.free {
            out.insert(id.clone(), EntityState::Free);
        }
        let bad = self.conflict_constraint_ids();
        for c in cons.iter().filter(|c| bad.iter().any(|b| b == c.id())) {
            for e in c.entity_ids() {
                out.insert(e.to_owned(), EntityState::Conflict);
            }
        }
        out
    }

    /// 工具列第二列：約束狀態、符號顯示模式、推斷的關係、進階約束。
    /// 回傳推斷關係的鎖定／解除動作。
    pub(crate) fn constraint_status_ui(
        &mut self,
        ui: &mut Ui,
        cons: &[SketchConstraint],
        i18n: &I18n,
    ) -> SketchUiAction {
        let mut act = SketchUiAction::None;
        let auto: Vec<&SketchConstraint> = cons
            .iter()
            .filter(|c| c.id().starts_with(AUTO_PREFIX))
            .collect();
        ui.horizontal_wrapped(|ui| {
            if let Some(d) = self.diagnosis() {
                let (text, color) = if !d.conflicting.is_empty() {
                    (
                        i18n.t_args(
                            "panel.sketch.status_conflict",
                            &[("count", &d.conflicting.len().to_string())],
                        ),
                        COLOR_CONFLICT,
                    )
                } else if d.dof == 0 {
                    (
                        i18n.t("panel.sketch.status_defined").to_owned(),
                        COLOR_DEFINED,
                    )
                } else {
                    (
                        i18n.t_args("panel.sketch.status_dof", &[("count", &d.dof.to_string())]),
                        COLOR_FREE,
                    )
                };
                Frame::new()
                    .fill(color.gamma_multiply(0.12))
                    .stroke(Stroke::new(1.0, color))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(10, 3))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(text).color(color).strong());
                    })
                    .response
                    .on_hover_text(i18n.t("panel.sketch.status_legend"));
                ui.separator();
            }
            ui.label(
                egui::RichText::new(i18n.t("panel.sketch.symbols"))
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
            for (mode, key) in [
                (SymbolMode::Selected, "panel.sketch.symbols_selected"),
                (SymbolMode::All, "panel.sketch.symbols_all"),
                (SymbolMode::Hidden, "panel.sketch.symbols_hidden"),
            ] {
                if ui
                    .selectable_label(self.symbol_mode == mode, i18n.t(key))
                    .clicked()
                {
                    self.symbol_mode = mode;
                }
            }
            if !auto.is_empty() {
                ui.separator();
                let arrow = if self.show_inferred { "▾" } else { "▸" };
                let label = format!(
                    "{} {arrow}",
                    i18n.t_args(
                        "panel.sketch.inferred",
                        &[("count", &auto.len().to_string())]
                    )
                );
                if ui
                    .button(label)
                    .on_hover_text(i18n.t("panel.sketch.inferred_tip"))
                    .clicked()
                {
                    self.show_inferred = !self.show_inferred;
                }
            }
            ui.separator();
            if ui
                .button(i18n.t("panel.sketch.auto_constrain"))
                .on_hover_text(i18n.t("panel.sketch.auto_constrain_tip"))
                .clicked()
            {
                act = SketchUiAction::AutoConstrain;
            }
            let arrow = if self.show_advanced { "▾" } else { "▸" };
            if ui
                .button(format!("{} {arrow}", i18n.t("panel.sketch.advanced")))
                .clicked()
            {
                self.show_advanced = !self.show_advanced;
            }
        });
        if self.show_inferred && !auto.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt("sketch_inferred")
                .max_height(160.0)
                .show(ui, |ui| {
                    for c in &auto {
                        ui.horizontal(|ui| {
                            let mut text = egui::RichText::new(format!(
                                "{} {}",
                                crate::sketch_ctrl::constraint_glyph(constraint_kind(c)),
                                crate::sketch_ctrl::constraint_summary(c, i18n, self.unit)
                            ))
                            .size(11.5);
                            if !c.is_enabled() {
                                text = text.strikethrough().weak();
                            }
                            ui.label(text);
                            let (key, enabled) = if c.is_enabled() {
                                ("panel.sketch.inferred_unlock", false)
                            } else {
                                ("panel.sketch.inferred_lock", true)
                            };
                            if ui.small_button(i18n.t(key)).clicked() {
                                act = SketchUiAction::SetConstraintEnabled {
                                    constraint_id: c.id().to_owned(),
                                    enabled,
                                };
                            }
                        });
                    }
                });
        }
        act
    }

    /// 選取圖元時出現的情境列：可加的關係（尺寸改用智慧尺寸）與已有的約束符號。
    pub(crate) fn context_row_ui(
        &mut self,
        ui: &mut Ui,
        selected: &[SketchEntity],
        cons: &[SketchConstraint],
        i18n: &I18n,
    ) -> SketchUiAction {
        let mut act = SketchUiAction::None;
        if selected.is_empty() {
            return act;
        }
        let ids: Vec<&str> = selected.iter().map(|e| entity_id(e)).collect();
        let applicable: Vec<&'static str> = crate::sketch_ctrl::applicable_for(selected, cons)
            .into_iter()
            .filter(|k| !matches!(*k, "distance" | "angle" | "radius"))
            .collect();
        let existing: Vec<&SketchConstraint> = cons
            .iter()
            .filter(|c| c.entity_ids().iter().any(|e| ids.contains(e)))
            .collect();
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(i18n.t_args(
                    "panel.sketch.context",
                    &[("count", &selected.len().to_string())],
                ))
                .size(12.0)
                .strong(),
            );
            for kind in &applicable {
                let label = format!(
                    "{} {}",
                    crate::sketch_ctrl::constraint_glyph(kind),
                    constraint_label(kind, i18n)
                );
                if ui
                    .add(egui::Button::new(label).min_size(egui::vec2(52.0, 32.0)))
                    .clicked()
                    && let Some(c) = crate::sketch_ctrl::build_manual_constraint(kind, selected)
                {
                    act = SketchUiAction::AddConstraint(c);
                }
            }
            if applicable.is_empty() {
                ui.label(
                    egui::RichText::new(i18n.t("panel.sketch.context_none"))
                        .size(11.5)
                        .color(LIGHT_CAD.muted),
                );
            }
            if !existing.is_empty() {
                ui.separator();
                ui.label(
                    egui::RichText::new(i18n.t("panel.sketch.context_existing"))
                        .size(11.5)
                        .color(LIGHT_CAD.muted),
                );
                for c in existing {
                    let mut text = egui::RichText::new(crate::sketch_ctrl::constraint_glyph(
                        constraint_kind(c),
                    ));
                    if !c.is_enabled() {
                        text = text.strikethrough().weak();
                    }
                    if ui
                        .add(egui::Button::new(text).min_size(egui::vec2(30.0, 28.0)))
                        .on_hover_text(crate::sketch_ctrl::constraint_summary(c, i18n, self.unit))
                        .clicked()
                    {
                        self.constraint_popup = Some(c.id().to_owned());
                    }
                }
            }
        });
        act
    }
}

/// 符號要不要畫（依顯示模式；尺寸、衝突與開著小窗的那條一律畫）。
pub fn badge_visible(
    mode: SymbolMode,
    badge: &crate::sketch_ctrl::ConstraintBadge,
    selected: &[String],
    conflict: &[String],
    popup: Option<&str>,
) -> bool {
    if badge.dimension
        || conflict.contains(&badge.constraint_id)
        || popup == Some(badge.constraint_id.as_str())
    {
        return true;
    }
    match mode {
        SymbolMode::All => true,
        SymbolMode::Hidden => false,
        SymbolMode::Selected => badge.entities.iter().any(|e| selected.contains(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i18n() -> I18n {
        I18n::with_external_dir("zh-TW", None)
    }

    fn line(id: &str, a: [f64; 2], b: [f64; 2]) -> SketchEntity {
        SketchEntity::Line {
            id: id.into(),
            a,
            b,
        }
    }

    fn two_segments() -> (Vec<SketchEntity>, Vec<SketchConstraint>) {
        let pr = |e: &str, p: EndPoint| PointRef {
            entity: e.into(),
            point: p,
        };
        let dist = |id: &str, a, b, v| SketchConstraint::Distance {
            id: id.into(),
            a,
            b,
            value: v,
            enabled: true,
            reference: false,
            axis: DimAxis::Aligned,
        };
        (
            vec![
                line("e_1", [0.0, 0.0], [62.0, 0.0]),
                line("e_2", [62.0, 0.0], [120.0, 0.0]),
            ],
            vec![
                SketchConstraint::Coincident {
                    enabled: true,
                    id: "c_1".into(),
                    a: pr("e_1", EndPoint::End),
                    b: pr("e_2", EndPoint::Start),
                },
                SketchConstraint::Horizontal {
                    enabled: true,
                    id: "c_2".into(),
                    line: "e_1".into(),
                },
                SketchConstraint::Horizontal {
                    enabled: true,
                    id: "c_3".into(),
                    line: "e_2".into(),
                },
                dist(
                    "d_total",
                    pr("e_1", EndPoint::Start),
                    pr("e_2", EndPoint::End),
                    120.0,
                ),
                dist(
                    "d_left",
                    pr("e_1", EndPoint::Start),
                    pr("e_1", EndPoint::End),
                    62.0,
                ),
            ],
        )
    }

    fn session() -> SketchSession {
        let mut ss = SketchSession::enter("s".into(), 5.0, true);
        ss.set_tool(SketchTool::Dimension);
        ss
    }

    #[test]
    fn click_line_body_measures_length_and_detects_conflict() {
        let (ents, cons) = two_segments();
        let mut ss = session();
        ss.dim_click(&ents, &cons, [90.0, 0.0], 1.0, &i18n());
        let pd = ss.pending_dim.as_ref().expect("線長");
        assert_eq!(pd.buf, "58");
        assert_eq!(pd.line.as_deref(), Some("e_2"));
        let partners = pd.conflict.as_ref().expect("右段已被總寬與左段決定");
        assert_eq!(
            preferred_partner(partners, &cons).map(String::as_str),
            Some("d_left")
        );
        assert_eq!(
            short_name(cons.iter().find(|c| c.id() == "d_left").unwrap(), &i18n(), geom::LengthUnit::Mm),
            format!("{} 62", i18n().t("panel.sketch.constraint_distance"))
        );
    }

    #[test]
    fn two_points_then_tab_cycles_axis() {
        let ents = vec![line("e_1", [0.0, 0.0], [30.0, 40.0])];
        let mut ss = session();
        assert!(matches!(
            ss.dim_click(&ents, &[], [0.0, 0.0], 1.0, &i18n()),
            SketchClickAction::Msg(_)
        ));
        assert!(ss.dim_first.is_some());
        ss.dim_click(&ents, &[], [30.0, 40.0], 1.0, &i18n());
        assert_eq!(ss.pending_dim.as_ref().unwrap().buf, "50");
        ss.dim_cycle_axis(&ents, &[]);
        assert_eq!(ss.pending_dim.as_ref().unwrap().buf, "30");
        ss.dim_cycle_axis(&ents, &[]);
        assert_eq!(ss.pending_dim.as_ref().unwrap().buf, "40");
        ss.dim_cycle_axis(&ents, &[]);
        assert_eq!(ss.pending_dim.as_ref().unwrap().buf, "50");
        // 水平線量不出垂直距：直接跳過。
        let flat = vec![line("e_1", [0.0, 0.0], [30.0, 0.0])];
        let mut ss = session();
        ss.dim_click(&flat, &[], [15.0, 0.0], 1.0, &i18n());
        ss.dim_cycle_axis(&flat, &[]);
        ss.dim_cycle_axis(&flat, &[]);
        assert_eq!(ss.pending_dim.as_ref().unwrap().buf, "30");
    }

    #[test]
    fn second_line_turns_length_into_angle_and_circle_is_diameter() {
        let ents = vec![
            line("e_1", [0.0, 0.0], [40.0, 0.0]),
            line("e_2", [0.0, 10.0], [0.0, 50.0]),
            SketchEntity::Circle {
                id: "e_3".into(),
                c: [100.0, 100.0],
                r: 8.0,
            },
        ];
        let mut ss = session();
        ss.dim_click(&ents, &[], [20.0, 0.0], 1.0, &i18n());
        ss.dim_click(&ents, &[], [0.0, 30.0], 1.0, &i18n());
        let pd = ss.pending_dim.as_ref().unwrap();
        assert!(matches!(pd.constraint, SketchConstraint::Angle { .. }));
        assert_eq!(pd.buf, "90.00");
        ss.dim_click(&ents, &[], [108.0, 100.0], 1.0, &i18n());
        let pd = ss.pending_dim.as_ref().unwrap();
        assert!(pd.diameter);
        assert_eq!(pd.buf, "16");
        let mut pd = pd.clone();
        pd.buf = "20".into();
        assert_eq!(ss.pending_value(&pd), Some(10.0));
    }

    #[test]
    fn esc_clears_pending_first() {
        let (ents, cons) = two_segments();
        let mut ss = session();
        ss.dim_click(&ents, &cons, [90.0, 0.0], 1.0, &i18n());
        assert!(ss.cancel_step());
        assert!(ss.pending_dim.is_none());
        assert_eq!(ss.tool, SketchTool::Dimension);
        assert!(ss.cancel_step());
        assert_eq!(ss.tool, SketchTool::Select);
    }

    #[test]
    fn diag_colors_conflicts_red() {
        let (ents, mut cons) = two_segments();
        let mut ss = session();
        ss.refresh_diag(&ents, &cons);
        assert_eq!(ss.diagnosis().unwrap().dof, 0);
        assert!(
            ss.entity_states(&cons)
                .values()
                .all(|s| *s == EntityState::Fixed)
        );
        cons.push(SketchConstraint::Distance {
            id: "d_bad".into(),
            a: PointRef {
                entity: "e_2".into(),
                point: EndPoint::Start,
            },
            b: PointRef {
                entity: "e_2".into(),
                point: EndPoint::End,
            },
            value: 85.0,
            enabled: true,
            reference: false,
            axis: DimAxis::Aligned,
        });
        ss.refresh_diag(&ents, &cons);
        let red = ss.conflict_constraint_ids();
        assert!(
            red.contains(&"d_bad".to_string()) && red.contains(&"d_left".to_string()),
            "{red:?}"
        );
        assert_eq!(
            ss.entity_states(&cons).get("e_2"),
            Some(&EntityState::Conflict)
        );
    }
}
