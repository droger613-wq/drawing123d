//! SketchSession 拖曳求解（端點／邊／本體）與拖曳、自動約束共用幾何 helper。//!
//! 拖曳期間 doc 圖元不動，預覽放在 `SketchDrag::last_good`：求解失敗或
//! Esc 取消只要丟掉預覽就回到拖動前，不需要反向寫入還原；放開時才
//! 回傳 `SketchDragEnd` 讓呼叫端寫一筆 Command。
//!
//! SketchDragKind/SketchDrag/SketchDragEnd 定義在本檔：
//! 拖曳狀態形狀與求解流程同處，SketchSession 只持有 Option<SketchDrag>。

use geom::sketch::{add2, dist2, dot2, entity_id, nearest_entity, polar2, snap_drag_point, snap_points, sub2, SketchSnapKind};
use geom::sketch_constraints::{auto_coincident, auto_orientation, find_point_near, solve, solve_pinned, stretch_line, would_conflict, EndPoint, PointRef, SketchConstraint};
use geom::{SketchEntity};
use i18n::I18n;
use glam::{DMat4, DVec3};
use viewport::subpick::{SketchSnapHit};
use super::SketchSession;

// ---------------------------------------------------------------------------
// Stage 5 拖動求解（v0.18）：拖端點即時求解（選 2）＋拖本體放開時求解（選 3）
// ---------------------------------------------------------------------------

/// 拖曳的三種手勢：抓端點（即時求解）、抓線段邊拉伸、抓其他圖元本體平移。
#[derive(Clone, Debug)]
pub enum SketchDragKind {
    /// 拖某個可參照點（Line 端點、Circle／Arc 圓心、Arc 端點）。
    Endpoint(PointRef),
    /// 拖線段本體沿邊方向拉伸：抓取點較近的那端移動、另一端固定，
    /// 邊長隨拖曳的沿邊位移增減（垂直位移不移動線段）。
    Edge { entity_id: String, moving: EndPoint },
    /// 拖某個圖元本體（非端點、非線段），整顆平移。
    Body { entity_id: String },
}

/// 一次草圖拖曳的狀態。`backup` 是拖動前的圖元（undo 一次回到這裡）；
/// `last_good` 是目前預覽／上一個求解收斂的狀態（端點拖曳每步都解過，
/// 本體拖曳放開前只是平移後的預覽、還沒解過）。
#[derive(Clone, Debug)]
pub struct SketchDrag {
    pub kind: SketchDragKind,
    pub backup: Vec<SketchEntity>,
    pub last_good: Vec<SketchEntity>,
    pub start_local: [f64; 2],
    /// 本體拖曳的吸附錨點（拖動起點對應的參考點）：抓到被拖圖元的端點／
    /// 圓心／中點就用那個點，否則就是抓取點本身（`start_local`）。拖曳中錨點
    /// 的當前位置（`body_anchor + 總位移`）過吸附，位移量以吸附後的差值為準。
    /// 端點拖曳不用這個欄位（填 `start_local` 佔位）。
    pub body_anchor: [f64; 2],
    /// 同一次拖曳內求解失敗的 toast 只跳一次（成功一步後重置，可再跳）。
    pub failed_toast_shown: bool,
}

/// 拖曳放開時的結果：只有 `Commit` 需要寫一個 Command。
#[derive(Clone, Debug)]
pub enum SketchDragEnd {
    /// 沒動（或拖回原位），什麼都不寫。
    NoChange,
    /// 寫這一組圖元（一個 `Command::SetSketchEntities`，undo 一次回到拖動前）。
    Commit(Vec<SketchEntity>),
    /// 邊拉伸放開：寫一個 `Command::StretchSketchEdge`（圖元＋尺寸約束
    /// 同步一起寫、undo 一次回到拖動前），邊長以預覽的最終長度為準。
    CommitEdge { entity_id: String, length: f64, moving: EndPoint },
    /// 放開時求解失敗：已還原拖動前狀態，附 toast 文字。
    Failed(String),
}


impl SketchSession {
    /// 拖曳中有沒有正在顯示的預覽圖元（`build_overlays` 用它取代 doc 圖元顯示）。
    pub fn drag_preview(&self) -> Option<&[SketchEntity]> {
        self.drag.as_ref().map(|d| d.last_good.as_slice())
    }

