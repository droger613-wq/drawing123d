//! input context 模式的唯讀 core、出口與 context 本體。
//!
//! input 只碰自己的 InputState＋唯讀 core，跨領域效果（改文件、
//! 選取、開特徵、取消其他工具…）一律排進 InputExit，
//! 由 app/input_ui adapter 在段落接縫依原順序執行。

use std::collections::HashMap;

use doc::Doc;
use geom::sketch_constraints::SketchConstraint;
use geom::{Axis3D, DisplayMesh, LengthUnit, SketchEntity, SketchRegion, Transform};
use glam::{DMat4, DVec3, Vec3};
use i18n::I18n;
use session::Command;
use viewport::subpick::{SketchPickTarget, SolidPickTarget};
use viewport::{Camera, PickHit};

use super::state::{Armed, InputState};
use crate::anim_ctrl::AnimState;
use crate::chrome::Act;
use crate::feature_ctrl::FeatureSession;
use crate::gizmo_ctrl::{CustomPivot, GizmoNumericPrompt};
use crate::sketch_ctrl::SketchTool;
use crate::{PickFilter, SubSelection};

/// arrange 工具種類的蒸餾值：input 只需要分派，不碰工具本體。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrangeKind {
    Align,
    Snap,
    Pattern,
    Measure,
    Resize,
    Mesh,
    Nurbs,
}

/// 特徵種類的蒸餾值（提示文字、拾取過濾、點擊分派用）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FeatureTag {
    Extrude,
    Revolve,
    FaceExtrude,
    Fillet,
    Chamfer,
    Shell,
    EdgeTweak,
    Text,
}

/// 草圖 session 的唯讀快照：input 判斷需要的欄位才進來。
pub(crate) struct SketchCore {
    pub(crate) sketch_id: String,
    pub(crate) tool: SketchTool,
    pub(crate) draft_pts: Vec<[f64; 2]>,
    pub(crate) hover_local: Option<[f64; 2]>,
    pub(crate) drag_active: bool,
    /// `cancel_step()` 是否會取消掉一層（Esc 分層判斷用，adapter 先算）。
    pub(crate) cancel_step_would: bool,
    /// 游標提示文字（Select 工具為 None；adapter 先翻譯好）。
    pub(crate) hint: Option<String>,
}

/// 特徵點擊加選/取消需要的目前清單（複本，改完走出口寫回）。
#[derive(Clone)]
pub(crate) struct FeaturePickCore {
    pub(crate) solid_id: String,
    pub(crate) edges: Vec<u32>,
    pub(crate) faces: Vec<u32>,
    pub(crate) points: Vec<[f64; 3]>,
    pub(crate) world: DMat4,
}

/// 特徵 session 的唯讀快照。
pub(crate) struct FeatureCore {
    pub(crate) tag: FeatureTag,
    pub(crate) verify_pending: bool,
    /// 旋轉成形：(草圖 id, 草圖世界矩陣)，點直線當軸用。
    pub(crate) revolve: Option<(String, DMat4)>,
    pub(crate) pick: Option<FeaturePickCore>,
}

/// input 的唯讀 core：文件、選取、語系、鏡頭與各領域狀態快照。
/// adapter 每段前組好，input 模組不直接碰 App 其他欄位；
/// 狀態蒸餾成值，不外借領域狀態（anim/meshes/regions 是顯示輔助參照）。
pub(crate) struct InputCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    pub(crate) selection: &'a [String],
    pub(crate) camera: &'a Camera,
    pub(crate) sub_sel: &'a Option<SubSelection>,
    pub(crate) sketch_regions: &'a HashMap<String, Vec<SketchRegion>>,
    pub(crate) meshes: &'a HashMap<String, DisplayMesh>,
    pub(crate) anim: &'a AnimState,
    pub(crate) unit: LengthUnit,
    pub(crate) profile: crate::UiProfile,
    pub(crate) doc_rev: u64,
    pub(crate) pick_filter: PickFilter,
    pub(crate) help_open: bool,
    pub(crate) nav_open: bool,
    /// 匯入/單位/STEP 分流/匯出格式/截圖對話框任一開著（快速鍵讓路）。
    pub(crate) modal_dialog_open: bool,
    pub(crate) place_label_key: Option<&'static str>,
    pub(crate) scale_open: bool,
    pub(crate) arrange: Option<ArrangeKind>,
    pub(crate) arrange_hint: Option<String>,
    pub(crate) sketch: Option<SketchCore>,
    pub(crate) feature: Option<FeatureCore>,
    pub(crate) gizmo_enabled: bool,
    /// 剛用把手複製完，還能改距離與份數。
    pub(crate) copy_series: bool,
    pub(crate) gizmo_dragging: bool,
    pub(crate) gizmo_prompt_open: bool,
    pub(crate) gizmo_custom_pivot: Option<DVec3>,
    pub(crate) mat_picker_open: bool,
    pub(crate) anim_path_picking: bool,
    pub(crate) anim_role_picking: bool,
    pub(crate) holes_armed: bool,
    pub(crate) shared_armed: bool,
    pub(crate) snap_enabled: bool,
    pub(crate) snap_grid_step: f64,
    pub(crate) explode_percent: f64,
    pub(crate) default_sketch_transform: Transform,
}

