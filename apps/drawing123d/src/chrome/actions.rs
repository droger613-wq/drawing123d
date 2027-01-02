//! 工具動作執行：`run_act` 分派、複製、選單切換與語言選單。
//!
//! Act 定義在本檔：入口（toolbar/menus/快捷鍵）只產生 Act，
//! 執行語意集中在這裡，新增工具先加 variant 再接 run_act。

use crate::measure_ctrl::MeasureMode;
use crate::nurbs_ctrl::NurbsKind;
use crate::pattern_ctrl::PatKind;
use crate::sketch_ctrl::SketchTool;
use geom::build::OpeningKind;
use geom::face_prim::FacePrimKind;
use geom::{BoolOp, PrimKind};
use super::{ChromeCtx, ChromeExit, Menu};
use crate::{App, TraySection, UiProfile};
use crate::app::build_stand_ui::StandKind;
use crate::app::build_ui::DrawKind;
use crate::input::Armed;
use crate::panels::PlaceKind;
use egui::Context;
use egui::Pos2;
use egui::Rect;
use egui::Ui;
use egui::vec2;
use session::Command;
use viewport::gizmo::GizmoMode;
use viewport_egui::NavMode;

#[derive(Clone, Copy, Debug, PartialEq)]
// 所有工具列/選單/情境列動作的總表：入口只產生 Act，
// 執行集中在 actions::run_act，快捷鍵與按鈕共用同一條路。
pub(crate) enum Act {
    MeshToSolid,
    /// 自由曲面（放樣、旋轉、掃掠）
    Nurbs(NurbsKind),
    Copy,
    Paste,
    Duplicate,
    Pattern(PatKind),
    Measure(MeasureMode),
    Undo,
    Redo,
    NewDoc,
    Open,
    Save,
    SaveAs,
    /// 統一「匯入…」（0.30.6）：格式在選檔對話框下拉選，依副檔名分流
    Import,
    /// 統一「匯出…」（0.30.6）：格式在存檔對話框下拉選，依副檔名分流
    Export,
    /// 快捷鍵 Ctrl/Cmd+E 直接匯出 STL（舊入口保留）
    ExportStl,
    ToggleGizmo,
    ScaleGizmo,
    SmartScale,
    Face(FacePrimKind),
    Prim(PrimKind),
    Sketch(SketchTool),
    Extrude,
    Revolve,
    PushPull,
    EdgeTweak,
    Fillet,
    Chamfer,
    Shell,
    MeshModeling,
    SectionQuery,
    SheetEditor,
    ContactCheck,
    Deviation,
    Align,
    Snap,
    Group,
    Ungroup,
    Boolean(BoolOp),
    Text,
    Delete,
    Hide,
    ShowAll,
    Material,
    ColorMenu,
    /// 物件樹下拉四功能：各自開關自己的視窗
    PartsLibrary,
    SharedHoles,
    ThreadHoles,
    Exploded,
    /// 開啟物件樹與屬性（與爆炸圖同一視窗下半，入口名稱對齊任務）
    ObjectTree,
    /// 情境列「匯出 3MF」直接入口（0.29.0 取代 3D 列印，舊入口保留）
    Export3mf,
    SelectAll,
    Help,
    /// 內建 AI 面板（0.28.0）
    AiPanel,
    /// 動畫分頁（0.32.0）：錄製、播放、編輯動畫段落
    Animation,
    /// 互動節點面板：放置節點、自由度與拖拉預覽
    InteractNodes,
    /// 互動：讓物件沿著線或面移動
    InteractTrack,
    /// 互動：積木編輯器
    InteractBlocks,
    /// 互動：鏡頭清單與玩家能不能轉動、縮放
    InteractCamera,
    /// 互動：開關場景分頁列
    InteractScenes,
    /// 互動：開關「出入口」面板
    InteractPlaces,
    /// 互動：開關解說步驟的表格
    InteractGuide,
    /// 互動：開關「人物」面板
    InteractFigures,
    /// 以下是建築CAD模式的入口。選取：結束進行中的工具，回到一般點選
    SelectTool,
    /// 只移動／只旋轉的把手（`ToggleGizmo` 是兩者合併）
    MoveGizmo,
    RotateGizmo,
    /// 左鍵拖拉改為環繞／平移／縮放視圖；再按一次結束
    Nav(NavMode),
    /// 橡皮擦：點或拖過就刪除
    Erase,
    /// 顏料桶：點物體套用材質區目前選的材質
    Paint,
    /// 畫牆或樓板
    Build(DrawKind),
    /// 在牆上放門窗
    Opening(OpeningKind),
    /// 放樓梯或屋頂
    Stand(StandKind),
    /// 內建元件庫（門窗與家具）
    Components,
}

