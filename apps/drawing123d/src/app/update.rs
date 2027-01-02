//! eframe::App 進入點：每幀組裝順序（poll→對話框→工具列/停靠→材質→視口→覆蓋層→草圖條→浮動面板），各區塊在同模組其他檔。

use eframe::egui;
#[cfg(target_arch = "wasm32")]
use crate::project_files::SaveNameDialog;
#[cfg(target_arch = "wasm32")]
use std::path::PathBuf;
#[cfg(target_arch = "wasm32")]
use crate::web;
use super::state::{App};

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.guard_window_close(ctx);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.film_clock(raw);
        self.pad_input(ctx, raw);
        self.rig_input(ctx, raw);
    }

    /// 每幀組裝順序是行為的一部分：poll 先行、對話框在工具列前、
    /// 停靠面板在 CentralPanel 前讓出位置。各區塊抽到同模組其他檔，順序不要調換。
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        #[cfg(target_arch = "wasm32")]
        {
            self.last_ctx = Some(ctx.clone());
            for action in web::drain_actions() {
                match action {
                    web::WebAction::OpenD123 { name, bytes } => {
                        let text = String::from_utf8(bytes).map_err(|e| e.to_string());
                        self.apply_open_d123_text(text, Some(PathBuf::from(&name)), &name);
                    }
                    web::WebAction::ImportAny { name, bytes } => {
                        self.apply_import_any_bytes(&name, &bytes, None);
                    }
                    web::WebAction::ImportStepAssembly {
                        name,
                        bytes,
                        target,
                    } => {
                        self.apply_assembly_step_bytes(&name, &bytes, None, target);
                    }
                    web::WebAction::ImportBlocks { name, bytes } => self.blocks_import(name, &bytes),
                    web::WebAction::GuideSound { to, name, bytes } => self.guide_sound_file(to, name, bytes),
                    web::WebAction::LoadFont { name, bytes } => self.apply_loaded_font(name, bytes),
                    web::WebAction::SaveFinished {
                        name,
                        project,
                        message,
                    } => {
                        self.web_save_finished(name, project, message, &ctx);
                    }
                    web::WebAction::SaveNeedsName {
                        name,
                        bytes,
                        project,
                        message,
                    } => {
                        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                        self.file.save_name_dialog = Some(SaveNameDialog {
                            name,
                            ext,
                            bytes,
                            project,
                            message,
                            focus: true,
                        });
                    }
                    web::WebAction::SaveCancelled { project } => {
                        self.web_save_cancelled(project, &ctx);
                    }
                    web::WebAction::ImportMaterialFiles { files } => {
                        self.start_material_import(files);
                    }
                    web::WebAction::MergeMaterialLibrary { bytes, .. } => {
                        self.merge_material_library_bytes(&bytes);
                    }
                    web::WebAction::MaterialLibraryLoaded { result } => {
                        self.material_library_loaded(result);
                    }
                    web::WebAction::MaterialLibrarySaveFailed { error } => {
                        self.set_err(self.tr_args("err.matlib.save", &[("error", &error)]));
                    }
                    web::WebAction::UpdateChecked { result } => {
                        self.update_checked_web(result);
                    }
                }
            }
        }
        self.update_startup_tick(&ctx);
        self.update_poll(&ctx);
        self.poll_worker(&ctx);
        self.ai_poll(&ctx);
        self.scene_sync();
        self.validate_selected_instance();
        self.frames_tick(&ctx);
        self.film_tick(&ctx);
        self.anim_tick(&ctx);
        self.interact_tick(&ctx);
        self.watch_tick(&ctx);
        self.act_tick(&ctx);
        self.shots_tick(&ctx);
        self.group_tick();
        self.build_tick();
        self.rig_tick(&ctx);
        self.shots_show();
        self.blocks_marks();
        self.guide_tick();
        self.guide_sound_tick(&ctx);
        self.film_shoot(&ctx);
        self.validate_picked_hole();
        self.validate_hole_state();
        self.validate_shared_hole_state();
        self.ensure_meshes();
        self.sync_face_paints();
        self.sync_face_sketches();
        self.ensure_sketch_regions();
        self.sync_feature_preview();
        if self.file.unsaved_prompt.is_none()
            && self.assembly.dialog.is_none()
            && !self.parts_dialog_open()
            && !self.holes_dialog_open()
            && !self.shared_dialog_open()
            && self.anim_output.frames_job.is_none()
            && self.anim_output.frames_dialog.is_none()
            && !self.watch_keys(&ctx)
            && !self.interact_escape(&ctx)
            && !self.shots_escape(&ctx)
            && !self.rig_owns_keys(&ctx)
            && !self.play_keys(&ctx)
            && !self.blocks_keys(&ctx)
        {
            self.handle_shortcuts(&ctx);
        }
        self.sync_arrange();
        self.poll_mesh_job(&ctx);
        if self.file.unsaved_prompt.is_none() {
            self.svg_dialog_ui(&ctx);
            self.unit_dialog_ui(&ctx);
            self.step_import_dialog_ui(&ctx);
            self.export_format_dialog_ui(&ctx);
            self.anim_export_dialog_ui(&ctx);
            self.frames_dialog_ui(&ctx);
            self.frames_progress_ui(&ctx);
            self.film_ui(&ctx);
            self.assembly_dialog_ui(&ctx);
            self.parts_dialogs_ui(&ctx);
            self.hole_spec_dialog_ui(&ctx);
            self.shared_dialog_ui(&ctx);
            self.update_dialog_ui(&ctx);
        }

        // 同步材質面板狀態
        // 顏料桶作用中時選擇器放的是沾好的材質，不跟著選取變
        if !self.session.selection.is_empty()
            && self.input.armed != Some(crate::input::Armed::Paint)
            && let Some(flat) = self
                .session
                .doc
                .flatten(false)
                .into_iter()
                .find(|f| self.session.selection.iter().any(|s| s == f.top_id))
        {
            self.mat.picker.sync_from(flat.mat, &flat.color);
        }

        let watching = self.watching();
        if !watching {
            self.frame_panels_ui(ui, &ctx);
            self.material_window_block(&ctx);
            self.components_window_ui(&ctx);
        }

        let (vp_rect_for_prompt, gizmo_draw_info) = self.viewport_panel(&ctx, ui);

        // 若使用者正在 2D 草圖模式，於畫布上方顯示草圖繪製工具條
        if let Some(stage) = vp_rect_for_prompt {
            if watching {
                self.guide_label_ui(&ctx, stage);
                self.watch_ui(&ctx, stage);
            } else {
                self.stage_overlays_ui(&ctx, stage);
            }
            self.drive_screenshot(&ctx, stage);
        }

        if !watching {
            self.sketch_toolbar_block(&ctx, vp_rect_for_prompt);
            self.floating_panels_block(&ctx, vp_rect_for_prompt, gizmo_draw_info);
        }
        self.unsaved_prompt_ui(&ctx);
        self.save_name_dialog_ui(&ctx);
    }
}

