//! 動畫分頁、錄製與播放預覽（0.32.0 M1a）。
//!
//! 錄製不另做一套工具：使用者照平常用 Gizmo、對齊、面貼附、屬性面板擺放物件，
//! 每一步照常進 Undo；這裡比較每一步前後的局部矩陣，用
//! `geom::anim::record::derive_step` 換算成動作。停止時把文件與歷程還原到開始錄製前，
//! 再以一筆 `UpsertAnimClip` 存成段落，所以整段錄製在 Undo 裡只佔一步，模型也回到原位。
//!
//! 播放預覽只改顯示：`display_solids`／`display_sketches` 在預覽中改用動畫姿態，
//! 模型位置不變；任何修改模型的指令都會先結束預覽。
//!
//! 解耦邊界（anim 控制器組）：本檔與 anim_frames／anim_export_ui 共用
//! AnimCtrlCtx，只碰 AnimState、對話框／工作狀態與唯讀 core；
//! 快照／還原／套姿態是 session 交易、改文件走 exec 出口，
//! 都由 app/anim_ui.rs adapter 在原時點執行，單筆 Undo 不變。

use crate::app::{HoverSub, SessionSnapshot, SubSelection};
use geom::viewer_html::{ViewerLang, ViewerStyle};
use std::path::PathBuf;
use crate::app::view_settings::ViewSettings;
use viewport::Camera;
use viewport_gpu::CaptureRequest;
use doc::{Doc, FlatSketch, FlatSolid};
use eframe::egui::{self, Color32, RichText, Ui};
use geom::anim::eval::{Evaluator, Poses};
use geom::anim::math::M4;
use geom::anim::record::{StepHint, derive_step};
use geom::anim::timing::{clip_duration, clip_time};
use geom::anim::{
    ActionKind, AnimAction, AnimClip, AnimDiag, AnimScene, AnimTarget, LoopMode, PlaySettings,
    StartPose,
};
use glam::{DMat4, DQuat, DVec3};
use session::Command;
use std::rc::Rc;
use ui_kit::LIGHT_CAD;

/// 錄下一步操作的預設時長（秒）。
const STEP_SECONDS: f64 = 1.0;

/// 錄製中的一步：做完後的場景與換算出的動作。
struct RecStep {
    after: AnimScene,
    actions: Vec<AnimAction>,
}

/// 錄製狀態。
pub(crate) struct Recorder {
    /// 接續錄製的段落 id；新段落為 `None`。
    append_to: Option<String>,
    /// 開始錄製前的整份快照，停止或取消時還原（邊界內封裝）。
    snapshot: SessionSnapshot,
    /// 錄製起點的場景（接續錄製時已套上原段落的終點姿態）。
    base: AnimScene,
    steps: Vec<RecStep>,
    /// 錄製中按「復原」收起的步驟，供「重做」放回。
    redo: Vec<RecStep>,
    /// 上一次看到的歷程累計步數。
    last_pushes: u64,
    /// 這一步的操作內容（旋轉角度），執行成功後換算時用。
    hint: Option<StepHint>,
}

impl Recorder {
    fn current(&self) -> &AnimScene {
        self.steps.last().map(|s| &s.after).unwrap_or(&self.base)
    }

    fn action_count(&self) -> usize {
        self.steps.iter().map(|s| s.actions.len()).sum()
    }

    /// 開始錄製前的快照（adapter 還原交易用，欄位本身不公開）。
    pub(crate) fn snapshot(&self) -> &SessionSnapshot {
        &self.snapshot
    }
}

/// 預覽中的姿態快取。
pub(crate) struct PoseCache {
    key: (u64, String, u64),
    pub(crate) scene: Rc<AnimScene>,
    pub(crate) poses: Rc<Poses>,
    pub(crate) diags: Vec<AnimDiag>,
}

/// 底部工具列可以直接跳到的動畫分頁區段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnimSection {
    Path,
    Explode,
    Physics,
    Collision,
}

#[derive(Default)]
pub(crate) struct AnimState {
    /// 停靠面板「動畫」分頁的開關旗標（見 dock.rs）。
    pub(crate) open: bool,
    /// 動畫模式：底部工具列與時間軸顯示、建模功能灰顯。
    /// 和分頁旗標分開，停靠面板收起或切到別的分頁時模式仍在，按「完成動畫」才離開。
    pub(crate) mode: bool,
    /// 要把動畫分頁捲到哪一區，附剩餘幀數（區段展開有動畫，要多捲幾幀）。
    pub(crate) focus: Option<(AnimSection, u8)>,
    /// 目前選的段落 id。
    pub(crate) clip: Option<String>,
    /// 段落時間（秒），時間軸滑桿的值。
    pub(crate) t: f64,
    /// 播放用時鐘（循環、往返時會超過段落長度）。
    clock: f64,
    pub(crate) playing: bool,
    /// 關閉「接續播放下一段」時為真（0.38.1）；預設 false＝接續播放開啟，
    /// 段落播完（播一次模式）自動依清單順序播下一段、跳過 0 秒空段落。
    pub(crate) play_next_off: bool,
    /// 是否以動畫姿態顯示（播放、拖時間軸時為真；「歸位」或改模型後回到模型位置）。
    pub(crate) previewing: bool,
    pub(crate) rec: Option<Recorder>,
    pose: Option<PoseCache>,
    last_time: Option<f64>,
    /// 改名中的段落：(段落 id, 輸入框文字)。
    pub(crate) rename: Option<(String, String)>,
    /// 動作列表中選取的動作 id（Ctrl／Shift 點選可多選）。
    pub(crate) sel: Vec<String>,
    /// 爆炸轉動畫的百分比與時長。
    pub(crate) explode: Option<(f64, f64)>,
    /// 沿路徑移動的編輯狀態（M1c）。
    pub(crate) path: Option<crate::anim::path_ui::PathEdit>,
    /// 碰撞檢查（0.33.0 P1）：接觸容差 mm、忽略配對文字。
    pub(crate) collision_tol: f64,
    pub(crate) collision_ignore: String,
    /// 碰撞形狀策略（mesh／hull／convex）。
    pub(crate) collision_shape: automation::collision::ShapeMode,
    /// 背景檢查的取消與進度控制。
    pub(crate) collision_ctl: Option<std::sync::Arc<automation::collision::Control>>,
    /// 接觸點 overlay 標記：(時間, 世界座標, 標籤)。
    pub(crate) collision_marker: Option<(f64, [f64; 3], String)>,
    /// 檢查結果（已格式化成顯示行）。
    pub(crate) collision_lines: Option<Vec<String>>,
    /// 逐動作「碰到就停」的背景計算狀態。
    pub(crate) stop: crate::anim::stop_ui::StopState,
    /// 背景檢查中的接收端（桌面）；WASM 同步算完直接填結果。
    pub(crate) collision_job:
        Option<std::sync::mpsc::Receiver<Result<automation::collision::CollisionReport, String>>>,
    /// 物理模擬（0.35.0；0.38.0 簡化）：面板只留模擬時間、重力百分比與
    /// 反彈係數。摩擦固定 0.5、密度固定 1000 kg/m³，都不顯示欄位。
    /// 這裡的反彈係數是「尚無物件設定時」的預設值：面板改值會寫入文件
    /// 設定（全部物件），新設為動態的物件也套用它。
    pub(crate) physics_restitution: f64,
    /// 正在編輯反彈方向的物件（0.38.0）；`None` 不顯示箭頭 overlay。
    pub(crate) physics_bounce_edit: Option<AnimTarget>,
    /// 反彈方向三軸環拖曳中：(軸 0/1/2, 上一幀螢幕角度, 目前方向草稿)。
    pub(crate) physics_bounce_ring_drag: Option<(usize, f32, [f64; 3])>,
    pub(crate) physics_lines: Option<Vec<String>>,
    /// 正在重算的物理片段 (段落 id, 動作 id)。
    pub(crate) physics_redo: Option<(String, String)>,
    pub(crate) physics_ctl: Option<std::sync::Arc<automation::collision::Control>>,
    pub(crate) physics_job:
        Option<std::sync::mpsc::Receiver<Result<automation::physics::PhysicsOutcome, String>>>,
    /// 這次模擬完成後是否烘焙寫入（false = 只預覽）。
    pub(crate) physics_bake_pending: bool,
    /// 面板勾選「另開新段落」：模擬從靜止姿態起跑並另存一段。
    pub(crate) physics_new_clip: bool,
    /// 這次烘焙是否加入目前段落最後（false = 烘焙成新段落）。
    pub(crate) physics_append_pending: bool,
    /// 預覽中的烘焙段落（in-memory，未存入文件）。
    pub(crate) physics_preview: Option<AnimClip>,
    /// 爆炸方向箭頭顯示開關（0.33.5）與選取的箭頭 (組裝 id, 物件 id)。
    pub(crate) explode_arrows: bool,
    pub(crate) explode_arrow_sel: Option<(Option<String>, String)>,
    /// 原點三軸環拖曳中：(軸 0/1/2, 上一幀螢幕角度, 目前方向草稿)。
    pub(crate) explode_ring_drag: Option<(usize, f32, [f64; 3])>,
    /// MP4（CPU 擬真）背景算繪工作（0.36.0，桌面）；WASM 同步算完直接下載。
    pub(crate) mp4_job: Option<crate::anim_frames::Mp4Job>,
    /// 底部寬版時間軸收起（預設展開，選到段落就顯示；入口在
    /// 右側動畫面板與底部標題列，收起後仍找得到）。
    pub(crate) timeline_collapsed: bool,
    /// 底部時間軸縮放倍率（1＝符合寬度，0 視為 1）與捲動起點（秒）。
    pub(crate) timeline_zoom: f64,
    pub(crate) timeline_scroll: f64,
    /// 底部時間軸拖曳中狀態（放開才送一筆 Command）。
    pub(crate) timeline_drag: Option<crate::anim::TimelineDrag>,
}

