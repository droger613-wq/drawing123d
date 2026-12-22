//! 剖面平面：三個世界座標平面，加上點選或輸入角度決定的任意平面。

use super::SectionSketch;
use crate::arrange_ctrl::{Arrange, ArrangeCtx};
use crate::panels::hint_text;
use egui::Ui;
use glam::{DMat3, DMat4, DVec3, Vec3};
use i18n::I18n;
use meshfit::pick_plane;
use ui_kit::num_field_value;
use viewport::subpick::frame_from_face;

const TILT_RANGE: std::ops::RangeInclusive<f64> = -180.0..=180.0;
/// 點選一個面後先往內切多深（mm）：剛好貼著面切不到輪廓。薄件最多取厚度的一成。
const PICK_DEPTH: f64 = 1.0;

/// 剖面平面。三個軸向平面的朝向與新增草圖時的水平／正面／側面相同。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Plane {
    Xy,
    Xz,
    Yz,
    /// 任意角度，朝向在 [`Tilted`]。
    Custom,
}

/// 平面選項：（平面、名稱 key），顯示時才翻譯。
const PLANES: [(Plane, &str); 4] = [
    (Plane::Xy, "panel.mesh.section_plane_xy"),
    (Plane::Xz, "panel.mesh.section_plane_xz"),
    (Plane::Yz, "panel.mesh.section_plane_yz"),
    (Plane::Custom, "panel.mesh.section_plane_custom"),
];

impl Plane {
    /// 位置、範圍等「每個平面各一份」的資料用哪一格；軸向平面就是它沿著移動的世界軸。
    pub(super) fn slot(self) -> usize {
        match self {
            Plane::Yz => 0,
            Plane::Xz => 1,
            Plane::Xy => 2,
            Plane::Custom => 3,
        }
    }

    /// 位置欄位顯示的名稱。
    pub(super) fn position_name(self, i18n: &I18n) -> &str {
        match self {
            Plane::Yz => "X",
            Plane::Xz => "Y",
            Plane::Xy => "Z",
            Plane::Custom => i18n.t("panel.mesh.section_depth"),
        }
    }
}

fn axes_from_normal(normal: Vec3) -> DMat3 {
    DMat3::from_mat4(DMat4::from_cols_array(&frame_from_face(Vec3::ZERO, normal)))
}

/// 任意平面：通過 `point`、朝向由點到的面加上兩個傾斜角決定。
pub(super) struct Tilted {
    point: DVec3,
    /// 傾斜前的平面軸向，第三欄是法向。
    base: DMat3,
    /// 繞平面自己的橫軸與直軸傾斜的角度（度）。
    pub(super) tilt: [f64; 2],
    /// 朝向每改一次就加一，判斷要不要重切。
    pub(super) rev: u32,
}

impl Tilted {
    pub(super) fn new(center: DVec3) -> Self {
        Self { point: center, base: axes_from_normal(Vec3::Z), tilt: [0.0; 2], rev: 0 }
    }

    fn axes(&self) -> DMat3 {
        let [x, y] = self.tilt.map(f64::to_radians);
        self.base * DMat3::from_rotation_x(x) * DMat3::from_rotation_y(y)
    }
}

impl SectionSketch {
    /// 平面在位置 `pos` 時的世界矩陣；原點在網格中心的投影，進草圖時鏡頭會對著網格。
    pub(super) fn frame_at(&self, pos: f64) -> DMat4 {
        let center = (self.lo + self.hi) * 0.5;
        let (axes, origin) = match self.plane {
            Plane::Custom => {
                let axes = self.tilted.axes();
                // 深度往法向的反方向（材料內部）算
                let target = self.tilted.point - axes.z_axis * pos;
                (axes, center - axes.z_axis * axes.z_axis.dot(center - target))
            }
            plane => {
                let normal = match plane {
                    Plane::Xz => Vec3::NEG_Y,
                    Plane::Yz => Vec3::X,
                    _ => Vec3::Z,
                };
                let mut origin = center;
                origin[plane.slot()] = pos;
                (axes_from_normal(normal), origin)
            }
        };
        let mut m = DMat4::from_mat3(axes);
        m.w_axis = origin.extend(1.0);
        m
    }

    /// 任意平面的朝向變了：重算可移動範圍，位置夾回範圍內。
    pub(super) fn custom_changed(&mut self) {
        let normal = self.tilted.axes().z_axis;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in self.mesh.positions.chunks_exact(3) {
            let w = self.world.transform_point3(DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])));
            let depth = normal.dot(self.tilted.point - w);
            lo = lo.min(depth);
            hi = hi.max(depth);
        }
        let slot = Plane::Custom.slot();
        self.range[slot] = (lo, hi);
        self.pos[slot] = self.pos[slot].clamp(lo, hi);
        self.loft.reset_slot(slot, lo, hi);
        self.tilted.rev = self.tilted.rev.wrapping_add(1);
    }

    /// 選「任意角度」時，用點到的面當切面，並先往內切一點。沒點到網格時不變。
    pub(super) fn pick(&mut self, orig: Vec3, dir: Vec3) -> bool {
        if self.plane != Plane::Custom {
            return false;
        }
        let ray = [orig, dir].map(|v| v.as_dvec3().to_array());
        let Some(hit) = pick_plane(&self.mesh, &self.world.to_cols_array(), ray[0], ray[1]) else { return false };
        self.tilted.point = DVec3::from_array(hit.point);
        self.tilted.base = axes_from_normal(DVec3::from_array(hit.normal).as_vec3());
        self.tilted.tilt = [0.0; 2];
        self.custom_changed();
        let slot = Plane::Custom.slot();
        let (lo, hi) = self.range[slot];
        self.pos[slot] = PICK_DEPTH.min(hi * 0.1).clamp(lo, hi);
        true
    }

    /// 等著使用者在網格上點面。
    pub(crate) fn picks_face(&self) -> bool {
        self.plane == Plane::Custom
    }

    pub(super) fn plane_ui(&mut self, ui: &mut Ui, i18n: &I18n, width: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(width);
            ui.label(i18n.t("panel.mesh.section_plane"));
            for (plane, label) in PLANES {
                ui.radio_value(&mut self.plane, plane, i18n.t(label));
            }
        });
        if self.plane != Plane::Custom {
            return;
        }
        ui.scope(|ui| {
            ui.set_max_width(width);
            hint_text(ui, i18n.t("panel.mesh.section_pick_hint"));
        });
        let mut tilt = self.tilted.tilt;
        ui.horizontal(|ui| {
            for (i, key) in ["panel.mesh.section_tilt_x", "panel.mesh.section_tilt_y"].into_iter().enumerate() {
                ui.label(i18n.t(key)).on_hover_text(i18n.t("panel.mesh.section_tilt_tip"));
                if let (Some(v), _) = num_field_value(ui, ("section_tilt", i), tilt[i], TILT_RANGE, 2, "°", 64.0) {
                    tilt[i] = v;
                }
            }
        });
        if tilt != self.tilted.tilt {
            self.tilted.tilt = tilt;
            self.custom_changed();
        }
    }
}

impl ArrangeCtx<'_> {
    /// 剖面重建選「任意角度」時，點網格上的面決定切面。
    pub(crate) fn section_click(&mut self, orig: Vec3, dir: Vec3) {
        if let Some(Arrange::Mesh(t)) = &mut *self.arrange
            && let Some(s) = t.active_section_mut()
        {
            s.pick(orig, dir);
        }
    }
}