impl App {
    /// 3D 畫面四周的面板；加入的順序決定誰佔滿整個寬度。
    fn frame_panels_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let arch = self.profile == crate::UiProfile::Architectural;
        if arch {
            self.tray_sync();
        } else {
            self.dock_sync();
        }
        self.toolbar_ui(ui);
        self.scene_tabs_ui(ui);

        self.status_bar_ui(ui);
        // 底部時間軸在停靠面板之前加入：跨整個寬度，停靠面板在它上方。
        self.anim_timeline_panel_ui(ui);
        // 動畫工具列在時間軸之後加入，才會疊在時間軸正上方
        self.anim_bar_ui(ui);
        self.blocks_panel_ui(ui);
        self.guide_panel_ui(ui);
        // 左右停靠面板要在 CentralPanel 之前加入，視口才會讓出位置
        if arch {
            self.arch_toolbar_ui(ui);
            self.tray_ui(ui);
        } else {
            self.dock_ui(ui);
        }
        self.ai_panel_ui(ui);
        self.anim_rec_bar_ui(ctx);
    }

    /// 疊在 3D 畫面上的東西。
    fn stage_overlays_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.picked_hole_overlay_ui(ctx, stage);
        self.anim_role_overlay_ui(ctx, stage);
        self.anim_collision_overlay_ui(ctx, stage);
        self.explode_arrows_overlay_ui(ctx, stage);
        self.physics_bounce_overlay_ui(ctx, stage);
        self.anim_trial_banner_ui(ctx, stage);
        self.modeling_window_ui(ctx);
        self.interact_window_ui(ctx, stage);
        self.shots_window_ui(ctx, stage);
        self.places_window_ui(ctx, stage);
        self.figures_window_ui(ctx, stage);
        self.pad_overlay_ui(ctx, stage);
        self.play_overlay_ui(ctx, stage);
        self.travel_curtain_ui(ctx, stage);
        self.analysis_windows_ui(ctx);
        self.sheet_window_ui(ctx);
        self.guide_label_ui(ctx, stage);
        self.anim_path_overlay_ui(ctx, stage);
        self.overlays_ui(ctx, stage);
        self.profile_hint_ui(ctx);
        self.hole_props_ui(ctx, stage);
        // 物件樹、屬性、零件庫、共用孔、螺紋孔都在左右停靠面板（dock.rs），
        // 工具列「物件樹」分類的按鈕切換右側分頁。
        self.part_edit_banner_ui(ctx, stage);
        self.group_banner_ui(ctx, stage);
        self.shared_hole_edit_banner_ui(ctx, stage);
    }
}
