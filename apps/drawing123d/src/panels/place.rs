//! 放置基本形體／基本平面：待選預覽、落點吸附、參數面板與螺紋選項。

use super::state::{param_label_key, PlaceKind, PlaceState};
use super::widgets::{bottom_area, fmt, hint_text, live_field, live_field_length, panel_title};
use crate::App;
use doc::THREAD_PRESETS;
use egui::{Context, Rect, RichText, Ui};
use geom::sketch::sample_entity;
use geom::{geom_key, Geom, PrimKind, Transform};
use glam::{DMat3, DQuat, DVec3, Vec3};
use i18n::I18n;
use session::Command;
use std::collections::BTreeMap;
use ui_kit::icons::Icons;
use ui_kit::LIGHT_CAD;
use viewport_egui::{PointMarker, SketchFillOverlay, ThickLineSegment};
use viewport_gpu::RenderInstance;

/// 放置姿態：物體的 +Z 對齊表面法向（同 V16 `placementTransform`）。
pub(super) fn placement_transform(point: DVec3, normal: DVec3, grid: f64) -> Transform {
    let n = normal.normalize_or(DVec3::Z);
    let q = if n.z > 0.9999 {
        DQuat::IDENTITY
    } else if n.z < -0.9999 {
        DQuat::from_rotation_x(std::f64::consts::PI)
    } else {
        let x = DVec3::Z.cross(n).normalize();
        DQuat::from_mat3(&DMat3::from_cols(x, n.cross(x).normalize(), n))
    };
    let mut p = point;
    if grid > 0.0 && (n.z - 1.0).abs() < 1e-6 {
        p.x = (p.x / grid).round() * grid;
        p.y = (p.y / grid).round() * grid;
    }
    Transform {
        p: p.to_array(),
        q: q.to_array(),
        s: [1.0, 1.0, 1.0],
    }
}

impl App {
    // ---------- 放置基本形體 ----------

    // 進入放置：帶入上次尺寸（dims），滑鼠移動只更新預覽姿態，
    // 點下才建實體；Esc 或切工具取消，不留半成品。
    pub(crate) fn start_place(&mut self, kind: PlaceKind) {
        self.selection_mut().clear();
        self.sub_sel = None;
        self.sketch_session = None;
        self.feature_session = None;
        self.feature_preview = None;
        self.gizmo.cancel();
        self.chrome.nav = None;
        let params = self
            .panels
            .dims
            .get(&kind)
            .cloned()
            .unwrap_or_else(|| kind.default_params());
        let unit = self.unit();
        let bufs = kind
            .param_fields()
            .iter()
            .map(|(k, label, int)| {
                let v = params.get(*k).copied().unwrap_or(0.0);
                (
                    *k,
                    *label,
                    *int,
                    if *int { fmt(v) } else { unit.format_mm(v) },
                )
            })
            .collect();
        self.panels.place = Some(PlaceState {
            kind,
            unit_rev: self.unit_rev(),
            params,
            bufs,
            pose: None,
            host: None,
            focus: Some(0),
        });
    }

    pub(crate) fn cancel_place(&mut self) {
        self.panels.place = None;
    }

    /// 依滑鼠射線更新放置位置：優先貼在實體表面，否則落在目前樓層的格面。
    pub(crate) fn place_hover(&mut self, orig: Vec3, dir: Vec3, no_snap: bool) {
        let hit = self
            .collect_solid_pick_targets()
            .iter()
            .filter_map(|t| {
                viewport::pick_solid_mesh(
                    orig,
                    dir,
                    t.model.as_dmat4(),
                    t.top_id,
                    t.solid_id,
                    t.mesh,
                )
            })
            .min_by(|a, b| a.distance.total_cmp(&b.distance));
        let host = hit.as_ref().map(|h| h.top_id.to_string());
        let pose = match hit {
            Some(h) => {
                let n = if h.normal.dot(dir) > 0.0 {
                    -h.normal
                } else {
                    h.normal
                };
                Some(placement_transform(h.point.as_dvec3(), n.as_dvec3(), 0.0))
            }
            None => {
                let t = if dir.z.abs() > 1e-6 {
                    (self.work_z() - orig.z) / dir.z
                } else {
                    -1.0
                };
                let grid = if self.snap.cfg.enabled && !no_snap {
                    self.snap.cfg.grid_step_mm
                } else {
                    0.0
                };
                (t > 0.0 && t < 8000.0)
                    .then(|| placement_transform((orig + dir * t).as_dvec3(), DVec3::Z, grid))
            }
        };
        if let Some(p) = &mut self.panels.place {
            p.pose = pose;
            p.host = host;
        }
    }