impl AnimState {
    /// 預覽中且有算好的姿態時回傳；錄製中一律顯示模型本身。
    pub(crate) fn active_pose(&self) -> Option<&PoseCache> {
        if self.previewing && self.rec.is_none() {
            self.pose.as_ref()
        } else {
            None
        }
    }

    /// 錄製或預覽時不顯示爆炸（錄製要比對真實位置，預覽改由動畫控制位置）。
    pub(crate) fn suppresses_explode(&self) -> bool {
        self.rec.is_some() || self.previewing
    }

    pub(crate) fn focused(&self, section: AnimSection) -> bool {
        self.focus.is_some_and(|(s, _)| s == section)
    }

    pub(crate) fn recording(&self) -> bool {
        self.rec.is_some()
    }

    // 模擬預覽是暫時段落，播放時優先於文件段落；結束預覽一定要一併丟掉，
    // 否則之後按「開始播放」播的還是模擬結果。
    fn stop_preview(&mut self) {
        self.previewing = false;
        self.playing = false;
        self.physics_preview = None;
    }

    /// 按「開始播放」時先處理模擬預覽：暫停在中途就接著播（回 true）；
    /// 已經播完就丟掉，改從頭播選中的段落（回 false）。
    pub(crate) fn resume_or_drop_physics_preview(&mut self) -> bool {
        let Some(total) = self.physics_preview.as_ref().map(clip_duration) else {
            return false;
        };
        if self.t < total - 1e-9 {
            self.set_clock(self.t);
            self.playing = true;
            self.previewing = true;
            return true;
        }
        self.stop_preview();
        self.t = 0.0;
        false
    }

    pub(crate) fn stop_preview_pub(&mut self) {
        self.stop_preview();
    }

    /// 「歸位」：結束預覽（含試跑暫存段落），時間回到開頭。
    pub(crate) fn home(&mut self) {
        self.stop_preview();
        self.t = 0.0;
        self.set_clock(0.0);
    }

    pub(crate) fn set_clock(&mut self, t: f64) {
        self.clock = t;
    }
}

/// 錄製控制列的 Area id；提示訊息要靠它避開停止／取消鈕。
pub(crate) const REC_BAR_ID: &str = "anim_rec_bar";

/// 顯示用的實體攤平：預覽中套動畫姿態，否則照爆炸百分比。
pub(crate) fn display_solids<'a>(
    doc: &'a Doc,
    anim: &AnimState,
    explode: f64,
) -> Vec<FlatSolid<'a>> {
    match anim.active_pose() {
        Some(p) => doc.flatten_posed(false, &p.scene, &p.poses),
        None => doc.flatten_display_at(false, explode),
    }
}

/// 顯示用的草圖攤平：預覽中套動畫姿態，否則照爆炸百分比。
pub(crate) fn display_sketches<'a>(
    doc: &'a Doc,
    anim: &AnimState,
    explode: f64,
) -> Vec<FlatSketch<'a>> {
    match anim.active_pose() {
        Some(p) => doc.sketches_posed(false, &p.scene, &p.poses),
        None => doc.sketches_display_at(false, explode),
    }
}

/// 指令會不會改到模型（動畫段落的增刪改不算，預覽可以繼續）。
pub(crate) fn ends_preview(cmd: &Command) -> bool {
    !matches!(
        cmd,
        Command::UpsertAnimClip { .. }
            | Command::DeleteAnimClip { .. }
            | Command::MoveAnimClip { .. }
            | Command::SetPhysics { .. }
            | Command::Copy { .. }
    )
}

/// 改段落內容的指令：預覽可以繼續，但暫存的模擬預覽已經過時。
pub(crate) fn edits_clip(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::UpsertAnimClip { .. }
            | Command::DeleteAnimClip { .. }
            | Command::MoveAnimClip { .. }
    )
}

/// 一步執行前需要記下的事。
pub(crate) enum RecKind {
    Undo,
    Redo,
    Other,
}

/// 世界座標中的變換 `delta` 作用在組裝實例上：新的實例矩陣 `A⁻¹·Δ·A·M`。
fn instance_after(asm_world: DMat4, inst: &M4, delta: DMat4) -> M4 {
    (asm_world.inverse() * delta * asm_world * DMat4::from_cols_array(inst)).to_cols_array()
}


/// anim 控制器 core：唯讀文件／語系與蒸餾旗標。adapter 每段操作前組好，
/// 控制器三檔（anim_ctrl／anim_frames／anim_export_ui）不直接碰 App 其他欄位。
pub(crate) struct AnimCtrlCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a i18n::I18n,
    pub(crate) doc_rev: u64,
    pub(crate) history_pushes: u64,
    pub(crate) part_editing: bool,
    pub(crate) shared_editing: bool,
    pub(crate) sketch_active: bool,
    pub(crate) feature_active: bool,
    pub(crate) vp_px: (u32, u32),
    pub(crate) view: ViewSettings,
    pub(crate) save_name_open: bool,
}

