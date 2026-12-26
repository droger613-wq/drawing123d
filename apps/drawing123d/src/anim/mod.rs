//! 動畫分頁的段落管理、時間軸與工具（0.33.6 起無動作編輯面板）。
//!
//! 所有修改都經 `automation::ops::anim` 規劃成一筆 `Command` 再走 `App::exec`，
//! 所以 CLI／MCP 與桌面、網頁版的行為與存檔一致，每次確認都是一個復原步驟。
//! 數值欄位單擊即可輸入（ui-kit `num_field_value`），確認才寫回文件。
//! 本模組只放子模組宣告與跨檔共用的小工具；面板本體在 `panel`，
//! 時間軸在 `timeline`（右側窄版＋共用片段模型）與
//! `timeline_panel`（底部寬版拖曳編輯），碰撞／物理／爆炸／路徑
//! 分別在同名子模組。

// 邊界：panel 是段落列表本體，timeline/collision/physics/explode/path 各管一個工具區；
// 跨檔共用只放這裡的 WARN 與幾何小函式，其餘狀態都在 App/文件裡。
mod collision_ui;
mod explode_ui;
mod panel;
mod physics_ui;
mod resim_ui;
pub(crate) mod role_ui;
pub(crate) mod stop_ui;
pub(crate) mod path_ui;
mod timeline;
mod timeline_panel;
mod trial_ui;

use crate::anim_export_ui::ExportFocus;
use doc::Doc;
use eframe::egui::{self, Color32};
use geom::{DisplayMesh, SketchRegion, sketch_entities_sig};
use i18n::I18n;
use session::Command;
use std::collections::HashMap;
use viewport::Camera;
use viewport::subpick::SketchPickTarget;

use crate::anim_ctrl::AnimState;

pub(crate) use explode_ui::ExplodeToolAct;
pub(crate) use panel::anim_selection_targets_for;
pub(crate) use timeline::TimelineDrag;

/// anim UI 的唯讀 core：文件、選取、語系、鏡頭與顯示輔助資料。
/// adapter 每段 UI 前組好快照參照，anim 模組不直接碰 App 其他欄位。
pub(crate) struct AnimCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    pub(crate) selection: &'a [String],
    pub(crate) camera: &'a Camera,
    /// 樹狀選到的組裝實例 `(assembly_id, instance_id)`。
    pub(crate) selected_instance: Option<(&'a str, &'a str)>,
    /// 連續圖/MP4 背景工作進行中（匯出入口灰顯用）。
    pub(crate) frames_busy: bool,
    /// 目前顯示用的爆炸百分比（adapter 先算好，避免借用衝突）。
    pub(crate) explode_percent: f64,
    pub(crate) meshes: &'a HashMap<String, DisplayMesh>,
    pub(crate) sketch_regions: &'a HashMap<String, Vec<SketchRegion>>,
}

/// anim UI 的出口：改文件、狀態列、開對話框與選段落都排隊，
/// adapter 在段落接縫依原順序執行，Undo 粒度與順序不變。
pub(crate) enum AnimExit {
    Exec(Command),
    SetOk(String),
    SetErr(String),
    OpenAnimExport { html: bool, focus: ExportFocus },
    OpenFramesDialog,
    OpenMp4Dialog,
    /// 段落存在才選起來（複製/反向/爆炸新段落自動選取）。
    PickClipIfExists(String),
    /// 段落存在才設為目前段落（路徑自動建段落，不重置時間/選取）。
    SetClipIfExists(String),
    /// 選出不在 `before` 裡的新段落（複製/爆炸新段落）。
    PickAddedClip { before: Vec<String> },
    /// 目前段落是 `clip_id` 時把時間夾回段落總長（改秒數/片段操作後）。
    ClampAnimTime { clip_id: String },
}

// 邊界為什麼這樣切：anim UI 以前 impl App，理論上能碰 84 個欄位，
// 實際只用 anim 狀態＋少數唯讀資料。context 把「實際用的」寫成型別，
// 之後誰想多碰一個欄位，先要在 AnimCore 明講，邊界由編譯器守。
// 出口佇列不是為了非同步：adapter 在段落接縫立刻依序執行，
// 只是把「改文件/狀態列/開對話框」從 UI 繪製中分出來，
// Undo 順序與原來逐行 exec 相同，錄製守門仍在 App::exec。
/// anim UI context：只碰自己的 AnimState、唯讀 core 與出口佇列。
pub(crate) struct AnimCtx<'a> {
    pub(crate) state: &'a mut AnimState,
    pub(crate) core: AnimCore<'a>,
    pub(crate) exits: &'a mut Vec<AnimExit>,
}

impl<'a> AnimCtx<'a> {
    pub(crate) fn doc(&self) -> &'a Doc {
        self.core.doc
    }

    pub(crate) fn selection(&self) -> &'a [String] {
        self.core.selection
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

    pub(crate) fn queue_exec(&mut self, cmd: Command) {
        self.exits.push(AnimExit::Exec(cmd));
    }

    pub(crate) fn queue_set_ok(&mut self, msg: impl Into<String>) {
        self.exits.push(AnimExit::SetOk(msg.into()));
    }

    pub(crate) fn queue_set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(AnimExit::SetErr(msg.into()));
    }

    /// 路徑點選用的草圖目標：顯示姿態（動畫預覽或爆炸百分比）下的
    /// 草圖攤平＋已算好的區域，組法與 app/render.rs 的收集一致。
    pub(crate) fn collect_sketch_pick_targets(&self) -> Vec<SketchPickTarget<'_>> {
        crate::anim_ctrl::display_sketches(self.core.doc, self.state, self.core.explode_percent)
            .into_iter()
            .map(|sk| {
                let sig = sketch_entities_sig(&sk.node.entities);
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

const WARN: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);

/// 點到線段的距離（箭頭點選判定）。
fn seg_dist(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() <= 0.0 {
        0.0
    } else {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    };
    p.distance(a + ab * t)
}

/// 向量繞座標軸（0=X、1=Y、2=Z）旋轉 `angle` 弧度，回傳單位向量。
fn rotate_around_axis(v: [f64; 3], axis: usize, angle: f64) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    let out = match axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c],
        1 => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c],
        _ => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]],
    };
    let len = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt();
    if len > 1e-12 {
        [out[0] / len, out[1] / len, out[2] / len]
    } else {
        v
    }
}
