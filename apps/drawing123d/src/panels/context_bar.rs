//! 情境工具列：依選取狀態組出下方功能表，窄寬先縮 tile 再換行。

use super::edge_bar::edge_bar_ui;
use super::labels::{node_icon, node_label};
use crate::app::group_ui::opens;
use crate::chrome::{floating_frame, group_separator, Act};
use crate::input::with_shortcut;
use crate::{App, SubSelection};
use doc::SceneNode;
use egui::{pos2, vec2, Align2, Context, Id, Margin, Order, Rect, Ui};
use geom::Geom;
use ui_kit::icons::{tool_tile, Icons, Tile};
use viewport::gizmo::GizmoMode;

/// 情境列／邊浮動列的尺寸分級（0.29 D-G8：窄寬先縮 tile，
/// 仍塞不下就換行，全部入口保持可見可點，不做水平捲動）。
#[derive(Clone, Copy)]
pub(super) struct BarMetrics {
    pub(super) type_min_width: f32,
    pub(super) type_icon: f32,
    pub(super) tile_min_width: f32,
    pub(super) tile_icon: f32,
    pub(super) font_size: f32,
}

pub(super) fn bar_metrics(stage_width: f32) -> BarMetrics {
    if stage_width >= 700.0 {
        BarMetrics {
            type_min_width: 52.0,
            type_icon: 26.0,
            tile_min_width: 44.0,
            tile_icon: 24.0,
            font_size: 12.0,
        }
    } else if stage_width >= 520.0 {
        BarMetrics {
            type_min_width: 44.0,
            type_icon: 22.0,
            tile_min_width: 36.0,
            tile_icon: 20.0,
            font_size: 11.0,
        }
    } else {
        BarMetrics {
            type_min_width: 40.0,
            type_icon: 20.0,
            tile_min_width: 34.0,
            tile_icon: 18.0,
            font_size: 10.5,
        }
    }
}

/// 粗估標籤寬（CJK 約一個字級寬、ASCII 約 0.55 字級），
/// 只用來決定要不要換行，不需精確。
pub(super) fn est_tile_width(label: &str, min_width: f32, font_size: f32) -> f32 {
    let text: f32 = label
        .chars()
        .map(|c| {
            if c.is_ascii() {
                font_size * 0.55
            } else {
                font_size
            }
        })
        .sum();
    (text + 8.0).max(min_width)
}

#[derive(Clone, Copy, PartialEq)]
// 情境列動作分兩類：Run 直接執行 chrome 的 Act，其餘是需要本模組
// 狀態判斷的特殊流程（編輯草圖、變零件）。
enum Ctx {
    Run(Act),
    EditSketch,
    FaceSketch,
    FaceToSketch,
    OpenGroup,
    /// 變零件：把選取的一般實體納入零件庫（確認對話框流程在 parts_library）。
    MakePart,
}

struct Item {
    icon: &'static str,
    label: &'static str,
    tip: &'static str,
    act: Ctx,
    enabled: bool,
    active: bool,
}

fn item(icon: &'static str, label: &'static str, tip: &'static str, act: Ctx) -> Item {
    Item {
        icon,
        label,
        tip,
        act,
        enabled: true,
        active: false,
    }
}

impl Item {
    fn when(mut self, ok: bool) -> Self {
        self.enabled &= ok;
        self
    }
    fn active(mut self, on: bool) -> Self {
        self.active = on;
        self
    }
}

/// 「變零件」的目標：單選的一般實體才可納入零件庫，回傳其實體 id。
/// 多選（`single` 為 None）、群組／組裝／零件／草圖、零件編輯中都回 None，
/// 情境工具列據此決定是否顯示「變零件」。
pub(super) fn make_part_target(single: Option<&SceneNode>, part_editing: bool) -> Option<&str> {
    if part_editing {
        return None;
    }
    match single {
        // 網格體不是一般實體：先網格轉實體，「變零件」只灰顯不可點
        Some(SceneNode::Solid(s)) if !matches!(s.geom, Geom::Mesh { .. }) => Some(&s.id),
        _ => None,
    }
}

