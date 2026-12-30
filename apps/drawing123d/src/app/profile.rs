//! 介面模式（工業CAD／建築CAD）：偏好讀寫、切換時的收尾與第一次啟動的提示。
//!
//! 模式是每台電腦的操作習慣，不寫進專案檔；同一份檔案在兩種模式
//! 開啟的幾何完全相同，差別只在介面與新文件的預設單位。

use eframe::egui::{self, Align2, Context, Id, Order, RichText, vec2};
use geom::LengthUnit;

use super::settings::{load_saved_unit, load_setting, save_setting};
use super::state::App;
use crate::chrome::floating_frame;

const PROFILE_KEY: &str = "ui_profile";
const HINT_KEY: &str = "ui_profile_hint";

/// 介面模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum UiProfile {
    #[default]
    Industrial,
    Architectural,
}

impl UiProfile {
    pub(crate) const ALL: [Self; 2] = [Self::Industrial, Self::Architectural];

    fn code(self) -> &'static str {
        match self {
            Self::Industrial => "industrial",
            Self::Architectural => "architectural",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.code() == code)
    }

    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::Industrial => "menu.profile.industrial",
            Self::Architectural => "menu.profile.architectural",
        }
    }

    /// 單位偏好的設定鍵。工業CAD模式沿用舊版就有的 `unit`，升級後設定不會不見。
    pub(super) fn unit_key(self) -> &'static str {
        match self {
            Self::Industrial => "unit",
            Self::Architectural => "unit_architectural",
        }
    }

    /// 使用者沒選過單位時的預設。
    fn default_unit(self) -> LengthUnit {
        match self {
            Self::Industrial => LengthUnit::Mm,
            Self::Architectural => LengthUnit::M,
        }
    }

    fn preferred_unit(self) -> LengthUnit {
        load_saved_unit(self).unwrap_or(self.default_unit())
    }
}

/// 第一次啟動提示的狀態。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ProfileHint {
    #[default]
    Hidden,
    /// 要顯示，但還沒畫出來過。
    Pending,
    Showing,
}

impl App {
    /// 啟動時讀回上次的模式與該模式的單位。桌面與網頁共用。
    pub(crate) fn load_profile(&mut self) {
        self.profile = load_setting(PROFILE_KEY)
            .and_then(|c| UiProfile::from_code(&c))
            .unwrap_or_default();
        self.init_default_unit(self.profile.preferred_unit());
        self.reset_side_panels();
        if load_setting(HINT_KEY).is_none() {
            self.profile_hint = ProfileHint::Pending;
        }
    }

    /// 使用者切換模式並記住選擇。
    pub(crate) fn set_profile(&mut self, profile: UiProfile) {
        if profile == self.profile {
            return;
        }
        // 收尾會取消擺放工具，錄到一半的動畫會斷掉，和其他功能一樣先擋下
        if self.anim.recording() {
            self.set_err(self.tr("err.anim.rec_blocked").to_owned());
            return;
        }
        save_setting(PROFILE_KEY, profile.code());
        self.apply_profile(profile, profile.preferred_unit());
    }

    /// 切換本體，不碰設定檔。不走 Command：沒有改文件，不該多一個復原步驟。
    pub(crate) fn apply_profile(&mut self, profile: UiProfile, unit: LengthUnit) {
        self.cancel_active_tools();
        self.profile = profile;
        self.reset_side_panels();
        self.chrome.close_popups();
        self.profile_hint = ProfileHint::Hidden;
        self.default_unit = unit;
        // 已有內容的文件維持原單位；這裡不用 set_display_unit，它會標成未儲存
        if self.doc_is_blank() {
            self.apply_default_unit();
        }
        let name = self.tr(profile.label_key()).to_owned();
        let kept = self.unit();
        let msg = if kept == unit {
            self.tr_args("msg.profile.switched", &[("name", &name)])
        } else {
            self.tr_args("msg.profile.switched_unit_kept", &[("name", &name), ("unit", kept.code())])
        };
        self.set_ok(msg);
    }

    /// 還沒畫過東西的新文件。零件與共用孔編輯中看到的是暫時場景，不算。
    fn doc_is_blank(&self) -> bool {
        self.doc().nodes.is_empty()
            && !self.can_undo()
            && !self.can_redo()
            && self.file.current_file.is_none()
            && self.part_editing().is_none()
            && self.shared_hole_editing().is_none()
    }

    /// 結束進行中的工具、預覽與草圖編輯；選取與已完成的內容不動。
    pub(super) fn cancel_active_tools(&mut self) {
        self.sketch_session = None;
        self.feature_session = None;
        self.feature_preview = None;
        self.pending_verify = None;
        self.arrange = None;
        self.input.armed = None;
        self.cancel_place();
        self.cancel_hole_tool();
        self.cancel_shared_hole_tool();
        self.gizmo.cancel();
        self.gizmo.prompt = None;
        self.gizmo.enabled = false;
        self.gizmo.mode = viewport::gizmo::GizmoMode::Combined;
        self.chrome.nav = None;
        self.anim.physics_brush = None;
        if let Some(path) = self.anim.path.as_mut() {
            path.picking = false;
        }
    }

    /// 第一次啟動的提示：貼在模式選單下方，不擋操作，按「知道了」或切換模式就收起。
    pub(crate) fn profile_hint_ui(&mut self, ctx: &Context) {
        if self.profile_hint == ProfileHint::Hidden {
            return;
        }
        let Some(menu) = self.chrome.profile_menu_rect else {
            return;
        };
        // 真的畫出來才記「看過了」，還沒看到就關掉程式的話下次仍會出現
        if self.profile_hint == ProfileHint::Pending {
            save_setting(HINT_KEY, "shown");
            self.profile_hint = ProfileHint::Showing;
        }
        let mut close = false;
        egui::Area::new(Id::unique("profile_hint"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(menu.right_bottom() + vec2(0.0, 12.0))
            .show(ctx, |ui| {
                floating_frame().inner_margin(12).show(ui, |ui| {
                    ui.set_max_width(260.0);
                    ui.label(RichText::new(self.tr("panel.profile_hint.title")).strong());
                    ui.label(self.tr("panel.profile_hint.body"));
                    ui.add_space(6.0);
                    close = ui.button(self.tr("panel.profile_hint.ok")).clicked();
                });
            });
        if close {
            self.profile_hint = ProfileHint::Hidden;
        }
    }
}

#[cfg(test)]
mod tests;