/// 指令執行後收尾（比照 parts 組 ExecThen）：停止錄製存段落成功
/// 才把目前段落切到新段落，判斷方式與解耦前相同（exec 後看狀態列）。
pub(crate) enum AnimCtrlAfter {
    StopRecording(String),
}

/// anim 控制器出口：改文件、狀態列、錄製交易（快照／還原）、播放閘門、
/// 擷取請求與匯出提交都排隊，adapter 依原順序執行，Undo 粒度不變。
/// 錄製開始／停止不能在 context 內完成：快照、套終點姿態、還原文件
/// 都是 session 交易，必須由 composition root 在正確時點做，
/// context 只負責檢查、組段落與狀態本身。
pub(crate) enum AnimCtrlExit {
    SetOk(String),
    SetErr(String),
    Exec(Command),
    ExecThen(Command, AnimCtrlAfter),
    BumpDocRev,
    BeginRecording { append: bool },
    RestoreRecording { stop: bool },
    PlayGate { total: f64, loop_once: bool },
    RequestCapture(CaptureRequest),
    ExportGlbStatic(Option<PathBuf>),
    SubmitAnimExport {
        path: Option<PathBuf>,
        html: bool,
        lang: ViewerLang,
        style: ViewerStyle,
        plan: doc::anim_export::AnimExportPlan,
        msg: String,
    },
}

/// anim 控制器 context：錄製／播放狀態、連續圖與匯出對話框／工作、
/// 鏡頭與選取等明示借入的欄位，加上唯讀 core 與出口佇列。
/// 為什麼三檔共用一個：連續圖工作會改 anim 預覽狀態、匯出對話框讀
/// play_next_off、MP4 工作掛在 AnimState 裡，分開只會把互相呼叫
/// 變成出口往返（比照 holes／parts 組）。
pub(crate) struct AnimCtrlCtx<'a> {
    pub(crate) state: &'a mut AnimState,
    pub(crate) frames_dialog: &'a mut Option<crate::anim_frames::FramesDialog>,
    pub(crate) frames_job: &'a mut Option<crate::anim_frames::FramesJob>,
    pub(crate) anim_export_dialog: &'a mut Option<crate::anim_export_ui::AnimExportDialog>,
    pub(crate) camera: &'a mut Camera,
    pub(crate) selection: &'a mut Vec<String>,
    pub(crate) selected_instance: &'a mut Option<(String, String)>,
    pub(crate) sub_sel: &'a mut Option<SubSelection>,
    pub(crate) hover_sub: &'a mut Option<HoverSub>,
    pub(crate) hovered_top_id: &'a mut Option<String>,
    pub(crate) core: AnimCtrlCore<'a>,
    pub(crate) exits: &'a mut Vec<AnimCtrlExit>,
}

impl<'a> AnimCtrlCtx<'a> {
    pub(crate) fn doc(&self) -> &'a Doc {
        self.core.doc
    }
    pub(crate) fn selection(&self) -> &[String] {
        self.selection
    }
    pub(crate) fn i18n(&self) -> &'a i18n::I18n {
        self.core.i18n
    }
    pub(crate) fn tr(&self, key: &'a str) -> &'a str {
        self.core.i18n.t(key)
    }
    pub(crate) fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }
    pub(crate) fn lang(&self) -> &'a str {
        self.core.i18n.current_lang()
    }
    pub(crate) fn set_ok(&mut self, msg: impl Into<String>) {
        self.exits.push(AnimCtrlExit::SetOk(msg.into()));
    }
    pub(crate) fn set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(AnimCtrlExit::SetErr(msg.into()));
    }
    pub(crate) fn exec(&mut self, cmd: Command) {
        self.exits.push(AnimCtrlExit::Exec(cmd));
    }
    pub(crate) fn request_capture(&mut self, req: CaptureRequest) {
        self.exits.push(AnimCtrlExit::RequestCapture(req));
    }
}

/// 錄製中選到的組裝實例判定（context 與 adapter 共用同一套）：
/// 選取只有一個組裝、樹狀選了其中一個實例時才成立。
pub(crate) fn anim_rec_instance_for(
    recording: bool,
    selected_instance: Option<(String, String)>,
    selection: &[String],
) -> Option<(String, String)> {
    if !recording {
        return None;
    }
    let (aid, iid) = selected_instance?;
    (selection.len() == 1 && selection[0] == aid).then_some((aid, iid))
}

impl<'a> AnimCtrlCtx<'a> {
    /// 錄製中選到的組裝實例：選取只有一個組裝、樹狀選了其中一個實例時。
    pub(crate) fn anim_rec_instance(&self) -> Option<(String, String)> {
        anim_rec_instance_for(
            self.state.rec.is_some(),
            self.selected_instance.clone(),
            self.selection,
        )
    }

    /// 錄製中送指令前的檢查：只允許擺放類指令；組裝裡選了單一零件時把移動、
    /// 旋轉改成只動那個零件。回傳要實際執行的指令。
    pub(crate) fn anim_guard(&mut self, cmd: Command) -> Result<Command, String> {
        let Some(rec) = self.state.rec.as_ref() else {
            return Ok(cmd);
        };
        let inst = self.anim_rec_instance();
        let asm_world = |doc: &Doc, aid: &str| {
            doc
                .anim_scene_nodes()
                .rest_world(&AnimTarget::node(aid))
                .map(|m| DMat4::from_cols_array(&m))
        };
        let inst_matrix = |doc: &Doc, aid: &str, iid: &str| {
            doc
                .assembly(aid)
                .and_then(|a| a.instances.iter().find(|i| i.id == iid))
                .map(|i| i.matrix)
        };
        let mut hint = None;
        let out = match cmd {
            Command::Undo if rec.steps.is_empty() => {
                return Err(self.tr("err.anim.rec_undo_start").to_owned());
            }
            Command::Redo if rec.redo.is_empty() => {
                return Err(self.tr("err.anim.rec_redo").to_owned());
            }
            Command::Undo | Command::Redo => cmd,
            Command::Translate { ids, delta } => match &inst {
                Some((aid, iid)) if ids.len() == 1 && &ids[0] == aid => {
                    let (Some(aw), Some(m)) = (asm_world(self.doc(), aid), inst_matrix(self.doc(), aid, iid))
                    else {
                        return Err(self.tr("err.anim.rec_instance").to_owned());
                    };
                    Command::SetInstanceMatrix {
                        assembly_id: aid.clone(),
                        instance_id: iid.clone(),
                        matrix: instance_after(
                            aw,
                            &m,
                            DMat4::from_translation(DVec3::from_array(delta)),
                        ),
                    }
                }
                _ => Command::Translate { ids, delta },
            },
            Command::Rotate {
                ids,
                axis,
                angle_deg,
                pivot,
            } => {
                let on_instance =
                    matches!(&inst, Some((aid, _)) if ids.len() == 1 && &ids[0] == aid);
                let targets = match (&inst, on_instance) {
                    (Some((aid, iid)), true) => vec![AnimTarget::instance(aid, iid)],
                    _ => ids.iter().map(AnimTarget::node).collect(),
                };
                hint = Some(StepHint::Rotate {
                    axis_world: axis,
                    angle_deg,
                    pivot_world: pivot,
                    targets,
                });
                match (&inst, on_instance) {
                    (Some((aid, iid)), true) => {
                        let (Some(aw), Some(m)) =
                            (asm_world(self.doc(), aid), inst_matrix(self.doc(), aid, iid))
                        else {
                            return Err(self.tr("err.anim.rec_instance").to_owned());
                        };
                        let ax = DVec3::from_array(axis).normalize_or_zero();
                        if ax == DVec3::ZERO {
                            return Err(self.tr("err.anim.rec_instance").to_owned());
                        }
                        let p = DVec3::from_array(pivot);
                        let delta = DMat4::from_translation(p)
                            * DMat4::from_quat(DQuat::from_axis_angle(ax, angle_deg.to_radians()))
                            * DMat4::from_translation(-p);
                        Command::SetInstanceMatrix {
                            assembly_id: aid.clone(),
                            instance_id: iid.clone(),
                            matrix: instance_after(aw, &m, delta),
                        }
                    }
                    _ => Command::Rotate {
                        ids,
                        axis,
                        angle_deg,
                        pivot,
                    },
                }
            }
            Command::Scale { ids, .. } if matches!(&inst, Some((aid, _)) if ids.len() == 1 && &ids[0] == aid) =>
            {
                return Err(self.tr("err.anim.rec_instance_scale").to_owned());
            }
            c @ (Command::Scale { .. }
            | Command::SetTransform { .. }
            | Command::Align { .. }
            | Command::SnapFace { .. }
            | Command::SetInstanceMatrix { .. }
            | Command::Copy { .. }) => c,
            _ => return Err(self.tr("err.anim.rec_blocked").to_owned()),
        };
        if let Some(rec) = self.state.rec.as_mut() {
            rec.hint = hint;
        }
        Ok(out)
    }