    pub(crate) fn place_leave(&mut self) {
        if let Some(p) = &mut self.panels.place {
            p.pose = None;
        }
    }

    // 落點確認：參數先驗證，過了才走 Command（單一 Undo 步），
    // 失敗只跳訊息、保留放置狀態讓使用者改欄位。
    pub(crate) fn place_commit(&mut self) {
        let Some(p) = &self.panels.place else { return };
        if let Err(e) = p.kind.validate_params(&p.params) {
            self.set_err(e);
            return;
        }
        let Some(t) = p.pose.clone() else { return };
        let (kind, params, host_id) = (p.kind, p.params.clone(), p.host.clone());
        self.panels.place = None;
        match kind {
            PlaceKind::Prim(kind) => self.exec(Command::AddPrim { kind, params, t }),
            PlaceKind::Face(kind) => self.exec(Command::AddFacePrim {
                kind,
                params,
                t,
                host_id,
            }),
        }
    }

    /// 放置基本平面時跟著滑鼠的輪廓、填色與錨點。
    pub(crate) fn place_face_overlays(
        &self,
        fills: &mut Vec<SketchFillOverlay>,
        lines: &mut Vec<ThickLineSegment>,
        points: &mut Vec<PointMarker>,
    ) {
        let Some(PlaceState {
            kind: PlaceKind::Face(kind),
            params,
            pose: Some(t),
            ..
        }) = &self.panels.place
        else {
            return;
        };
        let Ok(entities) = kind.entities(params) else {
            return;
        };
        let world = doc::t_to_mat(t);
        let at = |p: [f64; 2]| {
            world
                .transform_point3(DVec3::new(p[0], p[1], 0.08))
                .as_vec3()
        };
        let anchor = at([0.0; 2]);
        let mut tris = Vec::new();
        for e in &entities {
            for w in sample_entity(e, 64).windows(2) {
                let (a, b) = (at(w[0]), at(w[1]));
                // 基本平面皆為包住原點的凸輪廓，可用扇形填色
                tris.extend([anchor, a, b].map(|v| v.to_array()));
                lines.push(ThickLineSegment {
                    a,
                    b,
                    color: [0.11, 0.37, 0.68, 0.95],
                    width_px: 2.0,
                    depth_test: false,
                });
            }
        }
        fills.push(SketchFillOverlay {
            tris,
            color: [0.31, 0.59, 0.92, 0.40],
        });
        points.push(PointMarker {
            pos: anchor,
            color: [0.11, 0.23, 0.36, 1.0],
            size_px: 8.0,
            depth_test: false,
        });
    }

    /// 放置預覽（半透明）；需要時向核心要求預覽網格。
    pub(crate) fn place_preview_instance(&mut self) -> Option<RenderInstance> {
        let p = self.panels.place.as_ref()?;
        let PlaceKind::Prim(kind) = p.kind else {
            return None;
        };
        kind.validate_params(&p.params).ok()?;
        let t = p.pose.as_ref()?;
        let model = doc::t_to_mat(t).as_mat4();
        let geom = Geom::Prim {
            kind,
            params: p.params.clone(),
        };
        let key = geom_key(&geom);
        if !self.meshes.contains_key(&key) {
            if self.requested_meshes.insert(key.clone()) {
                self.worker
                    .submit(drawing123d_engine::direct::WorkerTask::Mesh { key, geom });
            }
            return None;
        }
        Some(RenderInstance {
            geom_key: key,
            model,
            color: [0.18, 0.60, 0.96],
            selected: false,
            hovered: false,
            metalness: 0.1,
            roughness: 0.5,
            opacity: 0.6,
            clearcoat: 0.0,
            texture_kind: 0,
            emissive: [0.0; 3],
            texture_set: None,
            texture_scale_mm: 100.0,
            use_uv: false,
            alpha_cutoff: 0.0,
        })
    }