/// input 的出口：改文件、狀態列、選取與跨領域分派都排隊，
/// adapter 在段落接縫依原順序執行，Undo 粒度與順序不變。
pub(crate) enum InputExit {
    Exec(Command),
    /// 執行後沒出錯才顯示成功訊息（拖移/草圖拖曳放開）。
    ExecOk { cmd: Command, ok_msg: String },
    ExecSketchWithConstraints {
        sketch_id: String,
        entities: Vec<SketchEntity>,
        constraints: Vec<SketchConstraint>,
        msg: String,
    },
    SetOk(String),
    SetErr(String),
    /// 快速鍵動作，交回 App 的 run_act 分派（錨點 Rect::NOTHING）。
    RunAct(Act),
    FitAll { now: f64 },
    SetHelpOpen(bool),
    SetSelection(Vec<String>),
    ClearSubSel,
    SetSubSel(SubSelection),
    ClearGizmoPrompt,
    GizmoCancel,
    DisableGizmo,
    SetGizmoPrompt(GizmoNumericPrompt),
    SetCustomPivot(CustomPivot),
    ClearNav,
    CloseMatPicker,
    ClearMatLivePreview,
    CancelSharedHoleTool,
    CancelHoleTool,
    StopAnimPathPicking,
    StopAnimRolePicking,
    SketchDragCancel,
    SketchCancelStep,
    ExitSketch,
    SetSketchTool(SketchTool),
    /// 鎖定座標軸方向；`None` 是平行／垂直輪流切換。
    SketchLock(Option<u8>),
    /// 剛複製完時打的距離、角度或 `x5`、`/5`。
    CopySeriesType(String),
    ExitFeature,
    CommitFeature,
    FeatureTypeMain(String),
    CancelArrange,
    NurbsCommit,
    PatternCommit,
    ResizeConfirm,
    MeshEnter,
    PatternType(String),
    /// 進入待選工具前清掉其他編輯狀態（原 arm_or_start 的清除順序）。
    ClearForArm,
    StartArmed(Armed),
    StartSketchAt {
        t: Transform,
        host_id: Option<String>,
        now: f64,
        tool: SketchTool,
    },
    /// 文字面板 session 已在 input 組好，adapter 換上並清草圖/預覽。
    SetTextFeature(Box<FeatureSession>),
    TextReanchor {
        anchor: Vec3,
        normal: Vec3,
        host_id: Option<String>,
        span: Option<(f64, f64)>,
    },
    SetAxisHover(Option<(Vec3, Vec3)>),
    ClearHover,
    SetCustomAxis(Axis3D),
    SetFeatureEdges(Vec<u32>),
    SetFeaturePoints(Vec<[f64; 3]>),
    SetFeatureFaces(Vec<u32>),
    SketchDimCancel,
    /// 尺寸欄 Enter：adapter 把精確點交回草圖 on_click 再套用。
    SketchDimCommit {
        sketch_id: String,
        point: [f64; 2],
        at: Vec3,
    },
}

/// 草圖選面點擊的第一段結果：平面命中要先經 adapter 做面吸附。
pub(crate) enum SketchPlaneStep {
    Done,
    Planar(PickHit),
}

/// 文字定位點擊的第一段結果（同上）。
pub(crate) enum TextPlaceStep {
    Done,
    Planar(PickHit),
}