/// 單選節點是否為匯入的 STL 網格體。網格的三角邊／頂點不是 B-rep
/// 邊，點選時幾乎必命中邊／頂點子選取；情境工具列不能因此被
/// 導去邊浮動列（微調／圓角／倒角），要照一般實體顯示下方功能表。
pub(super) fn is_mesh_node(single: Option<&SceneNode>) -> bool {
    matches!(single, Some(SceneNode::Solid(s)) if matches!(s.geom, Geom::Mesh { .. }))
}

impl App {
    // ---------- 情境工具列與實體邊浮動列 ----------

    // 入口清單的唯一來源：依選取狀態組裝，不可用的項目灰顯保留，
    // 不整顆消失（UI 入口常駐原則）；順序即畫面順序。
    fn context_items(&self) -> Vec<Option<Item>> {
        let sel = self.selection();
        let n = sel.len();
        let single = if n == 1 {
            self.doc().get(&sel[0])
        } else {
            None
        };
        let moving = self.gizmo.enabled && self.gizmo.mode != GizmoMode::Scale;
        let run = Ctx::Run;
        let mut v: Vec<Option<Item>> = Vec::new();
        if sel
            .iter()
            .all(|id| matches!(self.doc().get(id), Some(SceneNode::Sketch(_))))
        {
            return self.context_items_sketch(single, n, moving);
        }
        let single_mesh = is_mesh_node(single);
        self.context_items_face(single_mesh, &mut v);
        if single_mesh {
            // 網格轉實體放情境列第一顆（緊鄰左側「網格」類型鈕）：這是網格
            // 唯一能變成可布林實體的入口，埋在匯出／3D 列印後面容易被忽略
            v.push(Some(item(
                "import",
                "tool.import.label",
                "tool.import.tip",
                run(Act::MeshToSolid),
            )));
            v.push(None);
        }
        self.context_items_main(single, n, single_mesh, moving, &mut v);
        v
    }

    /// 情境列項目依選取型態分段組裝（草圖／面／主選取＋操作）；
    /// 項目順序與灰顯條件是使用者肌肉記憶，拆段不得更動。
    fn context_items_sketch(
        &self,
        single: Option<&SceneNode>,
        n: usize,
        moving: bool,
    ) -> Vec<Option<Item>> {
        let run = Ctx::Run;
        let mut v: Vec<Option<Item>> = Vec::new();
        if matches!(single, Some(SceneNode::Sketch(sk)) if sk.face_contours.is_some()) {
            v.push(Some(item(
                "extrude",
                "tool.ctx_extrude_face.label",
                "tool.ctx_extrude_face.tip",
                run(Act::Extrude),
            )));
            v.push(Some(item(
                "sk-rect",
                "tool.ctx_to_sketch.label",
                "tool.ctx_to_sketch.tip",
                Ctx::FaceToSketch,
            )));
        } else {
            v.push(Some(item(
                "extrude",
                "tool.ctx_extrude.label",
                "tool.ctx_extrude.tip",
                run(Act::Extrude),
            )));
            v.push(Some(item(
                "revolve",
                "tool.ctx_revolve.label",
                "tool.ctx_revolve.tip",
                run(Act::Revolve),
            )));
            v.push(Some(
                item(
                    "sk-rect",
                    "tool.ctx_edit_sketch.label",
                    "tool.ctx_edit_sketch.tip",
                    Ctx::EditSketch,
                )
                .when(n == 1),
            ));
        }
        self.context_items_sketch_ops(n, moving, &mut v);
        v
    }

    fn context_items_sketch_ops(&self, n: usize, moving: bool, v: &mut Vec<Option<Item>>) {
        let run = Ctx::Run;
        v.push(Some(
            item(
                "move",
                "tool.ctx_move.label",
                "tool.ctx_move_sketch.tip",
                run(Act::ToggleGizmo),
            )
            .active(moving),
        ));
        v.push(Some(
            item(
                "smartscale",
                "tool.ctx_smartscale.label",
                "tool.ctx_smartscale_sketch.tip",
                run(Act::SmartScale),
            )
            .when(n == 1)
            .active(matches!(
                self.arrange,
                Some(crate::arrange_ctrl::Arrange::Resize(_))
            )),
        ));
        v.push(Some(item(
            "scale",
            "tool.ctx_scale.label",
            "tool.ctx_scale.tip",
            run(Act::ScaleGizmo),
        )));
        if n >= 2 {
            v.push(Some(item(
                "align",
                "tool.ctx_align.label",
                "tool.ctx_align.tip",
                run(Act::Align),
            )));
            v.push(Some(item(
                "group",
                "tool.ctx_group.label",
                "tool.ctx_group.tip",
                run(Act::Group),
            )));
        }
        v.push(Some(item(
            "visibility",
            "tool.ctx_hide.label",
            "tool.ctx_hide_sketch.tip",
            run(Act::Hide),
        )));
        v.push(Some(item(
            "export",
            "tool.ctx_export.label",
            "tool.ctx_export.tip",
            run(Act::Export),
        )));
        v.push(None);
        v.push(Some(item(
            "copy",
            "tool.ctx_copy.label",
            "tool.ctx_copy.tip",
            run(Act::Duplicate),
        )));
        v.push(Some(item(
            "delete",
            "tool.ctx_delete.label",
            "tool.ctx_delete_sketch.tip",
            run(Act::Delete),
        )));
    }