impl Act {
    /// 動畫模式中仍可使用的動作：擺放、檢視、檔案與面板開關。
    /// 其餘是建模，按鈕灰顯，要先按「完成動畫」。
    pub(crate) fn allowed_in_anim(&self) -> bool {
        matches!(
            self,
            Act::Undo
                | Act::Redo
                | Act::Copy
                | Act::SelectAll
                | Act::Hide
                | Act::ShowAll
                | Act::ToggleGizmo
                | Act::ScaleGizmo
                | Act::Align
                | Act::Snap
                | Act::Measure(_)
                | Act::SectionQuery
                | Act::SheetEditor
                | Act::ContactCheck
                | Act::Deviation
                | Act::NewDoc
                | Act::Open
                | Act::Save
                | Act::SaveAs
                | Act::Import
                | Act::Export
                | Act::ExportStl
                | Act::Export3mf
                | Act::PartsLibrary
                | Act::SharedHoles
                | Act::ThreadHoles
                | Act::Exploded
                | Act::ObjectTree
                | Act::InteractScenes
                | Act::InteractPlaces
                | Act::InteractGuide
                | Act::InteractFigures
                | Act::Animation
                | Act::Help
                | Act::SelectTool
                | Act::MoveGizmo
                | Act::RotateGizmo
                | Act::Nav(_)
        )
    }

    /// 這個動作做完後物件樹兩側面板是否照舊留著。
    /// 物件樹自己的四個入口、說明、復原重做、複製貼上、刪除隱藏、檔案存取這類「不是切換工具」的動作留著；
    /// 其餘是開始某個建模或編輯功能，就收起面板。
    pub(crate) fn keeps_dock(&self) -> bool {
        matches!(
            self,
            Act::PartsLibrary
                | Act::SharedHoles
                | Act::ThreadHoles
                | Act::Exploded
                | Act::ObjectTree
                | Act::Animation
                | Act::InteractNodes
                | Act::InteractTrack
                | Act::InteractBlocks
                | Act::InteractCamera
                | Act::InteractScenes
                | Act::InteractPlaces
                | Act::InteractGuide
                | Act::InteractFigures
                | Act::Help
                | Act::Undo
                | Act::Redo
                | Act::Copy
                | Act::Paste
                | Act::Duplicate
                | Act::Delete
                | Act::Hide
                | Act::ShowAll
                | Act::SelectAll
                | Act::Material
                | Act::Components
                | Act::ColorMenu
                | Act::NewDoc
                | Act::Open
                | Act::Save
                | Act::SaveAs
                | Act::Import
                | Act::Export
                | Act::ExportStl
                | Act::Export3mf
                | Act::AiPanel
                | Act::Nav(_)
        )
    }
}

/// 語系選單的顯示名稱。語言的自稱不隨介面語系翻譯；外部新增的語系直接顯示代碼。
fn lang_label(code: &str) -> &str {
    match code {
        "zh-TW" => "繁體中文",
        "en" => "English",
        other => other,
    }
}


impl App {
    /// 複製（`duplicate` 時接著貼上）。egui 只在系統剪貼簿有文字時才送出貼上事件，因此同時寫入一段標記文字。
    fn copy_objects(&mut self, ctx: &Context, duplicate: bool) {
        let ids = self.selection().clone();
        if ids.is_empty() {
            let msg = self.tr("err.copy.no_selection").to_owned();
            self.set_err(msg);
            return;
        }
        ctx.copy_text("Drawing123D 物件".to_owned());
        self.exec(if duplicate {
            Command::Duplicate { ids }
        } else {
            Command::Copy { ids }
        });
    }