    /// 是否正在拖曳草圖圖元。
    pub fn drag_active(&self) -> bool {
        self.drag.is_some()
    }

    /// 拖曳開始：端點優先於本體（`find_point_near` 位置反查，容差與
    /// `on_click` 的 Select 判定一致）。命中才回傳 true；沒命中、或已有
    /// 拖曳進行中，回傳 false（呼叫端照常走點擊流程）。
    /// 命中時把被拖圖元設為選取，拖曳高亮才跟得上。
    pub fn drag_start(&mut self, entities: &[SketchEntity], local: [f64; 2], tol: f64) -> bool {
        if self.drag.is_some() {
            return false;
        }
        if let Some(pr) = find_point_near(entities, local, tol) {
            let id = pr.entity.clone();
            self.selected_entity_id = Some(id.clone());
            self.selected_entity_ids = vec![id];
            self.drag = Some(SketchDrag {
                kind: SketchDragKind::Endpoint(pr),
                backup: entities.to_vec(),
                last_good: entities.to_vec(),
                start_local: local,
                body_anchor: local,
                failed_toast_shown: false,
            });
            return true;
        }
        if let Some(e) = nearest_entity(entities, local, tol) {
            let id = entity_id(e).to_owned();
            self.selected_entity_id = Some(id.clone());
            self.selected_entity_ids = vec![id.clone()];
            // 線段本體：邊拉伸（抓取點較近的那端移動、另一端固定）。
            if let SketchEntity::Line { a, b, .. } = e {
                let moving = if dist2(local, *a) <= dist2(local, *b) {
                    EndPoint::Start
                } else {
                    EndPoint::End
                };
                self.drag = Some(SketchDrag {
                    kind: SketchDragKind::Edge { entity_id: id, moving },
                    backup: entities.to_vec(),
                    last_good: entities.to_vec(),
                    start_local: local,
                    body_anchor: local,
                    failed_toast_shown: false,
                });
                return true;
            }
            // 本體拖曳的吸附錨點：抓取點附近（tol 內）的端點／圓心／中點，
            // 抓不到就用抓取點本身（見 `SketchDrag::body_anchor`）。
            let mut body_anchor = local;
            let mut best_d = tol;
            for sp in snap_points(std::slice::from_ref(e)) {
                let d = dist2(local, sp.p);
                if d <= best_d {
                    best_d = d;
                    body_anchor = sp.p;
                }
            }
            self.drag = Some(SketchDrag {
                kind: SketchDragKind::Body { entity_id: id },
                backup: entities.to_vec(),
                last_good: entities.to_vec(),
                start_local: local,
                body_anchor,
                failed_toast_shown: false,
            });
            return true;
        }
        false
    }