    // 參數面板與預覽同源（同一份 params），欄位改動即時反映在滑鼠下預覽。
    pub(super) fn place_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let Some(mut p) = self.panels.place.take() else {
            return;
        };
        let unit = self.unit();
        if p.unit_rev != self.unit_rev() {
            // 單位切換後以新單位重填 buffer，params（mm）不變
            p.unit_rev = self.unit_rev();
            for (key, _, is_int, buf) in p.bufs.iter_mut() {
                if !*is_int {
                    *buf = unit.format_mm(p.params.get(*key).copied().unwrap_or(0.0));
                }
            }
        }
        let mut cancel = false;
        let focus = p.focus.take();
        bottom_area(ctx, "place_panel", stage, |ui| {
            panel_title(ui, icons, p.kind.icon(), self.tr(p.kind.label_key()));
            let mut preset_applied = false;
            if p.kind == PlaceKind::Prim(PrimKind::Thread) {
                preset_applied = thread_options(ui, self.i18n(), &mut p.params);
            }
            let count = p.bufs.len();
            for (i, (key, label, is_int, buf)) in p.bufs.iter_mut().enumerate() {
                if preset_applied && matches!(*key, "d" | "pitch") {
                    *buf = unit.format_mm(p.params.get(*key).copied().unwrap_or(0.0));
                }
                ui.label(param_label_key(label).map_or(*label, |k| self.tr(k)));
                let (v, resp) = if *is_int {
                    live_field(ui, buf, 52.0, focus == Some(i))
                } else {
                    live_field_length(ui, buf, 52.0, focus == Some(i), unit)
                };
                if let Some(v) = v {
                    p.params
                        .insert((*key).to_owned(), if *is_int { v.round() } else { v });
                }
                if resp.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter)) {
                    p.focus = Some((i + 1) % count);
                }
                if !*is_int {
                    hint_text(ui, unit.code());
                }
            }
            hint_text(
                ui,
                match p.kind {
                    PlaceKind::Prim(_) => self.tr("panel.place.hint_prim"),
                    PlaceKind::Face(_) => self.tr("panel.place.hint_face"),
                },
            );
            if let Err(e) = p.kind.validate_params(&p.params) {
                let e = crate::core_msg::localize_all(self.i18n(), &e);
                ui.label(RichText::new(e).size(12.0).color(LIGHT_CAD.err_red));
            }
            cancel = ui.button(self.tr("panel.button.cancel")).clicked();
        });
        self.panels.dims.insert(p.kind, p.params.clone());
        if !cancel && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.panels.place = Some(p);
        }
    }
}

/// 螺紋的規格、牙型、旋向與導角選項；套用規格時回傳 true。
fn thread_options(ui: &mut Ui, i18n: &I18n, params: &mut BTreeMap<String, f64>) -> bool {
    let get = |p: &BTreeMap<String, f64>, k: &str| p.get(k).copied().unwrap_or(0.0);
    let (d, pitch, mut profile) = (
        get(params, "d"),
        get(params, "pitch"),
        get(params, "profile"),
    );
    let current = THREAD_PRESETS
        .iter()
        .find(|p| {
            (p.nominal_diameter - d).abs() < 1e-3
                && (p.pitch - pitch).abs() < 1e-3
                && p.profile.external_param() == profile
        })
        .map_or(i18n.t("panel.thread.custom"), |p| p.label);
    let mut picked = None;
    egui::ComboBox::from_id_salt("thread_preset")
        .selected_text(current)
        .show_ui(ui, |ui| {
            for p in THREAD_PRESETS {
                if ui.selectable_label(current == p.label, p.label).clicked() {
                    picked = Some(p);
                }
            }
        });
    egui::ComboBox::from_id_salt("thread_profile")
        .selected_text(if profile == 1.0 {
            i18n.t("panel.thread.trapezoid")
        } else {
            i18n.t("panel.thread.triangle")
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut profile, 0.0, i18n.t("panel.thread.triangle"));
            ui.selectable_value(&mut profile, 1.0, i18n.t("panel.thread.trapezoid"));
        });
    params.insert("profile".into(), profile);
    let mut hand = if get(params, "hand") < 0.0 { -1.0 } else { 1.0 };
    egui::ComboBox::from_id_salt("thread_hand")
        .selected_text(if hand < 0.0 {
            i18n.t("panel.thread.left")
        } else {
            i18n.t("panel.thread.right")
        })
        .width(52.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut hand, 1.0, i18n.t("panel.thread.right"));
            ui.selectable_value(&mut hand, -1.0, i18n.t("panel.thread.left"));
        });
    params.insert("hand".into(), hand);
    let mut lead = get(params, "leadIn") != 0.0;
    ui.checkbox(&mut lead, i18n.t("panel.thread.lead"));
    params.insert("leadIn".into(), if lead { 1.0 } else { 0.0 });
    if let Some(p) = picked {
        params.insert("d".into(), p.nominal_diameter);
        params.insert("pitch".into(), p.pitch);
        params.insert("profile".into(), p.profile.external_param());
        return true;
    }
    false
}