    fn context_items_face(&self, single_mesh: bool, v: &mut Vec<Option<Item>>) {
        let run = Ctx::Run;
        // 網格面不是 B-rep 面：面草圖／推拉／薄殼不適用，不顯示
        if !single_mesh
            && let Some(SubSelection::Faces {
                faces, last_planar, ..
            }) = &self.sub_sel
        {
            // 曲面／多面時灰掉但 tooltip 講明原因，不讓使用者猜
            let face_sketch_tip = if *last_planar {
                "tool.ctx_face_sketch.tip"
            } else {
                "tool.ctx_face_sketch.tip_curved"
            };
            let pushpull_ok = *last_planar && faces.len() == 1;
            let pushpull_tip = if pushpull_ok {
                "tool.ctx_pushpull.tip"
            } else {
                "tool.ctx_pushpull.tip_unavailable"
            };
            v.push(Some(
                item(
                    "sk-rect",
                    "tool.ctx_face_sketch.label",
                    face_sketch_tip,
                    Ctx::FaceSketch,
                )
                .when(*last_planar),
            ));
            v.push(Some(
                item(
                    "pushpull",
                    "tool.ctx_pushpull.label",
                    pushpull_tip,
                    run(Act::PushPull),
                )
                .when(pushpull_ok),
            ));
            v.push(Some(item(
                "shell",
                "tool.ctx_shell.label",
                "tool.ctx_shell.tip",
                run(Act::Shell),
            )));
            v.push(None);
        }
    }

    fn context_items_main(
        &self,
        single: Option<&SceneNode>,
        n: usize,
        single_mesh: bool,
        moving: bool,
        v: &mut Vec<Option<Item>>,
    ) {
        let run = Ctx::Run;
        v.push(Some(
            item(
                "move",
                "tool.ctx_move.label",
                "tool.ctx_move.tip",
                run(Act::ToggleGizmo),
            )
            .active(moving),
        ));
        v.push(Some(
            item(
                "smartscale",
                "tool.ctx_smartscale.label",
                "tool.ctx_smartscale.tip",
                run(Act::SmartScale),
            )
            .when(n == 1),
        ));
        v.push(Some(item(
            "scale",
            "tool.ctx_scale.label",
            "tool.ctx_scale.tip",
            run(Act::ScaleGizmo),
        )));
        if n >= 2 {
            v.push(Some(item(
                "align",
                "tool.ctx_align.label",
                "tool.ctx_align.tip",
                run(Act::Align),
            )));
        }
        v.push(Some(item(
            "visibility",
            "tool.ctx_hide.label",
            "tool.ctx_hide.tip",
            run(Act::Hide),
        )));
        v.push(Some(
            item(
                "material",
                "tool.ctx_material.label",
                "tool.ctx_material.tip",
                run(Act::Material),
            )
            .active(self.mat.picker.open),
        ));
        v.push(Some(item(
            "export",
            "tool.ctx_export.label",
            "tool.ctx_export.tip",
            run(Act::Export),
        )));
        v.push(Some(item(
            "print3d",
            "tool.ctx_export_3mf.label",
            "tool.ctx_export_3mf.tip",
            run(Act::Export3mf),
        )));
        self.context_items_ops(single, n, single_mesh, v);
    }