/// 特徵點擊的第一段結果：文字重定位的平面命中要先做面吸附。
pub(crate) enum FeatureClickStep {
    Done,
    TextPlanar(PickHit),
}

/// 快速鍵處理結果：Enter 完成開放聚合線要 adapter 接草圖 session。
pub(crate) enum ShortcutStep {
    Done,
    EnterSketchFinish(String),
}

// 邊界為什麼這樣切：input 以前 impl App，快捷鍵/Esc 分層/拖曳
// 理論上能碰 84 個欄位，實際只用自己狀態＋各領域的啟用狀態。
// core 把「判斷需要的」蒸餾成值（cancel_step 會不會取消一層、
// 打孔工具是否待挖…adapter 先算），出口佇列把「改其他領域」
// 從判斷中分出來；adapter 在段落接縫立刻依序執行，
// 不是非同步，Undo 順序與原來逐行執行相同。
// 需要答案才能繼續的流程（面吸附、草圖拖曳開始、Enter 完成
// 聚合線、Gizmo 執行後讀狀態）由 adapter 分段：input 先算參數、
// adapter 接 session、再回 input 收尾，判斷邏輯不外移。
/// input context：只碰自己的 InputState、唯讀 core 與出口佇列。
pub(crate) struct InputCtx<'a> {
    pub(crate) state: &'a mut InputState,
    pub(crate) core: InputCore<'a>,
    pub(crate) exits: &'a mut Vec<InputExit>,
}

impl<'a> InputCtx<'a> {
    pub(crate) fn doc(&self) -> &'a Doc {
        self.core.doc
    }

    pub(crate) fn selection(&self) -> &'a [String] {
        self.core.selection
    }

    pub(crate) fn i18n(&self) -> &'a I18n {
        self.core.i18n
    }

    pub(crate) fn tr(&self, key: &'a str) -> &'a str {
        self.core.i18n.t(key)
    }

    pub(crate) fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }

    pub(crate) fn queue(&mut self, exit: InputExit) {
        self.exits.push(exit);
    }

    pub(crate) fn queue_exec(&mut self, cmd: Command) {
        self.queue(InputExit::Exec(cmd));
    }

    pub(crate) fn queue_set_ok(&mut self, msg: impl Into<String>) {
        self.queue(InputExit::SetOk(msg.into()));
    }

    pub(crate) fn queue_set_err(&mut self, msg: impl Into<String>) {
        self.queue(InputExit::SetErr(msg.into()));
    }

    /// 與 app/render.rs 的 collect_solid_pick_targets 同一份收集邏輯
    /// （嚴格版，不用舊網格 fallback）：拾取目標借 core 的顯示資料，
    /// 在 ctx 內組才不用把 App 借用帶進來（anim 批同作法）。
    pub(crate) fn collect_solid_pick_targets(&self) -> Vec<SolidPickTarget<'_>> {
        crate::anim_ctrl::display_solids(self.core.doc, self.core.anim, self.core.explode_percent)
            .into_iter()
            .filter(|flat| self.core.doc.in_open_group(flat.top_id))
            .filter_map(|flat| {
                self.core
                    .meshes
                    .get(&geom::geom_key(&flat.geom))
                    .map(|dm| SolidPickTarget {
                        solid_id: flat.id,
                        top_id: flat.top_id,
                        mesh: dm,
                        model: flat.world.as_mat4(),
                    })
            })
            .collect()
    }

    /// 同上，草圖拾取目標（與 app/render.rs 同邏輯）。
    pub(crate) fn collect_sketch_pick_targets(&self) -> Vec<SketchPickTarget<'_>> {
        crate::anim_ctrl::display_sketches(self.core.doc, self.core.anim, self.core.explode_percent)
            .into_iter()
            .filter(|sk| self.core.doc.in_open_group(sk.top_id))
            .map(|sk| {
                let sig = sk.node.region_sig();
                let regs = self
                    .core
                    .sketch_regions
                    .get(&sig)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                SketchPickTarget {
                    sketch_id: sk.node.id.as_str(),
                    top_id: sk.top_id,
                    world: sk.world,
                    entities: &sk.node.entities,
                    regions: regs,
                }
            })
            .collect()
    }
}
