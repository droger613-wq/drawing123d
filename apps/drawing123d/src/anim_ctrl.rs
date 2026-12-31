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

mod playback;
mod record;

use crate::app::{HoverSub, SessionSnapshot, SubSelection};
use crate::app::view_settings::ViewSettings;
use doc::{Doc, FlatSketch, FlatSolid};
use geom::anim::eval::Poses;
use geom::anim::record::StepHint;
use geom::anim::timing::clip_duration;
use geom::anim::{ActionKind, AnimAction, AnimClip, AnimDiag, AnimScene, AnimTarget};
use geom::viewer_html::{ViewerLang, ViewerStyle};
use glam::DMat4;
use session::Command;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use viewport::Camera;
use viewport_gpu::CaptureRequest;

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
    pub(crate) look: Rc<PlayLook>,
}

/// 試玩積木時物件的樣子，以實體、零件或草圖的編號記錄。
#[derive(Clone, Default)]
pub(crate) struct PlayLook {
    pub(crate) hidden: HashSet<String>,
    /// `#rrggbb`；換色時不套材質。
    pub(crate) color: HashMap<String, String>,
    pub(crate) copies: Vec<CopyLook>,
}

/// 畫面上多出來的一塊：照 `source` 的樣子畫在 `world`。
#[derive(Clone)]
pub(crate) struct CopyLook {
    pub(crate) id: String,
    pub(crate) source: String,
    pub(crate) world: DMat4,
}

impl PoseCache {
    /// 不隨時間變的姿態（互動節點用）。
    pub(crate) fn fixed(scene: Rc<AnimScene>, poses: Poses) -> Self {
        Self { key: (0, String::new(), 0), scene, poses: Rc::new(poses), diags: Vec::new(), look: Rc::default() }
    }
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
    /// 解說的一步只播自己選的段落，播完停住。
    pub(crate) solo: bool,
    /// 是否以動畫姿態顯示（播放、拖時間軸時為真；「歸位」或改模型後回到模型位置）。
    pub(crate) previewing: bool,
    pub(crate) rec: Option<Recorder>,
    pose: Option<PoseCache>,
    /// 互動節點放置或預覽時的姿態，優先於動畫。
    pub(crate) interact_pose: Option<PoseCache>,
    /// 解說的人物演出中的姿態，已經疊在動畫上面。
    pub(crate) act_pose: Option<PoseCache>,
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
    /// 在畫面上點零件設定角色時，目前選的角色；`None` 不接手點擊。
    pub(crate) physics_brush: Option<geom::physics::BodyKind>,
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
        let act = self.act_pose.as_ref().filter(|_| self.rec.is_none());
        self.interact_pose.as_ref().or(act).or_else(|| self.clip_pose())
    }

    /// 只有動畫的姿態。
    pub(crate) fn clip_pose(&self) -> Option<&PoseCache> {
        self.pose.as_ref().filter(|_| self.previewing && self.rec.is_none())
    }

    /// 試玩積木時換上的顏色。
    pub(crate) fn play_color(&self, id: &str) -> Option<&str> {
        self.interact_pose.as_ref()?.look.color.get(id).map(String::as_str)
    }

    /// 錄製或預覽時不顯示爆炸（錄製要比對真實位置，預覽改由動畫控制位置）。
    pub(crate) fn suppresses_explode(&self) -> bool {
        self.rec.is_some() || self.previewing || self.interact_pose.is_some() || self.act_pose.is_some()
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
        self.solo = false;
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

/// `#rrggbb` → 0～1 的紅綠藍。
pub(crate) fn rgb(hex: &str) -> Option<[f32; 3]> {
    let n = u32::from_str_radix(hex.strip_prefix('#').filter(|h| h.len() == 6)?, 16).ok()?;
    Some([16, 8, 0].map(|k| (n >> k & 255) as f32 / 255.0))
}

/// 錄製控制列的 Area id；提示訊息要靠它避開停止／取消鈕。
pub(crate) const REC_BAR_ID: &str = "anim_rec_bar";

/// 顯示用的實體攤平：預覽中套動畫姿態，否則照爆炸百分比。
pub(crate) fn display_solids<'a>(
    doc: &'a Doc,
    anim: &'a AnimState,
    explode: f64,
) -> Vec<FlatSolid<'a>> {
    match anim.active_pose() {
        Some(p) => {
            let mut out = doc.flatten_posed(false, &p.scene, &p.poses);
            let copies: Vec<_> = p.look.copies.iter().filter_map(|c| copy_of(&out, c)).collect();
            out.extend(copies);
            out.retain(|f| !p.look.hidden.contains(f.id));
            for f in &mut out {
                if let Some(c) = p.look.color.get(f.id) {
                    f.color = c.clone().into();
                    f.mat = None;
                }
            }
            out
        }
        None => doc.flatten_display_at(false, explode),
    }
}

fn copy_of<'a>(all: &[FlatSolid<'a>], c: &'a CopyLook) -> Option<FlatSolid<'a>> {
    let source = all.iter().find(|f| f.id == c.source)?;
    Some(FlatSolid { id: &c.id, top_id: &c.id, instance_id: None, hidden: false, world: c.world, ..source.clone() })
}

/// 顯示用的草圖攤平：預覽中套動畫姿態，否則照爆炸百分比。
pub(crate) fn display_sketches<'a>(
    doc: &'a Doc,
    anim: &AnimState,
    explode: f64,
) -> Vec<FlatSketch<'a>> {
    match anim.active_pose() {
        Some(p) => {
            let mut out = doc.sketches_posed(false, &p.scene, &p.poses);
            out.retain(|s| !p.look.hidden.contains(&s.node.id));
            out
        }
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
            | Command::UpsertInteractNode { .. }
            | Command::DeleteInteractNode { .. }
            | Command::SetInteractCamera { .. }
            | Command::SetInteractPlaces { .. }
            | Command::SetGuide { .. }
            | Command::SetRig { .. }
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
        guide: Option<serde_json::Value>,
        msg: String,
    },
    SubmitScenesExport {
        path: Option<PathBuf>,
        lang: ViewerLang,
        style: ViewerStyle,
        /// Bevy 專案要哪些部分；HTML 是 `None`。
        bevy: Option<geom::bevy_project::BevyPart>,
        plan: doc::scenes_export::ScenesPlan,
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
mod tests;