    fn context_items_ops(
        &self, single: Option<&SceneNode>, n: usize, single_mesh: bool,
        v: &mut Vec<Option<Item>>,
    ) {
        let run = Ctx::Run;
        v.push(None);
        v.push(Some(item(
            "snap",
            "tool.ctx_snap.label",
            "tool.ctx_snap.tip",
            run(Act::Snap),
        )));
        if n >= 2 {
            v.push(Some(item(
                "union",
                "tool.ctx_union.label",
                "tool.ctx_union.tip",
                run(Act::Boolean(geom::BoolOp::Union)),
            )));
            v.push(Some(item(
                "cut",
                "tool.ctx_cut.label",
                "tool.ctx_cut.tip",
                run(Act::Boolean(geom::BoolOp::Cut)),
            )));
            v.push(Some(item(
                "common",
                "tool.ctx_common.label",
                "tool.ctx_common.tip",
                run(Act::Boolean(geom::BoolOp::Common)),
            )));
            v.push(Some(item(
                "group",
                "tool.ctx_group.label",
                "tool.ctx_group.tip",
                run(Act::Group),
            )));
        }
        if opens(single) {
            v.push(Some(item("edit", "tool.ctx_open_group.label", "tool.ctx_open_group.tip", Ctx::OpenGroup)));
        }
        if matches!(single, Some(SceneNode::Group(_))) {
            v.push(Some(item(
                "ungroup",
                "tool.ctx_ungroup.label",
                "tool.ctx_ungroup.tip",
                run(Act::Ungroup),
            )));
        }
        self.context_items_make_part(single, n, single_mesh, v);
        v.push(Some(item(
            "copy",
            "tool.ctx_copy.label",
            "tool.ctx_copy.tip",
            run(Act::Duplicate),
        )));
        v.push(Some(item(
            "delete",
            "tool.ctx_delete.label",
            "tool.ctx_delete_body.tip",
            run(Act::Delete),
        )));
    }

    fn context_items_make_part(
        &self, single: Option<&SceneNode>, n: usize, single_mesh: bool,
        v: &mut Vec<Option<Item>>,
    ) {
        // 變零件（原物件樹實體列「納入零件庫」，0.20.5 移到下方情境工具列）：
        // 只在單選一般實體時出現。組裝 proto 不是可選取節點（一個組裝可有多個
        // proto，情境列無法指明哪一個），proto 列的納入入口保留在組裝樹；
        // 已是零件、群組不能整組納入，都不顯示。零件編輯中也不顯示
        // （編輯場景的實體存回走上方橫幅，不能再納入一次）。
        if make_part_target(single, self.part_editing().is_some()).is_some() {
            v.push(Some(item(
                "make-part",
                "tool.ctx_make_part.label",
                "tool.ctx_make_part.tip",
                Ctx::MakePart,
            )));
        } else if n == 1
            && self.part_editing().is_none()
            && self.shared_hole_editing().is_none()
        {
            // 網格／群組／零件／組裝不能直接變零件：入口常駐灰顯，
            // tooltip 講明要先做什麼（網格先用情境列第一顆「網格轉實體」
            // 轉成實體、組裝 proto 在樹列納入），不要整顆消失讓人找不到。
            let tip = if single_mesh {
                "tool.ctx_make_part.tip_mesh"
            } else {
                "tool.ctx_make_part.tip_not_solid"
            };
            v.push(Some(
                item("make-part", "tool.ctx_make_part.label", tip, Ctx::MakePart).when(false),
            ));
        }
    }