    /// 拖曳中的 pointer move。回傳 `Some` 時呼叫端 toast 一次（已節流）。
    /// 端點：目標點先過吸附（`snap_drag_point`，與畫圖 `sketch_snap` 同一
    /// 優先順序：端點／圓心／中點 → 格點，不吸原點、不吸邊線），再改點後在
    /// 工作副本上跑一次 `solve()`，收斂才接受為新的 `last_good`，不收斂就
    /// 留在 `last_good`（rollback 到上一個好的狀態），不寫 Command。
    /// 本體：錨點（`body_anchor`）的當前位置過吸附，整顆圖元按吸附後的總
    /// 位移平移預覽，不跑 solve（放開時才解一次）。
    /// 吸附開關沿用 `snap_enabled`；Alt 按住時暫停吸附（與畫圖 `update_hover`
    /// 的 `alt_no_snap` 一致）。吸附到的點寫進 `hover_snap`，走畫圖同一套
    /// 顯示（viewport 讀它畫 marker 與標籤）；求解失敗時 marker 仍顯示
    /// 瞄準的吸附點，預覽圖元則留在 `last_good`。
    /// 拖曳移動：端點拖曳每步即時求解（解不出就停在上一個收斂位置，
    /// 不讓圖形跳到壞狀態）；本體拖曳只平移預覽、放開才求解，避免
    /// 整顆圖元被約束拉著跑跟不上滑鼠。
    pub fn drag_move(
        &mut self,
        constraints: &[SketchConstraint],
        local: [f64; 2],
        world: DMat4,
        world_per_px: f32,
        alt_no_snap: bool,
        i18n: &I18n,
    ) -> Option<String> {
        let Some(drag) = self.drag.as_ref() else {
            return None;
        };
        // 1. 先吸附（只讀）：吸附來源是目前的 `last_good`（解過的最新位置），
        //    被拖圖元自己排除。回傳吸附後餵給移動邏輯的座標 `eff_local`，
        //    以及要顯示的吸附點 `hit_local`／種類。
        let snap_on = self.snap_enabled && !alt_no_snap;
        let pt_tol = (world_per_px as f64 * 12.0).max(1.0);
        let (eff_local, hit_local, hit_kind) = match &drag.kind {
            SketchDragKind::Endpoint(pr) => {
                let (t, k) = if snap_on {
                    snap_drag_point(&drag.last_good, &pr.entity, local, pt_tol, self.grid_step_mm)
                } else {
                    (local, SketchSnapKind::Free)
                };
                (t, t, k)
            }
            SketchDragKind::Edge { entity_id, moving } => {
                // 先算未吸附的目標端點（固定端 + 沿邊方向 × 新邊長），
                // 再用同一套吸附（端點／圓心／中點 → 格點，排除自己）
                // 吸目標端點，吸附後在移動邏輯裡投影回邊方向算邊長。
                match edge_drag_target(&drag.backup, entity_id, *moving, drag.start_local, local) {
                    Some(target) if snap_on => {
                        let (t, k) = snap_drag_point(
                            &drag.last_good,
                            entity_id,
                            target,
                            pt_tol,
                            self.grid_step_mm,
                        );
                        (t, t, k)
                    }
                    Some(target) => (target, target, SketchSnapKind::Free),
                    None => (local, local, SketchSnapKind::Free),
                }
            }
            SketchDragKind::Body { entity_id } => {
                if snap_on {
                    let cur_anchor = add2(drag.body_anchor, sub2(local, drag.start_local));
                    let (snapped, k) =
                        snap_drag_point(&drag.last_good, entity_id, cur_anchor, pt_tol, self.grid_step_mm);
                    (
                        add2(drag.start_local, sub2(snapped, drag.body_anchor)),
                        snapped,
                        k,
                    )
                } else {
                    (local, local, SketchSnapKind::Free)
                }
            }
        };
        // 2. 顯示：拖曳中 main.rs 不呼叫 `update_hover`，這裡是 `hover_snap`
        //    的唯一寫入者。
        let hit_world =
            world.transform_point3(DVec3::new(hit_local[0], hit_local[1], 0.0)).as_vec3();
        self.hover_snap = Some(SketchSnapHit { local: hit_local, world: hit_world, kind: hit_kind });
        // 3. 沿用既有的移動＋求解邏輯，只是餵吸附後的座標。
        let Some(drag) = self.drag.as_mut() else {
            return None;
        };
        match &drag.kind {
            SketchDragKind::Endpoint(pr) => {
                let mut cand = drag.last_good.clone();
                if !move_point(&mut cand, pr, eff_local) {
                    return None;
                }
                // pin 被拖點：角落要真的跟到游標位置，不要 lag 在目標後面。
                let r = solve_pinned(&mut cand, constraints, Some(pr));
                if r.converged && r.failed.is_empty() {
                    drag.last_good = cand;
                    drag.failed_toast_shown = false;
                    None
                } else if drag.failed_toast_shown {
                    None
                } else {
                    drag.failed_toast_shown = true;
                    Some(i18n.t("msg.sketch.drag_solve_failed").to_owned())
                }
            }
            SketchDragKind::Edge { entity_id, moving } => {
                // 吸附後的目標端點投影回邊方向，得到新邊長；太短就不動。
                let Some(length) =
                    edge_drag_length(&drag.backup, entity_id, *moving, eff_local)
                else {
                    return None;
                };
                if length < 0.1 {
                    return None;
                }
                let mut cand = drag.last_good.clone();
                let mut cons = constraints.to_vec();
                match stretch_line(&mut cand, &mut cons, entity_id, length, *moving) {
                    Ok(()) => {
                        drag.last_good = cand;
                        drag.failed_toast_shown = false;
                        None
                    }
                    Err(_) if drag.failed_toast_shown => None,
                    Err(_) => {
                        drag.failed_toast_shown = true;
                        Some(i18n.t("msg.sketch.drag_solve_failed").to_owned())
                    }
                }
            }
            SketchDragKind::Body { entity_id } => {
                let d = sub2(eff_local, drag.start_local);
                let mut preview = drag.backup.clone();
                if !translate_entity(&mut preview, entity_id, d) {
                    return None;
                }
                drag.last_good = preview;
                drag.failed_toast_shown = false;
                None
            }
        }
    }

