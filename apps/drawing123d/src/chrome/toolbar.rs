//! 上方分類工具列、右側視角控制列與右下角吸附欄位。

use super::catalog::{Category, INTERACT_CAT};
use super::{TOOLBAR_HEIGHT, NAVBAR_TOP_OFFSET, SNAP_FIELDS_RESERVE, NAVBAR_MIN_HEIGHT, Act, ChromeCtx, ChromeExit, Menu, ShotDialog, SHOT_MIN, SHOT_MAX, floating_frame, group_separator};
use egui::Color32;
use egui::Context;
use egui::Frame;
use egui::Id;
use egui::Margin;
use egui::Order;
use egui::Pos2;
use egui::Rect;
use egui::Stroke;
use egui::Ui;
use egui::pos2;
use egui::vec2;
use ui_kit::icons::Icons;
use ui_kit::icons::Tile;
use ui_kit::icons::icon_button;
use ui_kit::icons::tool_tile;
use ui_kit::num_field_length;
use ui_kit::num_field_unit;
use viewport_egui::NavMode;

fn vertical_gradient(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
}


/// 工具列 closure 內要用的標籤/提示/狀態預取（見 toolbar_labels）。
struct ToolbarLabels {
    anim_label: String,
    anim_tip: String,
    anim_open: bool,
    anim_enabled: bool,
    anim_locked: bool,
    blocked_tip: String,
    ai_label: String,
    ai_tip: String,
    ai_open: bool,
    file_label: String,
    file_tip: String,
    file_open: bool,
    undo_label: String,
    undo_tip: String,
    can_undo: bool,
    redo_label: String,
    redo_tip: String,
    can_redo: bool,
    help_label: String,
    help_tip: String,
    help_open: bool,
    update_label: String,
    update_tip: String,
    flyout_id: Option<&'static str>,
    cat_texts: Vec<(String, String)>,
}