    /// 指令執行成功後更新錄製步驟。
    pub(crate) fn anim_after_exec(&mut self, kind: RecKind) {
        let pushes = self.core.history_pushes;
        // after 要讀 doc()（借整個 self），先在借 rec 之前算好
        let after = match kind {
            RecKind::Other
                if self
                    .state
                    .rec
                    .as_ref()
                    .is_some_and(|rec| pushes != rec.last_pushes) =>
            {
                Some(self.doc().anim_scene_nodes())
            }
            _ => None,
        };
        let Some(rec) = self.state.rec.as_mut() else {
            return;
        };
        let hint = rec.hint.take();
        match kind {
            RecKind::Undo => {
                if let Some(s) = rec.steps.pop() {
                    rec.redo.push(s);
                }
            }
            RecKind::Redo => {
                if let Some(s) = rec.redo.pop() {
                    rec.steps.push(s);
                }
            }
            RecKind::Other => {
                if let Some(after) = after {
                    let mut next = || doc::new_id("act");
                    let actions = derive_step(
                        rec.current(),
                        &after,
                        hint.as_ref(),
                        &mut next,
                        STEP_SECONDS,
                    );
                    rec.steps.push(RecStep { after, actions });
                    rec.redo.clear();
                }
            }
        }
        rec.last_pushes = pushes;
    }

    /// 指令失敗時丟掉這一步的操作內容。
    pub(crate) fn anim_exec_failed(&mut self) {
        if let Some(rec) = self.state.rec.as_mut() {
            rec.hint = None;
        }
    }