    /// 拖曳放開：端點拖曳的 `last_good` 已逐歩解過，直接 commit；
    /// 本體拖曳在這裡跑一次 `solve()`，收斂才 commit，失敗還原＋toast。
    /// 沒變化（或拖回原位）回傳 `NoChange`，不寫 Command。
    pub fn drag_end(&mut self, constraints: &[SketchConstraint], i18n: &I18n) -> SketchDragEnd {
        let Some(drag) = self.drag.take() else {
            return SketchDragEnd::NoChange;
        };
        // 拖曳結束：拖曳中的吸附 marker 清掉，交還給 `update_hover`
        // （下次 hover 移動時重算）；commit／undo 語意不變。
        self.hover_snap = None;
        match drag.kind {
            SketchDragKind::Endpoint(_) => {
                if drag.last_good == drag.backup {
                    SketchDragEnd::NoChange
                } else {
                    SketchDragEnd::Commit(drag.last_good)
                }
            }
            SketchDragKind::Edge { entity_id: edge_id, moving } => {
                if drag.last_good == drag.backup {
                    return SketchDragEnd::NoChange;
                }
                // 以預覽最終邊長 commit（session 會同步尺寸約束一起寫）。
                let length = drag
                    .last_good
                    .iter()
                    .find(|e| entity_id(e) == edge_id)
                    .and_then(|e| match e {
                        SketchEntity::Line { a, b, .. } => Some(dist2(*a, *b)),
                        _ => None,
                    });
                match length {
                    Some(length) if length > 0.0 => SketchDragEnd::CommitEdge {
                        entity_id: edge_id,
                        length,
                        moving,
                    },
                    _ => SketchDragEnd::NoChange,
                }
            }
            SketchDragKind::Body { .. } => {
                if drag.last_good == drag.backup {
                    return SketchDragEnd::NoChange;
                }
                let mut ents = drag.last_good;
                let r = solve(&mut ents, constraints);
                if r.converged && r.failed.is_empty() {
                    SketchDragEnd::Commit(ents)
                } else {
                    SketchDragEnd::Failed(i18n.t("msg.sketch.drag_body_solve_failed").to_owned())
                }
            }
        }
    }

    /// Esc 取消拖曳：丟掉預覽、回到拖動前（doc 本來就沒動過，不用還原寫入），
    /// 拖曳中的吸附 marker 一併清掉。
    pub fn drag_cancel(&mut self) -> bool {
        if self.drag.take().is_some() {
            self.hover_snap = None;
            true
        } else {
            false
        }
    }
}

/// 邊拉伸的幾何：從 `backup` 讀線段，固定端與沿邊方向（固定端→移動端）。
fn edge_drag_frame(
    backup: &[SketchEntity],
    entity_id: &str,
    moving: EndPoint,
) -> Option<([f64; 2], [f64; 2], f64)> {
    let (a, b) = backup.iter().find(|e| entity_id_of(e) == entity_id).and_then(|e| match e {
        SketchEntity::Line { a, b, .. } => Some((*a, *b)),
        _ => None,
    })?;
    let (fixed, cur) = match moving {
        EndPoint::Start => (b, a),
        _ => (a, b),
    };
    let dir = sub2(cur, fixed);
    let len = dist2(fixed, cur);
    if len < 1e-12 {
        return None;
    }
    Some((fixed, [dir[0] / len, dir[1] / len], len))
}

/// 邊拉伸未吸附的目標端點：邊長 = 原邊長 + 拖曳位移的沿邊分量。
fn edge_drag_target(
    backup: &[SketchEntity],
    entity_id: &str,
    moving: EndPoint,
    start_local: [f64; 2],
    local: [f64; 2],
) -> Option<[f64; 2]> {
    let (fixed, dir, len) = edge_drag_frame(backup, entity_id, moving)?;
    let delta = sub2(local, start_local);
    let new_len = len + dot2(delta, dir);
    Some(add2(fixed, [dir[0] * new_len, dir[1] * new_len]))
}