    // Act 的唯一執行點：改文件一律走 Command（單筆 Undo），
    // 只切 UI 狀態的動作不進文件；新增工具在這裡接線。
    pub(crate) fn run_act(&mut self, act: Act, anchor: Rect, ctx: &Context) {
        if self.act_blocked(act) {
            return;
        }
        let now = ctx.input(|i| i.time);
        self.group_before_act(act);
        self.act_prepare(act);
        if self.dispatch_edit_file(act, ctx) {
            return;
        }
        if self.dispatch_modeling(act, now) || self.dispatch_pointer_tools(act) {
            return;
        }
        self.dispatch_panels(act, anchor);
    }

    /// 守門：未存檔提示、零件編輯、錄製動畫期間擋下的動作。
    fn act_blocked(&mut self, act: Act) -> bool {
        if self.unsaved_prompt_open() {
            return true;
        }
        // 零件編輯中原文件收起來了：存檔／開檔／匯入／匯出作用在編輯場景
        // 都會出錯（存到編輯中的單一實體、或把原文件換掉），先擋下。
        // 選單與快捷鍵都走這裡，一處擋全部。
        if (self.part_editing().is_some() || self.shared_hole_editing().is_some())
            && matches!(
                act,
                Act::NewDoc
                    | Act::Open
                    | Act::Save
                    | Act::SaveAs
                    | Act::Import
                    | Act::Export
                    | Act::ExportStl
                    | Act::Export3mf
            )
        {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return true;
        }
        // 錄製動畫中只留擺放與檢視類功能；存檔、建模、匯入匯出都先擋下
        if self.anim.recording()
            && !matches!(
                act,
                Act::Undo
                    | Act::Redo
                    | Act::ToggleGizmo
                    | Act::ScaleGizmo
                    | Act::Align
                    | Act::Snap
                    | Act::Help
                    | Act::ObjectTree
                    | Act::Animation
                    | Act::SelectAll
                    | Act::Measure(_)
                    | Act::Copy
                    | Act::SelectTool
                    | Act::MoveGizmo
                    | Act::RotateGizmo
                    | Act::Nav(_)
            )
        {
            self.set_err(self.tr("err.anim.rec_blocked").to_owned());
            return true;
        }
        if self.anim_locks_modeling() && !act.allowed_in_anim() {
            self.set_err(self.tr("err.anim.mode_blocked").to_owned());
            return true;
        }
        false
    }

    /// 離開互動的節點、鏡頭與試玩。
    fn act_leave_interact(&mut self, act: Act) {
        // 換到別的功能就結束互動的放置與預覽；面板開關、檢視類的動作不影響
        let camera = act == Act::InteractCamera;
        let interact = camera || matches!(act, Act::InteractNodes | Act::InteractTrack | Act::InteractBlocks);
        if !interact && (!act.keeps_dock() || act == Act::Animation) {
            self.interact_stop();
        }
        // 這些要作用在使用者自己的文件上，不是試玩走進去的場景
        if act.keeps_dock() && !matches!(act, Act::Nav(_) | Act::Help | Act::InteractBlocks | Act::InteractScenes | Act::ObjectTree) {
            self.travel_stop();
        }
        // 鏡頭面板開著時左鍵用來轉視角，要做別的就關掉；看視角和匯出不影響
        let looks = matches!(act, Act::Nav(_) | Act::SelectAll) || act.keeps_dock();
        if !camera && (!looks || interact || act == Act::Animation) {
            self.shots_close();
        }
    }