    // 窄寬先縮 tile、再換行，全部入口保持可見可點，不做水平捲動。
    pub(super) fn context_bar_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        if self.selection().is_empty()
            || self.sketch_session.is_some()
            || self.feature_session.is_some()
            || self.panels.place.is_some()
            || self.arrange.is_some()
            || self.interact.busy()
            || self.chrome.nav.is_some()
            || self.scale_panel_open()
        {
            return;
        }
        // 網格體的邊／頂點子選取不導去邊浮動列：STL 三角邊密集，
        // 點網格幾乎必命中邊／頂點，導過去下方情境功能表就不見了
        let single_mesh = matches!(self.selection().as_slice(), [id]
            if is_mesh_node(self.doc().get(id)));
        if !single_mesh
            && matches!(
                self.sub_sel,
                Some(SubSelection::Edges { .. } | SubSelection::Vertex { .. })
            )
        {
            let fired = self.with_panels(|_, core| edge_bar_ui(core, ctx, icons, stage));
            if let Some((act, rect)) = fired {
                self.run_act(act, rect, ctx);
            }
            return;
        }
        let items = self.context_items();
        let n = self.selection().len();
        let (type_icon, type_label, name) = match self.doc().get(&self.selection()[0]) {
            Some(node) if n == 1 => {
                let (i, l) = node_icon(node, self.i18n());
                (i, l.to_owned(), node_label(node, self.i18n()))
            }
            _ => (
                "multi",
                self.tr_args("panel.sel.count", &[("count", &n.to_string())]),
                self.tr_args("panel.sel.count", &[("count", &n.to_string())]),
            ),
        };
        let m = bar_metrics(stage.width());
        let sep_h = m.tile_icon + m.font_size + 10.0;
        // 估總寬：超過可用寬就換行（窄寬手機兩列全可見，不裁切）
        let avail = (stage.width() - 20.0).max(200.0);
        let mut total = est_tile_width(&type_label, m.type_min_width, m.font_size) + 8.0;
        for it in &items {
            total += match it {
                Some(it) => {
                    est_tile_width(self.tr(it.label), m.tile_min_width, m.font_size) + 1.0
                }
                None => 8.0,
            };
        }
        let wrap = total > avail;
        let mut fired = None;
        egui::Area::new(Id::unique("context_bar"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos2(stage.center().x, stage.bottom() - 16.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                floating_frame()
                    .inner_margin(Margin::same(3))
                    .show(ui, |ui| {
                        if wrap {
                            ui.set_max_width(avail);
                        }
                        let mut draw = |ui: &mut Ui| {
                            ui.spacing_mut().item_spacing = vec2(1.0, 2.0);
                            let type_tile = Tile {
                                icon: type_icon,
                                label: &type_label,
                                caret: false,
                                active: false,
                                enabled: true,
                                icon_size: m.type_icon,
                                min_width: m.type_min_width,
                                font_size: m.font_size,
                            };
                            if tool_tile(ui, icons, type_tile)
                                .on_hover_text(
                                    self.tr_args("panel.sel.tip", &[("name", &name)]),
                                )
                                .clicked()
                            {
                                fired = Some((Ctx::Run(Act::Exploded), Rect::NOTHING));
                            }
                            group_separator(ui, sep_h);
                            for it in &items {
                                let Some(it) = it else {
                                    group_separator(ui, sep_h);
                                    continue;
                                };
                                let tile = Tile {
                                    icon: it.icon,
                                    label: self.tr(it.label),
                                    caret: false,
                                    active: it.active,
                                    enabled: it.enabled,
                                    icon_size: m.tile_icon,
                                    min_width: m.tile_min_width,
                                    font_size: m.font_size,
                                };
                                let tip = match it.act {
                                    Ctx::Run(act) => with_shortcut(self.profile, act, self.tr(it.tip), self.i18n()),
                                    _ => self.tr(it.tip).to_owned(),
                                };
                                let r = tool_tile(ui, icons, tile).on_hover_text(tip);
                                if r.clicked() {
                                    fired = Some((it.act, r.rect));
                                }
                            }
                        };
                        if wrap {
                            ui.horizontal_wrapped(&mut draw);
                        } else {
                            ui.horizontal(&mut draw);
                        }
                    });
            });
        let Some((act, rect)) = fired else { return };
        match act {
            // 顏色快選以外的指令沿用上方工具列的執行入口
            Ctx::Run(a) => self.run_act(a, rect, ctx),
            Ctx::EditSketch => {
                if let Some(id) = self.selection().first().cloned() {
                    self.enter_sketch_by_id(&id, ctx.input(|i| i.time));
                }
            }
            Ctx::FaceSketch => self.start_new_sketch(ctx.input(|i| i.time)),
            Ctx::FaceToSketch => self.face_to_sketch(),
            Ctx::OpenGroup => {
                if let Some(id) = self.selection().first().cloned() {
                    self.enter_group(&id);
                }
            }
            Ctx::MakePart => {
                let single = match self.selection().as_slice() {
                    [id] => self.doc().get(id),
                    _ => None,
                };
                if let Some(solid_id) =
                    make_part_target(single, self.part_editing().is_some())
                {
                    let solid_id = solid_id.to_owned();
                    self.open_add_solid_part_dialog(solid_id);
                }
            }
        }
    }
}