/// 吸附後的目標端點投影回邊方向，得到新邊長。
fn edge_drag_length(
    backup: &[SketchEntity],
    entity_id: &str,
    moving: EndPoint,
    snapped_target: [f64; 2],
) -> Option<f64> {
    let (fixed, dir, _) = edge_drag_frame(backup, entity_id, moving)?;
    Some(dot2(sub2(snapped_target, fixed), dir))
}

/// 圖元 id（`entity_id` 名稱已被參數遮蔽時用這個）。
fn entity_id_of(e: &SketchEntity) -> &str {
    entity_id(e)
}

/// 移動一個可參照點（拖端點用）。與 `sketch_constraints` 內部的 `set_point`
/// 同語意：Line 端點直接改；Circle／Arc 圓心是整顆平移；Arc 端點是整顆平移
/// （圓心跟著端點走，角度、半徑不變——§5(d)，繞圓心轉永遠到不了目標點）。
/// Ellipse／Spline 沒有可參照點，回傳 false。
fn move_point(ents: &mut [SketchEntity], r: &PointRef, v: [f64; 2]) -> bool {
    let Some(e) = ents.iter_mut().find(|e| entity_id(e) == r.entity) else {
        return false;
    };
    match (e, r.point) {
        (SketchEntity::Line { a, .. }, EndPoint::Start) => *a = v,
        (SketchEntity::Line { b, .. }, EndPoint::End) => *b = v,
        (SketchEntity::Circle { c, .. }, EndPoint::Center) => *c = v,
        (SketchEntity::Arc { c, .. }, EndPoint::Center) => *c = v,
        (SketchEntity::Arc { c, r, a0, .. }, EndPoint::Start) => {
            let cur = polar2(*c, *r, *a0);
            *c = add2(*c, sub2(v, cur));
        }
        (SketchEntity::Arc { c, r, a1, .. }, EndPoint::End) => {
            let cur = polar2(*c, *r, *a1);
            *c = add2(*c, sub2(v, cur));
        }
        _ => return false,
    }
    true
}

/// 整顆平移一個圖元（拖本體用；Ellipse／Spline 也允許平移預覽，
/// 但它們不參與求解，放開時的 `solve()` 會跳過它們）。
fn translate_entity(ents: &mut [SketchEntity], id: &str, d: [f64; 2]) -> bool {
    let Some(e) = ents.iter_mut().find(|e| entity_id(e) == id) else {
        return false;
    };
    match e {
        SketchEntity::Line { a, b, .. } => {
            *a = add2(*a, d);
            *b = add2(*b, d);
        }
        SketchEntity::Circle { c, .. } => *c = add2(*c, d),
        SketchEntity::Arc { c, .. } => *c = add2(*c, d),
        SketchEntity::Ellipse { c, .. } => *c = add2(*c, d),
        SketchEntity::Spline { pts, .. } => {
            for p in pts.iter_mut() {
                *p = add2(*p, d);
            }
        }
    }
    true
}

pub(super) fn mul_half(v: [f64; 2]) -> [f64; 2] {
    [v[0] * 0.5, v[1] * 0.5]
}

// ---------------------------------------------------------------------------
// Stage 3 自動約束（v0.18）：畫圖時吸附到什麼，就自動生什麼約束
// ---------------------------------------------------------------------------

/// 某個圖元上能被約束參照的點（Line 起／終點、Circle 圓心、Arc 圓心／起／終點）。
/// Ellipse／Spline 不參與求解，回傳空。
/// 圖元的可參照點清單（端點/圓心）：拖曳命中、預覽標記、約束參照
/// 共用同一份定義，三處看到的「能抓的點」才一致。
pub(crate) fn entity_points(e: &SketchEntity) -> Vec<(EndPoint, [f64; 2])> {
    match e {
        SketchEntity::Line { a, b, .. } => vec![(EndPoint::Start, *a), (EndPoint::End, *b)],
        SketchEntity::Circle { c, .. } => vec![(EndPoint::Center, *c)],
        SketchEntity::Arc { c, r, a0, a1, .. } => vec![
            (EndPoint::Center, *c),
            (EndPoint::Start, polar2(*c, *r, *a0)),
            (EndPoint::End, polar2(*c, *r, *a1)),
        ],
        _ => vec![],
    }
}