    /// 切換功能前的清理：取消擺放/待定位/安排狀態，收起物件樹面板。
    fn act_prepare(&mut self, act: Act) {
        self.act_leave_interact(act);
        if !matches!(
            act,
            Act::Prim(_)
                | Act::Face(_)
                | Act::Help
                | Act::AiPanel
                | Act::Components
                | Act::PartsLibrary
                | Act::SharedHoles
                | Act::ThreadHoles
                | Act::Exploded
                | Act::ObjectTree
                | Act::Animation
                | Act::Nav(_)
        ) {
            self.cancel_place();
        }
        if !matches!(
            act,
            Act::Help
                | Act::AiPanel
                | Act::Components
                | Act::PartsLibrary
                | Act::SharedHoles
                | Act::ThreadHoles
                | Act::Exploded
                | Act::ObjectTree
                | Act::Animation
                | Act::Material
                | Act::ColorMenu
                | Act::Nav(_)
        ) {
            self.input.armed = None;
        }
        if !matches!(
            act,
            Act::Help
                | Act::AiPanel
                | Act::Components
                | Act::PartsLibrary
                | Act::SharedHoles
                | Act::ThreadHoles
                | Act::Exploded
                | Act::ObjectTree
                | Act::Animation
                | Act::Material
                | Act::ColorMenu
                | Act::Undo
                | Act::Redo
                | Act::Align
                | Act::Snap
                | Act::Pattern(_)
                | Act::Measure(_)
                | Act::SmartScale
                | Act::MeshToSolid
                | Act::Nurbs(_)
                | Act::Nav(_)
        ) {
            self.arrange = None;
        }
        // 建築CAD模式的檢視工具和其他工具並列在同一條工具列，選了別的工具就結束檢視
        if self.profile == UiProfile::Architectural && !act.keeps_dock() {
            self.chrome.nav = None;
        }
        // 切到別的功能就收起物件樹兩側面板（工具列「物件樹」不再維持按下）
        // 動畫模式中開移動手把等不收面板（能通過守門的都不是建模）
        if !act.keeps_dock() && !self.anim.mode {
            self.dock_hide();
        }
    }

    // Act 分編輯檔案/建模/面板三組 dispatch；新增 variant 必須接進其中一組，
    // 否則會落到 _ 靜默無動作（原本單一 match 有窮盡檢查，拆分後靠這條紀律）。
    fn dispatch_edit_file(&mut self, act: Act, ctx: &Context) -> bool {
        match act {
            Act::Measure(mode) => self.toggle_measure(mode),
            Act::Copy => self.copy_objects(ctx, false),
            Act::Duplicate => self.copy_objects(ctx, true),
            Act::Paste => self.exec(Command::Paste),
            Act::Pattern(kind) => self.toggle_pattern(kind),
            Act::Undo => self.exec(Command::Undo),
            Act::Redo => self.exec(Command::Redo),
            Act::NewDoc => {
                self.request_document_action(crate::project_files::DocumentAction::New, ctx)
            }
            Act::Open => {
                self.request_document_action(crate::project_files::DocumentAction::Open, ctx)
            }
            Act::Save | Act::SaveAs => {
                if let Err(err) = self.save_d123(matches!(act, Act::SaveAs)) {
                    self.set_err(err);
                }
            }
            Act::Import => self.import_any(),
            Act::Export => self.export_any(),
            Act::ExportStl => self.export_stl(),
            _ => return false,
        }
        true
    }