    /// 開始錄製。`append` 為真時接在目前段落後面：先把模型擺到段落終點再錄。
    /// 忙碌檢查在這裡做；收工具、快照、套終點姿態是 session 交易，
    /// 排出口給 adapter 做完再回呼 `anim_begin_recording`，順序不變。
    pub(crate) fn anim_start_recording(&mut self, append: bool) {
        if self.state.rec.is_some() {
            return;
        }
        if self.core.part_editing || self.core.shared_editing {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        self.exits.push(AnimCtrlExit::BeginRecording { append });
    }

    /// adapter 做完錄製前交易（收工具、快照、接續錄製套終點姿態）後
    /// 建立錄製狀態；base 場景在此刻讀文件，才是套完姿態的起點。
    pub(crate) fn anim_begin_recording(
        &mut self,
        snapshot: SessionSnapshot,
        append_to: Option<String>,
    ) {
        self.state.stop_preview();
        self.state.rec = Some(Recorder {
            append_to,
            snapshot,
            base: self.doc().anim_scene_nodes(),
            steps: Vec::new(),
            redo: Vec::new(),
            last_pushes: self.core.history_pushes,
            hint: None,
        });
        self.exits.push(AnimCtrlExit::BumpDocRev);
        self.set_ok(self.tr("msg.anim.rec_started").to_owned());
    }

    /// 取出錄製狀態（adapter 還原快照交易用）。
    pub(crate) fn anim_take_recorder(&mut self) -> Option<Recorder> {
        self.state.rec.take()
    }

    /// 取消錄製：模型回到原位，不存段落。還原交易排出口給 adapter。
    pub(crate) fn anim_cancel_recording(&mut self) {
        if self.state.rec.is_some() {
            self.exits
                .push(AnimCtrlExit::RestoreRecording { stop: false });
        }
    }

    /// 停止錄製：模型回到原位，錄到的動作存成段落（單筆 Undo）。
    /// 還原交易排出口給 adapter，還原後回呼 `anim_finish_stop` 組段落。
    pub(crate) fn anim_stop_recording(&mut self) {
        if self.state.rec.is_some() {
            self.exits
                .push(AnimCtrlExit::RestoreRecording { stop: true });
        }
    }

    /// adapter 還原快照後組段落並排 exec；成功才切目前段落（ExecThen）。
    pub(crate) fn anim_finish_stop(&mut self, rec: Recorder) {
        let actions: Vec<AnimAction> = rec.steps.into_iter().flat_map(|s| s.actions).collect();
        if actions.is_empty() {
            self.set_err(self.tr("msg.anim.rec_empty").to_owned());
            return;
        }
        let scene = self.doc().anim_scene_nodes();
        let clip = match rec
            .append_to
            .as_deref()
            .and_then(|id| self.doc().anim_clip(id))
        {
            Some(old) => {
                let mut clip = old.clone();
                let new_targets: Vec<AnimTarget> = actions
                    .iter()
                    .flat_map(|a| a.all_targets())
                    .filter(|t| clip.start_pose(t).is_none())
                    .collect();
                clip.actions.extend(actions);
                clip.play.stop_at = None; // 接續錄製追加後清除舊碰撞停點
                add_start_poses(&mut clip, &rec.base, &new_targets);
                clip
            }
            None => {
                let n = self.doc().anim_clips.len() + 1;
                let mut clip = AnimClip {
                    id: doc::new_id("clip"),
                    name: self.tr_args("panel.anim.default_name", &[("n", &n.to_string())]),
                    actions,
                    start_poses: Vec::new(),
                    play: PlaySettings::default(),
                };
                let targets = clip.controlled();
                add_start_poses(&mut clip, &scene, &targets);
                clip
            }
        };
        let id = clip.id.clone();
        self.exits.push(AnimCtrlExit::ExecThen(
            Command::UpsertAnimClip { clip },
            AnimCtrlAfter::StopRecording(id),
        ));
    }

    /// 每幀開頭：推進播放時間、更新預覽姿態。
    pub(crate) fn anim_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let dt = self
            .state
            .last_time
            .map(|l| (now - l).clamp(0.0, 0.25))
            .unwrap_or(0.0);
        self.state.last_time = Some(now);
        // 物理預覽段落（in-memory）：優先於文件段落播放，播完停在終點。
        if let Some(clip) = self.state.physics_preview.clone() {
            let total = clip_duration(&clip);
            if self.state.playing {
                self.state.clock += dt;
                self.state.t = self.state.clock.min(total);
                if self.state.clock >= total {
                    self.state.playing = false;
                    self.state.t = total;
                }
                ctx.request_repaint();
            }
            if self.state.previewing && self.state.rec.is_none() {
                let key = (
                    self.core.doc_rev,
                    format!("{}#physics-preview", clip.id),
                    self.state.t.to_bits(),
                );
                if self.state.pose.as_ref().map(|p| &p.key) != Some(&key) {
                    let scene = self.doc().anim_scene();
                    let (poses, diags) = {
                        let ev = Evaluator::new(&scene, &clip);
                        (ev.eval(self.state.t), ev.diags)
                    };
                    self.state.pose = Some(PoseCache {
                        key,
                        scene: Rc::new(scene),
                        poses: Rc::new(poses),
                        diags,
                    });
                }
            }
            return;
        }
        // 段落被刪掉（復原、開新檔）：清掉選取
        if let Some(id) = &self.state.clip
            && self.doc().anim_clip(id).is_none()
        {
            self.state.clip = None;
            self.state.stop_preview();
            self.state.pose = None;
        }
        if self.state.clip.is_none()
            && let Some(first) = self.doc().anim_clips.first()
        {
            self.state.clip = Some(first.id.clone());
            self.state.t = 0.0;
            self.state.set_clock(0.0);
        }
        let Some(clip) = self
            .state
            .clip
            .as_ref()
            .and_then(|id| self.doc().anim_clip(id))
        else {
            self.state.stop_preview();
            return;
        };
        let total = clip_duration(clip);
        let mode = clip.play.loop_mode;
        let clip_id = clip.id.clone();
        // 接續播放的下一段先算好：改 anim 狀態時不能還借著 clip
        // （0.38.1，預設開啟）：依段落清單順序找下一段非空段落直接
        // 接著播（跳過 0 秒空段落），例如物理烘焙段播完自動接下一段；
        // 沒有下一段才停在終點。
        let next_clip = if self.state.play_next_off {
            None
        } else {
            let clips = &self.doc().anim_clips;
            clips
                .iter()
                .position(|c| c.id == clip_id)
                .and_then(|i| {
                    clips[i + 1..]
                        .iter()
                        .find(|c| clip_duration(c) > 1e-9)
                        .map(|c| c.id.clone())
                })
        };
        if self.state.playing {
            self.state.clock += dt;
            self.state.t = clip_time(mode, total, self.state.clock);
            if mode == LoopMode::Once && self.state.clock >= total {
                let next = next_clip;
                match next {
                    Some(next_id) => {
                        let overflow = (self.state.clock - total).max(0.0);
                        self.state.clip = Some(next_id);
                        self.state.sel.clear();
                        self.state.clock = overflow;
                        self.state.t = overflow;
                        self.state.previewing = true;
                    }
                    None => {
                        self.state.playing = false;
                        self.state.t = total;
                    }
                }
            }
            ctx.request_repaint();
        }
        // 預覽姿態用原 clip_id 重取段落評估：推進播放時不能還借著 clip
        // （doc() 借整個 self），借用在抽完 total/mode/clip_id 後就結束。
        if self.state.previewing
            && self.state.rec.is_none()
            && let Some(clip) = self.doc().anim_clip(&clip_id)
        {
            let key = (self.core.doc_rev, clip_id, self.state.t.to_bits());
            if self.state.pose.as_ref().map(|p| &p.key) != Some(&key) {
                let scene = self.doc().anim_scene();
                let (poses, diags) = {
                    let ev = Evaluator::new(&scene, clip);
                    (ev.eval(self.state.t), ev.diags)
                };
                let pose = PoseCache {
                    key,
                    scene: Rc::new(scene),
                    poses: Rc::new(poses),
                    diags,
                };
                self.state.pose = Some(pose);
            }
        }
    }