pub(crate) fn point_str(p: EndPoint) -> &'static str {
    match p {
        EndPoint::Start => "start",
        EndPoint::End => "end",
        EndPoint::Center => "center",
    }
}

/// 對剛畫好的圖元提議自動約束（呼叫端再走 `Command::AddConstraint` 寫入）。
/// `before` 是畫之前的圖元（找吸附來源用，排除新圖元自己），`after` 是含新圖元的
/// 完整清單，`new_ids` 是剛畫好的圖元 id，`existing` 是草圖已有的約束。
/// 規則：
/// - 新端點吸到舊端點／圓心 → Coincident（`find_point_near` 位置反查，查不到不生；
///   原點假 End 沒有對應圖元，自然不生——§5(l)）。
/// - 新圖元之間端點重合 → Coincident（矩形封閉、聚合線接頭用）。
/// - 新線接近水平／垂直（角度容差 2°，§5(j)）→ Horizontal／Vertical。
/// 每條候選先在副本上 `would_conflict` 過一遍，打架的不要；id 重複的也不要。
/// 收集新圖元與既有圖元之間的自動約束：只在圖元完成當下呼叫，
/// 判定依據是落點吸附關係，不是事後幾何猜測。
pub(super) fn collect_auto_constraints(
    before: &[SketchEntity],
    after: &[SketchEntity],
    new_ids: &[String],
    existing: &[SketchConstraint],
    tol: f64,
) -> Vec<SketchConstraint> {
    let mut accepted: Vec<SketchConstraint> = Vec::new();
    // 1. 新端點吸到舊圖元 → Coincident；新圓心吸到舊端點／圓心 → Coincident。
    for id in new_ids {
        let Some(e) = after.iter().find(|e| entity_id(e) == id) else { continue };
        for (end, p) in entity_points(e) {
            if let Some(snapped) = find_point_near(before, p, tol)
                && snapped.entity != *id
            {
                let c = auto_coincident(id, end, snapped);
                if !accepted.iter().any(|x| x.id() == c.id()) {
                    let mut cons = existing.to_vec();
                    cons.extend(accepted.iter().cloned());
                    if !would_conflict(after, &cons, &c) {
                        accepted.push(c);
                    }
                }
            }
        }
    }
    // 2. 新圖元之間端點重合 → Coincident（矩形四角、聚合線接頭）。
    for (i, a) in new_ids.iter().enumerate() {
        for b in new_ids.iter().skip(i + 1) {
            let (Some(ea), Some(eb)) = (
                after.iter().find(|e| entity_id(e) == a),
                after.iter().find(|e| entity_id(e) == b),
            ) else { continue };
            for (pa, qa) in entity_points(ea) {
                for (pb, qb) in entity_points(eb) {
                    if dist2(qa, qb) <= tol {
                        let c = SketchConstraint::Coincident {
                            enabled: true,
                            id: format!("c_auto_{a}_{}_{b}_{}", point_str(pa), point_str(pb)),
                            a: PointRef { entity: a.clone(), point: pa },
                            b: PointRef { entity: b.clone(), point: pb },
                        };
                        if !accepted.iter().any(|x| x.id() == c.id()) {
                            let mut cons = existing.to_vec();
                            cons.extend(accepted.iter().cloned());
                            if !would_conflict(after, &cons, &c) {
                                accepted.push(c);
                            }
                        }
                    }
                }
            }
        }
    }
    // 3. 新線接近水平／垂直 → Horizontal／Vertical（角度容差 2°）。
    for id in new_ids {
        if let Some(SketchEntity::Line { a, b, .. }) = after.iter().find(|e| entity_id(e) == id)
            && let Some(c) = auto_orientation(id, *a, *b, 2f64.to_radians())
            && !accepted.iter().any(|x| x.id() == c.id())
        {
            let mut cons = existing.to_vec();
            cons.extend(accepted.iter().cloned());
            if !would_conflict(after, &cons, &c) {
                accepted.push(c);
            }
        }
    }
    accepted
}