    fn dispatch_modeling(&mut self, act: Act, now: f64) -> bool {
        match act {
            Act::ToggleGizmo => {
                let was_move = self.gizmo.enabled && self.gizmo.mode != GizmoMode::Scale;
                self.gizmo.enabled = !was_move;
                self.gizmo.mode = GizmoMode::Combined;
                self.gizmo.prompt = None;
                if was_move {
                    self.gizmo.cancel();
                }
            }
            Act::ScaleGizmo => {
                self.gizmo.enabled = true;
                self.gizmo.mode = GizmoMode::Scale;
                self.gizmo.prompt = None;
            }
            Act::Prim(k) => self.start_place(PlaceKind::Prim(k)),
            Act::Face(k) => self.start_place(PlaceKind::Face(k)),
            Act::SmartScale => self.toggle_smart_scale(),
            Act::MeshToSolid => self.toggle_mesh_to_solid(),
            Act::Nurbs(k) => self.toggle_nurbs(k),
            Act::Sketch(t) => {
                if self.sketch_session.is_none() {
                    let selected = self.selection().first().cloned().filter(|id| {
                        matches!(self.doc().find(id), Some(doc::SceneNode::Sketch(_)))
                    });
                    match selected {
                        Some(id) => self.enter_sketch_by_id(&id, now),
                        // 已選好實體平面：直接畫在那個面上
                        None if matches!(
                            &self.sub_sel,
                            Some(crate::SubSelection::Faces {
                                last_planar: true,
                                ..
                            })
                        ) =>
                        {
                            self.start_new_sketch(now)
                        }
                        // 否則先讓使用者選面（實體平面或水平面），選好才進入草圖
                        None => self.arm_or_start(Armed::SketchPlane(t)),
                    }
                }
                if let Some(s) = &mut self.sketch_session {
                    s.cancel_step();
                    s.tool = t;
                }
            }
            // 擠出與推拉面共用同一入口：依目前選取的是草圖區域或實體平面決定
            // 尚未選好目標時改為「先選工具再點目標」（比照 V16）
            Act::Extrude => self.arm_or_start(Armed::Extrude),
            Act::PushPull => self.arm_or_start(Armed::PushPull),
            Act::Revolve => self.arm_or_start(Armed::Revolve),
            Act::EdgeTweak => self.arm_or_start(Armed::EdgeTweak),
            Act::Fillet => self.arm_or_start(Armed::Fillet),
            Act::Chamfer => self.arm_or_start(Armed::Chamfer),
            Act::Shell => self.arm_or_start(Armed::Shell),
            Act::MeshModeling => self.toggle_modeling_window(),
            Act::SectionQuery => self.toggle_section_query(),
            Act::SheetEditor => self.toggle_sheet_editor(),
            Act::ContactCheck => self.toggle_contact_check(),
            Act::Deviation => self.toggle_deviation(),
            Act::Align => self.toggle_align(),
            Act::Snap => self.toggle_snap_face(),
            Act::Group => {
                let ids = self.selection().clone();
                self.exec(Command::Group { ids });
            }
            Act::Ungroup => {
                if let Some(id) = self.selection().first().cloned() {
                    self.exec(Command::Ungroup { id });
                }
            }
            Act::Boolean(op) => self.start_boolean(op),
            // 文字先進入待定位：點平面（命中點為錨點）或地面後才開面板
            Act::Text => self.arm_or_start(Armed::Text),
            Act::Build(kind) => self.start_build(kind),
            Act::Stand(kind) => self.start_stand(kind),
            Act::Opening(kind) => self.arm_or_start(Armed::Opening(kind)),
            _ => return false,
        }
        true
    }

    /// 決定左鍵做什麼的工具：選取、移動、旋轉、檢視、橡皮擦、顏料桶。
    fn dispatch_pointer_tools(&mut self, act: Act) -> bool {
        match act {
            Act::SelectTool => self.select_tool(),
            Act::MoveGizmo => self.show_gizmo(GizmoMode::Move),
            Act::RotateGizmo => self.show_gizmo(GizmoMode::Rotate),
            Act::Nav(mode) => {
                self.chrome.nav = (self.chrome.nav != Some(mode)).then_some(mode);
            }
            Act::Erase => self.arm_or_start(Armed::Erase),
            Act::Paint => {
                // 還沒開過材質區就打開它挑材質
                if self.tray.collapsed || !self.mat.picker.open {
                    self.tray_toggle(TraySection::Material);
                }
                self.arm_or_start(Armed::Paint);
            }
            _ => return false,
        }
        true
    }

    fn show_gizmo(&mut self, mode: GizmoMode) {
        self.gizmo.enabled = true;
        self.gizmo.mode = mode;
        self.gizmo.prompt = None;
    }

    /// 回到選取：草圖中換成草圖的選取工具，否則結束進行中的工具；選取的物體不動。
    fn select_tool(&mut self) {
        if let Some(s) = &mut self.sketch_session {
            s.cancel_step();
            s.set_tool(SketchTool::Select);
            return;
        }
        self.feature_session = None;
        self.feature_preview = None;
        self.pending_verify = None;
        self.gizmo.cancel();
        self.gizmo.prompt = None;
        self.gizmo.enabled = false;
    }