    /// 錄製中的浮動控制列（停靠面板收起時也看得到）。
    pub(crate) fn anim_rec_bar_ui(&mut self, ctx: &egui::Context) {
        let Some(rec) = self.state.rec.as_ref() else {
            return;
        };
        let count = rec.action_count();
        let label = self.tr_args("panel.anim.rec_bar", &[("count", &count.to_string())]);
        let hint = self.tr("panel.anim.rec_hint").to_owned();
        let stop = self.tr("panel.anim.stop").to_owned();
        let cancel = self.tr("panel.anim.cancel").to_owned();
        let mut act = None;
        egui::Area::new(egui::Id::unique(REC_BAR_ID))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 96.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(Color32::from_rgb(0xFF, 0xF4, 0xF2))
                    .stroke(egui::Stroke::new(1.5, Color32::from_rgb(0xD9, 0x3A, 0x2B)))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("●").color(Color32::from_rgb(0xD9, 0x3A, 0x2B)));
                            ui.label(RichText::new(label).strong());
                            if ui.button(RichText::new(stop).strong()).clicked() {
                                act = Some(true);
                            }
                            if ui.button(cancel).clicked() {
                                act = Some(false);
                            }
                        });
                        ui.label(RichText::new(hint).size(11.0).color(LIGHT_CAD.muted));
                    });
            });
        match act {
            Some(true) => self.anim_stop_recording(),
            Some(false) => self.anim_cancel_recording(),
            None => {}
        }
    }

    /// 停靠面板「動畫」分頁的錄製中狀態列；錄製中回 true（adapter
    /// 就此停住，不畫段落列表），入口與灰顯與解耦前相同。
    pub(crate) fn anim_recording_panel_ui(&mut self, ui: &mut Ui) -> bool {
        if self.state.rec.is_none() {
            return false;
        }
        ui.label(RichText::new(self.tr("panel.anim.rec_in_panel")).color(LIGHT_CAD.muted));
        ui.horizontal(|ui| {
            if ui
                .button(RichText::new(self.tr("panel.anim.stop")).strong())
                .clicked()
            {
                self.anim_stop_recording();
            }
            if ui.button(self.tr("panel.anim.cancel")).clicked() {
                self.anim_cancel_recording();
            }
        });
        true
    }

    /// 錄製／接續錄製按鈕（底部動畫工具列，入口常駐；
    /// 接續錄製沒選段落時灰顯，理由見 hover 說明）。
    pub(crate) fn anim_record_buttons_ui(&mut self, ui: &mut Ui) {
        if ui
            .button(RichText::new(self.tr("panel.anim.record")).strong())
            .on_hover_text(self.tr("panel.anim.record_tip"))
            .clicked()
        {
            self.anim_start_recording(false);
        }
        let can_append = self.state.clip.is_some();
        if ui
            .add_enabled(
                can_append,
                egui::Button::new(self.tr("panel.anim.record_append")),
            )
            .on_hover_text(self.tr("panel.anim.record_append_tip"))
            .clicked()
        {
            self.anim_start_recording(true);
        }
    }

    /// 播放控制（底部動畫工具列）：沒有段落時灰顯，不消失。
    pub(crate) fn anim_transport_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self
            .state
            .clip
            .as_ref()
            .and_then(|id| self.doc().anim_clip(id))
            .cloned()
        else {
            for key in ["panel.anim.play", "panel.anim.pause"] {
                ui.add_enabled(false, egui::Button::new(self.tr(key)));
            }
            // 第一次試跑時還沒有段落，也要回得去。
            let trial = self.state.physics_preview.is_some();
            let home = egui::Button::new(self.tr("panel.anim.home"));
            if ui.add_enabled(trial, home).clicked() {
                self.state.home();
            }
            return;
        };
        let total = clip_duration(&clip);
        // 開始與暫停分開常駐顯示，不用同一個按鈕切換文字。
        if ui
            .add_enabled(
                !self.state.playing,
                egui::Button::new(self.tr("panel.anim.play")),
            )
            .clicked()
        {
            // 碰撞閘門在 anim UI context 裡，排出口給 adapter
            // 判定，通過才開始播放（停在終點時從頭播的規則在 adapter）。
            self.exits.push(AnimCtrlExit::PlayGate {
                total,
                loop_once: clip.play.loop_mode == LoopMode::Once,
            });
        }
        if ui
            .add_enabled(
                self.state.playing,
                egui::Button::new(self.tr("panel.anim.pause")),
            )
            .clicked()
        {
            self.state.playing = false;
        }
        if ui
            .button(self.tr("panel.anim.home"))
            .on_hover_text(self.tr("panel.anim.home_tip"))
            .clicked()
        {
            self.state.home();
        }
        let modes = [
            (LoopMode::Once, "panel.anim.loop_once"),
            (LoopMode::Loop, "panel.anim.loop_loop"),
            (LoopMode::PingPong, "panel.anim.loop_pingpong"),
        ];
        let cur = clip.play.loop_mode;
        let mut picked = cur;
        egui::ComboBox::from_id_salt("anim_loop_mode")
            .selected_text(
                self.tr(modes.iter().find(|m| m.0 == cur).map(|m| m.1).unwrap_or("")),
            )
            .show_ui(ui, |ui| {
                for (m, key) in modes {
                    ui.selectable_value(&mut picked, m, self.tr(key));
                }
            });
        if picked != cur {
            let mut c = clip.clone();
            c.play.loop_mode = picked;
            self.exec(Command::UpsertAnimClip { clip: c });
        }
    }

    pub(crate) fn anim_playback_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self
            .state
            .clip
            .as_ref()
            .and_then(|id| self.doc().anim_clip(id))
            .cloned()
        else {
            return;
        };
        let total = clip_duration(&clip);
        // 接續播放下一段（0.38.1）：預設開啟，入口常駐可見。
        let mut play_next = !self.state.play_next_off;
        if ui
            .checkbox(&mut play_next, self.tr("panel.anim.play_next"))
            .on_hover_text(self.tr("panel.anim.play_next_tip"))
            .changed()
        {
            self.state.play_next_off = !play_next;
        }
        let mut t = self.state.t;
        let resp = ui.add(
            egui::Slider::new(&mut t, 0.0..=total.max(1e-6))
                .text(self.tr("panel.anim.seconds"))
                .fixed_decimals(2),
        );
        // 不能用 resp.changed() 判斷使用者拖曳：fixed_decimals(2) 會把播放中的
        // t 四捨五入到小數第二位，egui 因此標成 changed，播放第一幀就被自己暫停（定格）。
        // 只認使用者實際操作：拖曳、點按，或聚焦後用鍵盤／輸入改值。
        let scrubbed = resp.dragged() || resp.clicked() || (resp.changed() && resp.has_focus());
        if scrubbed {
            self.state.physics_preview = None;
            self.state.t = t;
            self.state.set_clock(t);
            self.state.playing = false;
            self.state.previewing = true;
        }
        let status = if self.state.previewing {
            self.tr("panel.anim.state_preview")
        } else {
            self.tr("panel.anim.state_model")
        };
        ui.label(RichText::new(status).size(11.0).color(LIGHT_CAD.muted));
        if let Some(p) = self.state.active_pose()
            && !p.diags.is_empty()
        {
            let n = p.diags.len().to_string();
            ui.label(
                RichText::new(self.tr_args("panel.anim.diags", &[("count", &n)]))
                    .size(11.0)
                    .color(Color32::from_rgb(0xB4, 0x53, 0x09)),
            );
        }
        if ui
            .button(self.tr("panel.anim.apply_pose"))
            .on_hover_text(self.tr("panel.anim.apply_pose_tip"))
            .clicked()
        {
            let t = self.state.t;
            self.exec(Command::ApplyAnimPose {
                clip_id: clip.id.clone(),
                t,
            });
        }
    }
}

/// 補上新受控目標的起始姿態（錄製起點的局部矩陣）。
fn add_start_poses(clip: &mut AnimClip, scene: &AnimScene, targets: &[AnimTarget]) {
    for t in targets {
        if clip.start_pose(t).is_some() {
            continue;
        }
        if let Some(n) = scene.nodes.get(t) {
            clip.start_poses.push(StartPose {
                target: t.clone(),
                local: n.rest_local,
            });
        }
    }
}

pub(crate) fn kind_key(kind: &ActionKind) -> &'static str {
    match kind {
        ActionKind::Move { .. } => "panel.anim.kind_move",
        ActionKind::Rotate { .. } => "panel.anim.kind_rotate",
        ActionKind::Scale { .. } => "panel.anim.kind_scale",
        ActionKind::Pose { .. } => "panel.anim.kind_pose",
        ActionKind::Path(_) => "panel.anim.kind_path",
        ActionKind::Sampled { .. } => "panel.anim.kind_sampled",
        ActionKind::Dwell => "panel.anim.kind_dwell",
        ActionKind::Group { .. } => "panel.anim.kind_group",
    }
}