/// 工具列一幀內的點選結果，closure 結束後由 toolbar_ui 統一處理。
#[derive(Default)]
struct ToolbarClicks {
    fired: Option<(Act, Rect)>,
    hovered_cat: Option<(&'static str, Rect)>,
    cat_clicked: Option<(&'static str, Rect)>,
    file_clicked: Option<Rect>,
    update_clicked: bool,
}

/// 工具列 begin/finish 之間交接的狀態（adapter 只負責傳遞與 flush）。
pub(crate) struct ToolbarPhase {
    icons: Icons,
    cats: Vec<Category>,
    fired: Option<(Act, Rect)>,
    file_clicked: Option<Rect>,
}

fn toolbar_tile<'a>(icon: &'a str, label: &'a str, caret: bool, active: bool, enabled: bool) -> Tile<'a> {
    Tile {
        icon,
        label,
        caret,
        active,
        enabled,
        icon_size: 32.0,
        min_width: 50.0,
        font_size: 12.0,
    }
}

impl ChromeCtx<'_> {
    /// 工具列前段：分類目錄、面板磚、flyout 開合判定。
    // （上方工具列只畫 catalog 清單並回報點選的原則不變。）
    /// adapter 在 begin/finish 之間 flush 出口，語言切換才會
    /// 反映到同一幀的 flyout 標籤（與原逐行執行相同）。
    pub(crate) fn toolbar_begin(&mut self, ui: &mut Ui) -> ToolbarPhase {
        let ctx = ui.ctx().clone();
        let icons = self.state.icons(&ctx);
        let cats = self.categories();
        let now = ctx.input(|i| i.time);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let labels = self.toolbar_labels(&cats);
        let mut clicks = ToolbarClicks::default();
        self.toolbar_panel_ui(ui, &icons, &cats, &labels, &mut clicks);
        self.toolbar_flyout_click(clicks.cat_clicked, pointer, clicks.update_clicked);
        self.toolbar_flyout_hover(&ctx, now, pointer, clicks.hovered_cat);
        ToolbarPhase {
            icons,
            cats,
            fired: clicks.fired,
            file_clicked: clicks.file_clicked,
        }
    }

    /// 工具列後段：flyout 子工具、檔案選單切換、點到的 Act 出口。
    pub(crate) fn toolbar_finish(&mut self, ctx: &Context, phase: ToolbarPhase) {
        let ToolbarPhase {
            icons,
            cats,
            mut fired,
            file_clicked,
        } = phase;
        self.toolbar_flyout_ui(ctx, &icons, &cats, &mut fired);
        if let Some(r) = file_clicked {
            self.state.flyout = None;
            self.state.flyout_pinned = false;
            self.toggle_menu(Menu::File, r.left_bottom() + vec2(0.0, 4.0));
        }
        if let Some((act, rect)) = fired {
            self.state.flyout = None;
            self.state.flyout_pinned = false;
            self.exits.push(ChromeExit::RunAct { act, anchor: rect });
        }
    }

    fn toolbar_labels(&self, cats: &[Category]) -> ToolbarLabels {
        // language_menu_ui(&mut self) 在工具列 closure 內，closure 會可變借用 self；
        // 先把 closure 內要用的標籤/提示/狀態全部取出，避免與 self.tr 等
        // 不可變借用衝突（E0502）。先前只取 AI 磚不夠，closure 仍借用 self。
        let ai_label = self.tr("tool.ai.label").to_owned();
        let ai_tip = self.tr("tool.ai.tip").to_owned();
        let ai_open = self.core.ai_open;
        let anim_label = self.tr("tool.animation.label").to_owned();
        let anim_tip = self.tr("tool.animation.tip").to_owned();
        let anim_open = self.core.anim_mode;
        let anim_locked = self.core.anim_locked;
        let blocked_tip = self.tr("tool.animation.blocked_tip").to_owned();
        let anim_enabled = !self.core.part_editing && !self.core.shared_hole_editing;
        let file_label = self.tr("menu.file.label").to_owned();
        let file_tip = self.tr("menu.file.tip").to_owned();
        let file_open = matches!(self.state.menu, Some((Menu::File, ..)));
        let undo_label = self.tr("menu.edit.undo").to_owned();
        let undo_tip = self.tip("tool.undo.tip", Act::Undo);
        let can_undo = self.core.can_undo;
        let redo_label = self.tr("menu.edit.redo").to_owned();
        let redo_tip = self.tip("tool.redo.tip", Act::Redo);
        let can_redo = self.core.can_redo;
        let help_label = self.tr("tool.help.label").to_owned();
        let help_tip = self.tr("tool.help.tip").to_owned();
        let help_open = self.state.help_open;
        let update_label = self.tr("tool.update.label").to_owned();
        let update_tip = self.tr("tool.update.tip").to_owned();
        let flyout_id = self.state.flyout.map(|(id, _)| id);
        let cat_texts: Vec<(String, String)> = cats
            .iter()
            .map(|c| {
                let tip = match c.tools.as_slice() {
                    [only] => self.tip(c.tip, only.act),
                    _ => self.tr(c.tip).to_owned(),
                };
                (self.tr(c.label).to_owned(), tip)
            })
            .collect();
        ToolbarLabels {
            anim_label,
            anim_tip,
            anim_open,
            anim_enabled,
            anim_locked,
            blocked_tip,
            ai_label,
            ai_tip,
            ai_open,
            file_label,
            file_tip,
            file_open,
            undo_label,
            undo_tip,
            can_undo,
            redo_label,
            redo_tip,
            can_redo,
            help_label,
            help_tip,
            help_open,
            update_label,
            update_tip,
            flyout_id,
            cat_texts,
        }
    }

    // 面板 closure 只畫磚並記錄點選；動作等 closure 結束、借用釋放後才執行。
    fn toolbar_panel_ui(&mut self, ui: &mut Ui, icons: &Icons, cats: &[Category], labels: &ToolbarLabels, clicks: &mut ToolbarClicks) {
        let frame = Frame::NONE.inner_margin(Margin::symmetric(8, 3));
        egui::Panel::top("toolbar")
            .exact_size(TOOLBAR_HEIGHT)
            .frame(frame)
            .show(ui, |ui| {
                let bg = ui.max_rect().expand2(vec2(8.0, 3.0));
                vertical_gradient(
                    ui,
                    bg,
                    Color32::from_rgb(253, 254, 254),
                    Color32::from_rgb(228, 234, 241),
                );
                ui.painter().line_segment(
                    [bg.left_bottom(), bg.right_bottom()],
                    Stroke::new(1.0, Color32::from_rgb(170, 182, 196)),
                );

                egui::ScrollArea::horizontal()
                    .id_salt("toolbar_scroll")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let h = 54.0;
                            let (logo, _) =
                                ui.allocate_exact_size(vec2(36.0, h), egui::Sense::hover());
                            icons.paint(
                                ui,
                                Rect::from_center_size(logo.center(), vec2(30.0, 30.0)),
                                "logo",
                                1.0,
                            );
                            ui.add_space(6.0);

                            self.toolbar_file_tiles(ui, icons, labels, clicks);
                            self.toolbar_cat_tiles(ui, icons, cats, labels, clicks);
                            self.toolbar_right_tiles(ui, icons, cats, labels, clicks);
                        });
                    });
            });
    }

    fn toolbar_file_tiles(&mut self, ui: &mut Ui, icons: &Icons, labels: &ToolbarLabels, clicks: &mut ToolbarClicks) {
        let h = 54.0;
        let r = tool_tile(
            ui,
            &icons,
            toolbar_tile("file", &labels.file_label, true, labels.file_open, true),
        )
        .on_hover_text(&labels.file_tip);
        if r.clicked() {
            clicks.file_clicked = Some(r.rect);
        }
        let r = tool_tile(
            ui,
            &icons,
            toolbar_tile(
                "undo",
                &labels.undo_label,
                false,
                false,
                labels.can_undo,
            ),
        )
        .on_hover_text(&labels.undo_tip);
        if r.clicked() {
            clicks.fired = Some((Act::Undo, r.rect));
        }
        let r = tool_tile(
            ui,
            &icons,
            toolbar_tile(
                "redo",
                &labels.redo_label,
                false,
                false,
                labels.can_redo,
            ),
        )
        .on_hover_text(&labels.redo_tip);
        if r.clicked() {
            clicks.fired = Some((Act::Redo, r.rect));
        }
        group_separator(ui, h);
    }

    fn toolbar_cat_tiles(&mut self, ui: &mut Ui, icons: &Icons, cats: &[Category], labels: &ToolbarLabels, clicks: &mut ToolbarClicks) {
        let h = 54.0;
        for (c, texts) in cats.iter().zip(&labels.cat_texts).filter(|(c, _)| c.id != INTERACT_CAT) {
            self.toolbar_cat_tile(ui, icons, c, texts, labels, clicks);
        }
        group_separator(ui, h);
    }

    fn toolbar_cat_tile(
        &self,
        ui: &mut Ui,
        icons: &Icons,
        c: &Category,
        (cat_label, cat_tip): &(String, String),
        labels: &ToolbarLabels,
        clicks: &mut ToolbarClicks,
    ) {
        // 「互動」只有一個工具時也展開子選單，之後的功能會加在裡面
        let single = c.tools.len() == 1 && c.id != INTERACT_CAT;
        let active = c.shows_active && c.tools.iter().any(|t| t.active);
        let open = labels.flyout_id == Some(c.id);
        // 動畫模式：整類都不能用才灰顯分類；平常多工具分類一律可展開
        let enabled = if labels.anim_locked {
            c.tools.iter().any(|t| t.enabled)
        } else {
            !single || c.tools[0].enabled
        };
        let mut r = tool_tile(
            ui,
            &icons,
            toolbar_tile(
                c.icon,
                cat_label,
                !single,
                active || open,
                enabled,
            ),
        );
        if labels.anim_locked && !enabled {
            r.on_hover_text(&labels.blocked_tip);
        } else if single {
            r = r.on_hover_text(cat_tip);
            if r.clicked() {
                clicks.fired = Some((c.tools[0].act, r.rect));
            }
        } else if r.clicked() {
            // 點按分類：釘住子選單（觸控點一下停住、再點收起）
            clicks.cat_clicked = Some((c.id, r.rect));
        } else if r.hovered() {
            clicks.hovered_cat = Some((c.id, r.rect));
        }
    }

    fn toolbar_right_tiles(&mut self, ui: &mut Ui, icons: &Icons, cats: &[Category], labels: &ToolbarLabels, clicks: &mut ToolbarClicks) {
        let h = 54.0;
        let r = tool_tile(
            ui,
            &icons,
            toolbar_tile(
                "help",
                &labels.help_label,
                false,
                labels.help_open,
                true,
            ),
        )
        .on_hover_text(&labels.help_tip);
        if r.clicked() {
            clicks.fired = Some((Act::Help, r.rect));
        }
        // 語系與介面模式上下疊放：並排會把右側按鈕擠出畫面
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| self.language_menu_ui(ui));
            self.profile_menu_ui(ui);
        });
        if ui
            .add_sized([64.0, h], egui::Button::new(&labels.update_label))
            .on_hover_text(&labels.update_tip)
            .clicked()
        {
            clicks.update_clicked = true;
        }
        // 「AI 畫圖」放在工具列右段，避免按物件樹時誤按（0.33.5）
        let r = tool_tile(
            ui,
            &icons,
            toolbar_tile("ai-draw", &labels.ai_label, false, labels.ai_open, !labels.anim_locked),
        )
        .on_hover_text(if labels.anim_locked {
            &labels.blocked_tip
        } else {
            &labels.ai_tip
        });
        if r.clicked() {
            clicks.fired = Some((Act::AiPanel, r.rect));
        }
        let r = tool_tile(
            ui,
            &icons,
            toolbar_tile("motion", &labels.anim_label, false, labels.anim_open, labels.anim_enabled),
        )
        .on_hover_text(&labels.anim_tip);
        if r.clicked() {
            clicks.fired = Some((Act::Animation, r.rect));
        }
        for (c, texts) in cats.iter().zip(&labels.cat_texts).filter(|(c, _)| c.id == INTERACT_CAT) {
            self.toolbar_cat_tile(ui, icons, c, texts, labels, clicks);
        }
    }

    // flyout 開合：點按釘住、hover 展開、移出延遲 0.28 秒收起；三段順序不可換。
    fn toolbar_flyout_click(&mut self, cat_clicked: Option<(&'static str, Rect)>, pointer: Option<Pos2>, update_clicked: bool) {
        if update_clicked {
            self.exits.push(ChromeExit::StartUpdateCheck);
        }
        // 點按分類：釘住子選單（觸控點一下停住、再點一次收起；已釘住時點同一分類收起，
        // 點另一分類改釘那一個；只處理點按，不動 hover 的行為）
        if let Some((id, rect)) = cat_clicked {
            if self.state.flyout.is_some_and(|(fid, _)| fid == id) && self.state.flyout_pinned {
                self.state.flyout = None;
                self.state.flyout_pinned = false;
                self.state.flyout_close_at = None;
                self.state.flyout_hover_blocked = Some((id, rect));
            } else {
                self.state.flyout = Some((id, rect));
                self.state.flyout_pinned = true;
                self.state.flyout_close_at = None;
                self.state.flyout_rect = None;
                self.state.flyout_hover_blocked = None;
                self.state.menu = None;
            }
        }

        // 點按收起後，指標還停在該按鈕上時不再因 hover 重新展開；移出按鈕（或觸控放開）後解除
        if let Some((_, r)) = self.state.flyout_hover_blocked {
            if pointer.is_none_or(|p| !r.expand(3.0).contains(p)) {
                self.state.flyout_hover_blocked = None;
            }
        }
    }

    fn toolbar_flyout_hover(&mut self, ctx: &Context, now: f64, pointer: Option<Pos2>, hovered_cat: Option<(&'static str, Rect)>) {
        if self.state.flyout_pinned {
            // 釘住的子選單：hover 移出不收起；點選單外面或按 Esc 才關
            if let Some((_, cat_rect)) = self.state.flyout {
                let clicked_outside = ctx.input(|i| {
                    i.pointer.any_click()
                        && i.pointer.interact_pos().is_some_and(|p| {
                            !cat_rect.expand(3.0).contains(p)
                                && !self
                                    .state
                                    .flyout_rect
                                    .is_some_and(|r| r.expand(4.0).contains(p))
                        })
                });
                let escaped = ctx.input(|i| i.key_pressed(egui::Key::Escape));
                if clicked_outside || escaped {
                    self.state.flyout = None;
                    self.state.flyout_pinned = false;
                    self.state.flyout_close_at = None;
                }
            } else {
                self.state.flyout_pinned = false;
            }
        } else if let Some(h) = hovered_cat {
            // 停留展開子工具列；點按收起後還停在按鈕上時，不立刻因 hover 重新展開
            let blocked = self.state.flyout_hover_blocked.is_some_and(|(id, r)| {
                id == h.0 && pointer.is_some_and(|p| r.expand(3.0).contains(p))
            });
            if !blocked {
                if self.state.flyout.is_none_or(|(id, _)| id != h.0) {
                    self.state.flyout_rect = None;
                    self.state.menu = None;
                }
                self.state.flyout = Some(h);
                self.state.flyout_close_at = None;
            }
        } else if let Some((_, cat_rect)) = self.state.flyout {
            // 沒釘住時：移出按鈕與子工具列 0.28 秒後收起
            let inside = pointer.is_some_and(|p| {
                cat_rect.expand(3.0).contains(p)
                    || self
                        .state
                        .flyout_rect
                        .is_some_and(|r| r.expand(4.0).contains(p))
            });
            if inside {
                self.state.flyout_close_at = None;
            } else {
                let at = *self.state.flyout_close_at.get_or_insert(now + 0.28);
                if now >= at {
                    self.state.flyout = None;
                    self.state.flyout_close_at = None;
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
                }
            }
        }
    }

    fn toolbar_flyout_ui(&mut self, ctx: &Context, icons: &Icons, cats: &[Category], fired: &mut Option<(Act, Rect)>) {
        if let Some((id, cat_rect)) = self.state.flyout
            && let Some(c) = cats.iter().find(|c| c.id == id)
        {
            let shown = egui::Area::new(Id::unique(("flyout", id)))
                .order(Order::Foreground)
                .fixed_pos(pos2(cat_rect.left(), cat_rect.bottom() + 4.0))
                .constrain(true)
                .show(&ctx, |ui| {
                    floating_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for t in &c.tools {
                                if t.sep_before {
                                    group_separator(ui, 54.0);
                                }
                                let r = tool_tile(
                                    ui,
                                    &icons,
                                    Tile {
                                        icon: t.icon,
                                        label: self.tr(t.label),
                                        caret: false,
                                        active: t.active,
                                        enabled: t.enabled,
                                        icon_size: 32.0,
                                        min_width: 54.0,
                                        font_size: 12.0,
                                    },
                                )
                                .on_hover_text(self.tip(t.tip, t.act));
                                if r.clicked() {
                                    // 顏色選單要出現在分類按鈕下方
                                    *fired = Some((t.act, cat_rect));
                                }
                            }
                        });
                    });
                });
            self.state.flyout_rect = Some(shown.response.rect);
        }
    }


    pub(crate) fn navbar_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let now = ctx.input(|i| i.time);
        // 矮視窗時右側列改為可捲動：高度上限 ＝ 畫面高度扣掉頂部偏移與右下吸附欄位的空間，
        // 避免兩者重疊而蓋住按鈕（視窗夠高時內容不超過上限，外觀與原來相同）。
        let max_h =
            (stage.height() - NAVBAR_TOP_OFFSET - SNAP_FIELDS_RESERVE).max(NAVBAR_MIN_HEIGHT);
        egui::Area::new(Id::unique("navbar"))
            .order(Order::Middle)
            .fixed_pos(pos2(stage.right() - 56.0, stage.top() + NAVBAR_TOP_OFFSET))
            .show(ctx, |ui| {
                floating_frame().show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(max_h)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for (mode, icon, tip) in [
                                (NavMode::Pan, "pan", "tool.nav_pan.tip"),
                                (NavMode::Orbit, "orbit", "tool.nav_orbit.tip"),
                                (NavMode::Zoom, "zoom", "tool.nav_zoom.tip"),
                            ] {
                                if icon_button(ui, icons, icon, self.state.nav == Some(mode))
                                    .on_hover_text(self.tr(tip))
                                    .clicked()
                                {
                                    self.state.nav =
                                        (self.state.nav != Some(mode)).then_some(mode);
                                }
                            }
                            if icon_button(ui, icons, "fit", false)
                                .on_hover_text(self.fit_tip())
                                .clicked()
                            {
                                self.exits.push(ChromeExit::FitAll { now });
                                ctx.request_repaint();
                            }
                            let r = icon_button(
                                ui,
                                icons,
                                "display",
                                matches!(self.state.menu, Some((Menu::Display, ..))),
                            )
                            .on_hover_text(self.tr("tool.display.tip"));
                            if r.clicked() {
                                self.toggle_menu(
                                    Menu::Display,
                                    r.rect.left_top() + vec2(-232.0, 0.0),
                                );
                            }
                            let r = icon_button(
                                ui,
                                icons,
                                "visibility",
                                matches!(self.state.menu, Some((Menu::Visibility, ..))),
                            )
                            .on_hover_text(self.tr("tool.visibility.tip"));
                            if r.clicked() {
                                self.toggle_menu(
                                    Menu::Visibility,
                                    r.rect.left_top() + vec2(-232.0, 0.0),
                                );
                            }
                            if icon_button(ui, icons, "grid", self.core.show_grid)
                                .on_hover_text(self.tr("tool.grid.tip"))
                                .clicked()
                            {
                                // 渲染預覽背景跟著格線：隱藏＝全白，顯示＝環境天空地板
                                self.exits.push(ChromeExit::ToggleGrid);
                            }
                            if icon_button(ui, icons, "screenshot", false)
                                .on_hover_text(self.tr("tool.screenshot.tip"))
                                .clicked()
                            {
                                self.open_shot_dialog(ctx, stage);
                            }
                            if icon_button(ui, icons, "snapon", self.core.snap_enabled)
                                .on_hover_text(self.tr("tool.snapon.tip"))
                                .clicked()
                            {
                                self.exits.push(ChromeExit::ToggleSnapEnabled);
                            }
                        });
                });
            });
    }

    /// 開截圖對話框，預設尺寸是 3D 畫面目前的大小。
    pub(super) fn open_shot_dialog(&mut self, ctx: &Context, stage: Rect) {
        self.state.menu = None;
        let ppp = ctx.pixels_per_point();
        let px = |v: f32| ((v * ppp).round() as u32).clamp(SHOT_MIN, SHOT_MAX);
        let current = (px(stage.width()), px(stage.height()));
        self.state.shot_dialog = Some(ShotDialog {
            width: current.0,
            height: current.1,
            current,
            keep_aspect: true,
            cpu: false,
            spp: 16,
            denoise: true,
        });
        ctx.request_repaint();
    }

    // 右下角吸附欄位：數值單擊可輸入，與草圖/放置的吸附設定同源。
    pub(crate) fn snap_fields_ui(
        &mut self,
        ctx: &Context,
        stage: Rect,
        grid_buf: &mut String,
        angle_buf: &mut String,
    ) {
        let unit = self.core.unit;
        let grid_label = self.tr("panel.snap.grid").to_owned();
        let angle_label = self.tr("panel.snap.angle").to_owned();
        egui::Area::new(Id::unique("snapfields"))
            .order(Order::Middle)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(stage.right_bottom() - vec2(10.0, 10.0))
            .show(ctx, |ui| {
                floating_frame()
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        if !self.core.snap_enabled {
                            ui.set_opacity(0.5);
                        }
                        // 比照 V16：數值欄位帶外框
                        ui.visuals_mut().widgets.inactive.bg_stroke =
                            Stroke::new(1.0, Color32::from_rgb(159, 176, 195));
                        ui.horizontal(|ui| {
                            let (g, _) = num_field_length(
                                ui,
                                &grid_label,
                                grid_buf,
                                72.0,
                                unit,
                            );
                            if let Some(v) = g
                                && v > 0.0
                            {
                                self.exits.push(ChromeExit::SetSnapGrid(v));
                            }
                            ui.add_space(6.0);
                            let (a, _) = num_field_unit(
                                ui,
                                &angle_label,
                                angle_buf,
                                48.0,
                                "°",
                            );
                            if let Some(v) = a
                                && v > 0.0
                            {
                                self.exits.push(ChromeExit::SetSnapAngle(v));
                            }
                        });
                    });
            });
    }
}