    fn dispatch_panels(&mut self, act: Act, anchor: Rect) -> bool {
        // 建築CAD模式的面板是托盤的一區，同一個入口改成開關那一區
        if self.profile == UiProfile::Architectural
            && let Some(section) = TraySection::from_act(act)
        {
            self.tray_toggle(section);
            return true;
        }
        match act {
            Act::Delete => {
                let ids = self.selection().clone();
                self.sub_sel = None;
                self.exec(Command::Delete { ids });
            }
            Act::Hide => {
                let ids = self.selection().clone();
                self.sub_sel = None;
                self.exec(Command::SetHidden { ids, hidden: true });
            }
            Act::ShowAll => self.exec(Command::ShowAll),
            Act::Material => self.mat.picker.open = !self.mat.picker.open,
            Act::Components => self.components.open = !self.components.open,
            Act::ColorMenu => {
                self.chrome.menu = Some((Menu::Color, anchor.left_bottom() + vec2(0.0, 4.0), true))
            }
            Act::PartsLibrary => self.set_parts_open(!self.parts_open()),
            Act::SharedHoles => self.toggle_shared_window(),
            Act::ThreadHoles => self.toggle_holes_window(),
            Act::Exploded => self.show_exploded = !self.show_exploded,
            Act::ObjectTree => self.show_exploded = true,
            Act::Animation => self.anim_toggle_mode(),
            Act::InteractNodes => self.interact_toggle(),
            Act::InteractTrack => self.interact_track_tool(),
            Act::InteractBlocks => self.blocks_toggle(),
            Act::InteractCamera => self.shots_toggle(),
            Act::InteractScenes => self.scenes_toggle(),
            Act::InteractPlaces => self.places_toggle(),
            Act::InteractGuide => self.guide_toggle(),
            Act::InteractFigures => self.figures_toggle(),
            Act::Export3mf => self.export_3mf(),
            Act::SelectAll => self.select_all(),
            Act::Help => self.chrome.help_open = !self.chrome.help_open,
            Act::AiPanel => self.toggle_ai_panel(),
            _ => return false,
        }
        true
    }


}

impl ChromeCtx<'_> {
    pub(super) fn toggle_menu(&mut self, kind: Menu, pos: Pos2) {
        self.state.menu = match self.state.menu {
            Some((k, ..)) if k == kind => None,
            _ => Some((kind, pos, true)),
        };
    }

    /// 說明按鈕旁的語系選單。debug 建置多一顆「重新載入語系」，改了外部翻譯檔後不用重開程式。
    /// 文字走 `tr`；語言自稱（繁體中文、English）維持原樣，不隨介面語系翻譯。
    pub(super) fn language_menu_ui(&mut self, ui: &mut Ui) {
        let current = self.lang().to_string();
        let mut picked: Option<String> = None;
        egui::ComboBox::from_id_salt("language_menu")
            .selected_text(lang_label(&current))
            .width(92.0)
            .show_ui(ui, |ui| {
                for code in &self.core.available_langs {
                    if ui
                        .selectable_label(*code == current, lang_label(code))
                        .clicked()
                    {
                        picked = Some(code.clone());
                    }
                }
            });
        if let Some(code) = picked {
            self.exits.push(ChromeExit::SetLanguage(code));
        }
        if cfg!(debug_assertions)
            && ui
                .button(self.tr("menu.lang.reload"))
                .on_hover_text(self.tr("menu.lang.reload_tip"))
                .clicked()
        {
            self.exits.push(ChromeExit::ReloadLangs);
        }
    }

    /// 介面模式選單，放在語系選單下面。
    pub(super) fn profile_menu_ui(&mut self, ui: &mut Ui) {
        let current = self.core.profile;
        let mut picked = current;
        let r = egui::ComboBox::from_id_salt("profile_menu")
            .selected_text(self.tr(current.label_key()))
            .width(92.0)
            .show_ui(ui, |ui| {
                for p in UiProfile::ALL {
                    ui.selectable_value(&mut picked, p, self.tr(p.label_key()));
                }
            })
            .response
            .on_hover_text(self.tr("menu.profile.tip"));
        self.state.profile_menu_rect = Some(r.rect);
        if picked != current {
            self.exits.push(ChromeExit::SetProfile(picked));
        }
    }
}