pub(crate) fn target_names(scene: &AnimScene, a: &AnimAction) -> String {
    let names: Vec<String> = a
        .all_targets()
        .iter()
        .map(|t| {
            scene
                .nodes
                .get(t)
                .map(|n| n.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| t.leaf_id().to_owned())
        })
        .collect();
    let mut s = names.iter().take(3).cloned().collect::<Vec<_>>().join("、");
    if names.len() > 3 {
        s.push_str(&format!(" +{}", names.len() - 3));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use geom::{PrimKind, Transform};

    fn add_box(app: &mut App) -> String {
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        app.selection()
            .first()
            .cloned()
            .expect("放置後應自動選取新物件")
    }

    fn pos(app: &App, id: &str) -> [f64; 3] {
        app.doc().get(id).expect("物件存在").transform().p
    }

    fn only_clip(app: &App) -> AnimClip {
        assert_eq!(app.doc().anim_clips.len(), 1);
        app.doc().anim_clips[0].clone()
    }

    fn local_at(app: &App, clip: &str, t: f64, target: &AnimTarget) -> DMat4 {
        let (_, poses, _) = app.doc().anim_pose(clip, t).expect("段落存在");
        DMat4::from_cols_array(&poses.local[target])
    }

    #[test]
    fn stop_restores_the_model_and_saves_one_undo_step() {
        let mut app = App::new();
        let id = add_box(&mut app);
        let undo_before = app.history_undo_len();
        app.anim_start_recording(false);
        assert!(app.anim.recording());
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [100.0, 0.0, 0.0],
        });
        assert!(!app.status_is_err(), "{}", app.status());
        assert!(
            (pos(&app, &id)[0] - 100.0).abs() < 1e-9,
            "錄製中模型照常移動"
        );
        app.exec(Command::Rotate {
            ids: vec![id.clone()],
            axis: [0.0, 0.0, 1.0],
            angle_deg: 270.0,
            pivot: [100.0, 0.0, 0.0],
        });
        assert!(!app.status_is_err(), "{}", app.status());
        app.anim_stop_recording();
        assert!(!app.anim.recording());
        assert!(!app.status_is_err(), "{}", app.status());
        // 歸位：模型回到開始錄製前
        assert!(pos(&app, &id)[0].abs() < 1e-9);
        assert_eq!(
            app.history_undo_len(),
            undo_before + 1,
            "整段錄製只佔一步復原"
        );
        let clip = only_clip(&app);
        assert_eq!(clip.actions.len(), 2);
        assert!(matches!(clip.actions[0].kind, ActionKind::Move { .. }));
        match &clip.actions[1].kind {
            ActionKind::Rotate { angle_deg, .. } => assert!(
                (angle_deg.abs() - 270.0).abs() < 1e-6,
                "保留 270°，不縮成 -90°"
            ),
            k => panic!("第二步應為旋轉：{k:?}"),
        }
        // 播到終點：在 100 處、轉了 270°
        let end = clip_duration(&clip);
        let m = local_at(&app, &clip.id, end, &AnimTarget::node(&id));
        assert!((m.w_axis.x - 100.0).abs() < 1e-6, "{m:?}");
        assert!(
            (m.x_axis.y - (-1.0)).abs() < 1e-6,
            "270° 後 X 軸指向 -Y：{m:?}"
        );
        // 復原一步：段落消失，模型仍在原位
        app.exec(Command::Undo);
        assert!(app.doc().anim_clips.is_empty());
        assert!(pos(&app, &id)[0].abs() < 1e-9);
    }

    #[test]
    fn undo_while_recording_drops_the_last_step_and_cannot_go_past_start() {
        let mut app = App::new();
        let id = add_box(&mut app);
        app.anim_start_recording(false);
        app.exec(Command::Undo);
        assert!(app.status_is_err(), "開始前的步驟不能復原");
        assert_eq!(app.doc().flatten(true).len(), 1);
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [10.0, 0.0, 0.0],
        });
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [0.0, 20.0, 0.0],
        });
        app.exec(Command::Undo);
        assert!(!app.status_is_err(), "{}", app.status());
        app.exec(Command::Redo);
        assert!(!app.status_is_err(), "{}", app.status());
        app.exec(Command::Undo);
        // 改值：復原再做一次（屬性面板直接打數字的流程）
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [0.0, 0.0, 30.0],
        });
        app.anim_stop_recording();
        let clip = only_clip(&app);
        assert_eq!(clip.actions.len(), 2);
        let end = clip_duration(&clip);
        let m = local_at(&app, &clip.id, end, &AnimTarget::node(&id));
        assert!(
            (m.w_axis - glam::DVec4::new(10.0, 0.0, 30.0, 1.0)).length() < 1e-6,
            "{m:?}"
        );
    }

    #[test]
    fn modelling_is_blocked_while_recording_and_cancel_restores() {
        let mut app = App::new();
        let id = add_box(&mut app);
        app.anim_start_recording(false);
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        assert!(app.status_is_err());
        assert_eq!(app.doc().flatten(true).len(), 1);
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [5.0, 0.0, 0.0],
        });
        app.anim_cancel_recording();
        assert!(!app.anim.recording());
        assert!(app.doc().anim_clips.is_empty());
        assert!(pos(&app, &id)[0].abs() < 1e-9);
    }

    #[test]
    fn empty_recording_saves_nothing() {
        let mut app = App::new();
        add_box(&mut app);
        app.anim_start_recording(false);
        app.anim_stop_recording();
        assert!(app.doc().anim_clips.is_empty());
    }

    #[test]
    fn continue_recording_starts_from_the_end_pose_and_appends() {
        let mut app = App::new();
        let a = add_box(&mut app);
        let b = add_box(&mut app);
        app.anim_start_recording(false);
        app.exec(Command::Translate {
            ids: vec![a.clone()],
            delta: [50.0, 0.0, 0.0],
        });
        app.anim_stop_recording();
        let clip_id = only_clip(&app).id;
        app.anim.clip = Some(clip_id.clone());
        app.anim_start_recording(true);
        assert!(
            (pos(&app, &a)[0] - 50.0).abs() < 1e-9,
            "接續錄製從段落終點開始"
        );
        app.exec(Command::Translate {
            ids: vec![b.clone()],
            delta: [0.0, 0.0, 40.0],
        });
        app.anim_stop_recording();
        assert!(pos(&app, &a)[0].abs() < 1e-9, "停止後歸位");
        let clip = only_clip(&app);
        assert_eq!(clip.id, clip_id);
        assert_eq!(clip.actions.len(), 2);
        let end = clip_duration(&clip);
        assert!(
            (local_at(&app, &clip.id, end, &AnimTarget::node(&a))
                .w_axis
                .x
                - 50.0)
                .abs()
                < 1e-6
        );
        assert!(
            (local_at(&app, &clip.id, end, &AnimTarget::node(&b))
                .w_axis
                .z
                - 40.0)
                .abs()
                < 1e-6
        );
        // 前半段 b 還沒動
        assert!(
            local_at(&app, &clip.id, 0.5, &AnimTarget::node(&b))
                .w_axis
                .z
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn preview_shows_pose_without_moving_the_model_and_editing_ends_it() {
        let mut app = App::new();
        let id = add_box(&mut app);
        app.anim_start_recording(false);
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [80.0, 0.0, 0.0],
        });
        app.anim_stop_recording();
        let ctx = egui::Context::default();
        app.anim_tick(&ctx);
        let clip = only_clip(&app);
        app.anim.clip = Some(clip.id.clone());
        app.anim.t = clip_duration(&clip);
        app.anim.previewing = true;
        app.anim_tick(&ctx);
        let shown = display_solids(app.doc(), &app.anim, 0.0);
        let w = shown.iter().find(|f| f.id == id).expect("顯示中").world;
        assert!((w.w_axis.x - 80.0).abs() < 1e-6, "預覽顯示動畫終點");
        assert!(pos(&app, &id)[0].abs() < 1e-9, "模型本身沒動");
        assert_eq!(app.explode_percent(), 0.0);
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [1.0, 0.0, 0.0],
        });
        assert!(!app.anim.previewing, "改模型就結束預覽");
        // 設為目前位置
        app.exec(Command::ApplyAnimPose {
            clip_id: clip.id.clone(),
            t: clip_duration(&clip),
        });
        assert!((pos(&app, &id)[0] - 80.0).abs() < 1e-6);
    }

    /// 做一段方塊移動的段落，再放一個更短的暫時模擬預覽，停在 `t`。
    fn with_physics_preview(app: &mut App, t: f64) -> f64 {
        let id = add_box(app);
        app.anim_start_recording(false);
        app.exec(Command::Translate {
            ids: vec![id],
            delta: [80.0, 0.0, 0.0],
        });
        app.anim_stop_recording();
        let clip = only_clip(app);
        let mut preview = clip.clone();
        for a in &mut preview.actions {
            a.duration = 0.5;
        }
        let total = clip_duration(&preview);
        app.anim.clip = Some(clip.id);
        app.anim.physics_preview = Some(preview);
        app.anim.t = t;
        app.anim.previewing = true;
        total
    }

    fn press_play(app: &mut App) {
        let clip = only_clip(app);
        app.apply_play_gate(clip_duration(&clip), true);
    }

    #[test]
    fn home_then_play_plays_the_selected_clip_not_the_physics_preview() {
        // 迴歸：模擬預覽後按歸位再播放，播的還是模擬預覽。
        let mut app = App::new();
        with_physics_preview(&mut app, 0.2);
        app.anim.stop_preview_pub();
        app.anim.t = 0.0;
        assert!(app.anim.physics_preview.is_none(), "歸位要丟掉模擬預覽");
        press_play(&mut app);
        assert!(app.anim.playing);
        assert!(app.anim.physics_preview.is_none());
    }

    #[test]
    fn home_leaves_a_trial_run_that_has_no_clip_yet() {
        // 迴歸：第一次試跑還沒有段落，「歸位」灰顯，畫面停在落下後的位置。
        let mut app = App::new();
        with_physics_preview(&mut app, 0.2);
        let clip = only_clip(&app);
        app.exec(Command::DeleteAnimClip { id: clip.id.clone() });
        app.anim.clip = None;
        app.anim.physics_preview = Some(clip);
        app.anim.previewing = true;
        app.anim.home();
        assert!(app.anim.physics_preview.is_none() && !app.anim.previewing);
        assert!(app.anim.t.abs() < 1e-9);
    }

    #[test]
    fn play_after_finished_physics_preview_starts_the_selected_clip() {
        let mut app = App::new();
        let total = with_physics_preview(&mut app, 0.5);
        assert!((total - 0.5).abs() < 1e-9);
        press_play(&mut app);
        assert!(app.anim.physics_preview.is_none());
        assert!(app.anim.playing);
        assert!(app.anim.t.abs() < 1e-9, "從段落開頭播");
    }

    #[test]
    fn play_resumes_a_paused_physics_preview() {
        let mut app = App::new();
        with_physics_preview(&mut app, 0.2);
        press_play(&mut app);
        assert!(app.anim.physics_preview.is_some());
        assert!(app.anim.playing);
        assert!((app.anim.t - 0.2).abs() < 1e-9);
    }

    #[test]
    fn editing_model_or_clip_drops_the_physics_preview() {
        let mut app = App::new();
        with_physics_preview(&mut app, 0.2);
        let id = app.doc().nodes[0].id().to_owned();
        app.exec(Command::Translate {
            ids: vec![id],
            delta: [1.0, 0.0, 0.0],
        });
        assert!(app.anim.physics_preview.is_none(), "改模型");
        let clip = only_clip(&app);
        app.anim.physics_preview = Some(clip.clone());
        app.exec(Command::UpsertAnimClip { clip });
        assert!(app.anim.physics_preview.is_none(), "改段落");
    }

    #[test]
    fn playback_slider_rounding_does_not_pause_playback() {
        // 迴歸：fixed_decimals(2) 滑桿會把播放中的 t 四捨五入並標 changed，
        // 舊碼因此在播放第一幀就把自己暫停（畫面定格、按鈕跳回「播放」）。
        let mut app = App::new();
        let id = add_box(&mut app);
        app.anim_start_recording(false);
        app.exec(Command::Translate {
            ids: vec![id],
            delta: [80.0, 0.0, 0.0],
        });
        app.anim_stop_recording();
        let clip = only_clip(&app);
        app.anim.clip = Some(clip.id.clone());
        app.anim.t = 0.123_456;
        app.anim.clock = app.anim.t;
        app.anim.playing = true;
        app.anim.previewing = true;
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.anim_playback_ui(ui));
        out.textures_delta.clear();
        assert!(app.anim.playing, "滑桿四捨五入不能暫停播放");
    }

    fn add_assembly(app: &mut App) -> (String, String, String) {
        let node: doc::AssemblyNode = serde_json::from_value(serde_json::json!({
            "id": "asm_t1",
            "name": "櫃子",
            "t": serde_json::to_value(Transform::default()).unwrap(),
            "source_name": "x.step",
            "source_hash": "0",
            "data": "",
            "protos": [{"proto_id": 0}],
            "instances": [
                {"id": "inst_t1", "proto_id": 0, "matrix": DMat4::IDENTITY.to_cols_array()},
                {"id": "inst_t2", "proto_id": 0, "matrix": DMat4::from_translation(DVec3::new(0.0, 50.0, 0.0)).to_cols_array()}
            ]
        }))
        .expect("組裝節點");
        app.doc_mut_for_tests().nodes.push(doc::SceneNode::Assembly(node));
        ("asm_t1".into(), "inst_t1".into(), "inst_t2".into())
    }

    #[test]
    fn recording_a_part_inside_an_assembly_moves_only_that_part() {
        let mut app = App::new();
        let (aid, i1, i2) = add_assembly(&mut app);
        *app.selection_mut() = vec![aid.clone()];
        app.set_selected_instance(Some((aid.clone(), i1.clone())));
        app.anim_start_recording(false);
        app.exec(Command::Translate {
            ids: vec![aid.clone()],
            delta: [30.0, 0.0, 0.0],
        });
        assert!(!app.status_is_err(), "{}", app.status());
        app.exec(Command::Rotate {
            ids: vec![aid.clone()],
            axis: [0.0, 0.0, 1.0],
            angle_deg: 90.0,
            pivot: [30.0, 0.0, 0.0],
        });
        assert!(!app.status_is_err(), "{}", app.status());
        app.exec(Command::Scale {
            ids: vec![aid.clone()],
            factor: [2.0; 3],
            pivot: None,
        });
        assert!(app.status_is_err(), "組裝裡的零件不能單獨縮放");
        app.anim_stop_recording();
        let clip = only_clip(&app);
        let end = clip_duration(&clip);
        let m1 = local_at(&app, &clip.id, end, &AnimTarget::instance(&aid, &i1));
        assert!((m1.w_axis.x - 30.0).abs() < 1e-6, "{m1:?}");
        assert!((m1.x_axis.y - 1.0).abs() < 1e-6, "{m1:?}");
        let (_, poses, _) = app.doc().anim_pose(&clip.id, end).unwrap();
        assert!(
            !poses.local.contains_key(&AnimTarget::instance(&aid, &i2)),
            "另一個零件不受影響"
        );
        assert!(
            !poses.local.contains_key(&AnimTarget::node(&aid)),
            "組裝本身不受影響"
        );
        // 歸位
        let a = app.doc().assembly(&aid).unwrap();
        assert_eq!(a.instances[0].matrix, DMat4::IDENTITY.to_cols_array());
    }
}
