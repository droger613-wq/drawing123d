// sketch_constraints.rs — 2D 草圖約束（v0.18 修正版）
// ============================================================
// 來源：Drawing123D（droger613-wq/drawing123d，v0.18.0，分支
// feature/v0.18-2d-constraints，基於 main 374579a）
// 位置：crates/geom/src/sketch_constraints.rs，lib.rs 已加
// `pub mod sketch_constraints;`
//
// v0.18 修正版：已納入 2026-12-11 審查的全部必修修正（見文末「修正紀錄」）。
// 仍未編譯驗證——合併進 main 之前請先跑 `cargo test -p geom`。
// 沿用的現有型別與函式：
//   - `geom::SketchEntity`（lib.rs）：Line { id, a, b }、Circle { id, c, r }、
//     Arc { id, c, r, a0, a1 }、Ellipse、Spline，serde tag = "type"
//   - `geom::Vec2 = [f64; 2]`（lib.rs）
//   - `geom::sketch::{add2, sub2, mul2, dot2, len2, dist2, norm2, polar2,
//     ang_of, entity_id, snap_points, SketchSnapKind}`（sketch.rs）
//   - `SketchEntity` 的 id 由 `sketch::new_entity_id` 產生，格式為 `e_{seq}`
//
// 2026-12-11 對 repo 實測驗證後的修正（已寫回本檔，見文末「修正紀錄」）：
//   - `norm2([0,0])` 不出 NaN，回傳 `[1.0, 0.0]`：零長線會被靜悄悄判錯，
//     不是炸掉，所以 `rotate_line_to` / `line_normal` 的呼叫端要先擋零長。
//   - 沒有 `SnapConfig` 這個型別；`grid_step_mm` 是 `SketchSession`（位於
//     `apps/drawing123d/src/sketch_ctrl.rs`）上的一個 `f64` 欄位；
//     `angle_step_deg` 與角度吸附在 repo 裡根本不存在，Horizontal /
//     Vertical 只能從畫好的線的角度自己算（見 `auto_orientation`）。
//   - `SketchSnapKind` 有 6 種：End / Mid / Center / Edge / Grid / Free，
//     沒有 AngleSnap；`snap_points` 回傳的 `SketchSnapPoint` 只有 `{ p, kind }`，
//     沒有來源圖元，自動重合要靠位置反查（見 `find_point_near`）。
//   - `sketch_snap` 會把局部原點 `[0,0]` 當成 End 回傳，那個 End 背後沒有圖元；
//     `on_click` 的 `draft_pts` 只存點座標，畫線起點當時吸到什麼，畫完第二點
//     時已經丟了——起點的 Coincident 要在點下去當下記住 snap，或 commit 時
//     再用位置反查，不要直接拿 snap 當來源。
//
// 範圍（依 2026-12-11 的決定）：
//   - 只做 2D 草圖約束；組裝不動，維持現有吸附。
//   - 只支援 Line / Circle / Arc；Ellipse、Spline 遇到約束時跳過、不報錯，
//     也不參與求解（見 `solve` 的說明）。
//   - 求解器用迭代投影法，不引 GCS 套件；上限 100 次迭代、誤差 < 1e-6 即停。
//   - （v0.24 起）自由度、固定／可動、衝突／多餘的判斷在 `sketch_diagnosis.rs`，
//     求解器本身不變。
//   - Equal / Distance 只動 b 不動 a（設計取捨，不是 bug）：a 是使用者剛畫好
//     的錨點，b 跟著走，行為好預測、不會兩邊一起漂；缺點是 a 錯了全部由 b 吸收。
//     md 草稿舊版寫「Equal 取平均」是錯的，已改成只動 b，見文末「修正紀錄」。
//   - Angle 內部統一用弧度（0..PI），UI 顯示才換成度；md 草稿舊版寫「單位度」
//     是錯的，已改。

use crate::sketch::{add2, dist2, dot2, entity_id, len2, mul2, norm2, polar2, sub2};
use crate::{SketchEntity, Vec2};
use serde::{Deserialize, Serialize};

/// 草圖上的一個點參照：某個圖元的某個點。
/// 2D 沒有 3D 那種拓樸命名問題，`entity_id` 夠穩；圖元被刪時參照失效，
/// 求解時直接把該條約束列入 `failed`，不靜悄悄算錯。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointRef {
    pub entity: String,
    pub point: EndPoint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EndPoint {
    /// Line 的 a、Arc 的起點（a0 那端）。
    Start,
    /// Line 的 b、Arc 的終點（a1 那端）。
    End,
    /// Circle / Arc / Ellipse 的圓心 c。
    Center,
}

/// 7 組約束（水平/垂直算一組、平行/垂直算一組，尺寸算一組）。
/// 用 enum 帶參數，不用 `kind + entities + value` 三欄式：
/// 參數錯配（例如 Horizontal 卻帶了兩個圖元）在編譯期就擋掉，
/// 而且 serde 序列化後 `.d123` 裡的形狀一目了然。
/// `enabled` 預設 true：舊 .d123 沒有這個欄位時當成啟用；
/// 啟用時不寫進檔案（`skip_serializing_if`），檔案形狀跟以前一樣，
/// 只有停用的約束會多一個 `"enabled": false`。
fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Distance 尺寸量的方向（智慧尺寸 Tab 切換）：兩點直線距離、
/// 只量水平距（|Δx|）或只量垂直距（|Δy|）。預設 Aligned，跟舊版一樣；
/// 預設值不寫進檔案，舊檔與舊形狀不變。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DimAxis {
    #[default]
    Aligned,
    Horizontal,
    Vertical,
}

impl DimAxis {
    pub fn is_aligned(&self) -> bool {
        *self == DimAxis::Aligned
    }

    /// Tab 切換順序：直線距 → 水平距 → 垂直距 → 直線距。
    pub fn next(self) -> Self {
        match self {
            Self::Aligned => Self::Horizontal,
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Aligned,
        }
    }

    /// 兩點在這個方向量到的距離。
    pub fn measure(self, a: Vec2, b: Vec2) -> f64 {
        match self {
            Self::Aligned => dist2(a, b),
            Self::Horizontal => (b[0] - a[0]).abs(),
            Self::Vertical => (b[1] - a[1]).abs(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SketchConstraint {
    /// 兩點重合。畫矩形、封閉輪廓最常用；也是自動約束的主力。
    /// 例：`rect_entities` 產生的 4 條線，相鄰端點兩兩重合。
    Coincident { id: String, a: PointRef, b: PointRef, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool },
    /// 線鎖死水平：a.y == b.y。
    Horizontal { id: String, line: String, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool },
    /// 線鎖死垂直：a.x == b.x。
    Vertical { id: String, line: String, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool },
    /// 兩線平行。
    Parallel { id: String, a: String, b: String, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool },
    /// 兩線垂直。
    Perpendicular { id: String, a: String, b: String, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool },
    /// 相切：直線切圓、圓切圓。只做外切；內切以後再加 `flip`。
    Tangent { id: String, a: String, b: String, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool },
    /// 等長（兩線）或等半徑（兩圓/兩弧）。
    Equal { id: String, a: String, b: String, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool },
    /// 點落在線上，例如圓心落在中心線上。
    PointOnLine { id: String, point: PointRef, line: String, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool },
    /// 驅動尺寸：兩點距離。改數字，圖跟著變。`axis` 決定量直線距或只量
    /// 水平／垂直距（預設直線距，不寫進檔案）。
    /// `reference = true` 是參考尺寸：只顯示目前量到的值、不進求解
    /// （加了會過度約束時的選項之一）。舊檔沒有這兩個欄位，預設驅動、直線距。
    Distance {
        id: String,
        a: PointRef,
        b: PointRef,
        value: f64,
        #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool,
        #[serde(default, skip_serializing_if = "is_false")] reference: bool,
        #[serde(default, skip_serializing_if = "DimAxis::is_aligned")] axis: DimAxis,
    },
    /// 驅動尺寸：兩線夾角（弧度，取 0..PI 的銳角/鈍角，不分方向）。`reference` 同 Distance。
    Angle { id: String, a: String, b: String, value: f64, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool, #[serde(default, skip_serializing_if = "is_false")] reference: bool },
    /// 驅動尺寸：圓/弧半徑。改數字，圖跟著變。`reference` 同 Distance。
    Radius { id: String, circle: String, value: f64, #[serde(default = "default_true", skip_serializing_if = "is_true")] enabled: bool, #[serde(default, skip_serializing_if = "is_false")] reference: bool },
}

impl SketchConstraint {
    pub fn id(&self) -> &str {
        match self {
            Self::Coincident { id, .. }
            | Self::Horizontal { id, .. }
            | Self::Vertical { id, .. }
            | Self::Parallel { id, .. }
            | Self::Perpendicular { id, .. }
            | Self::Tangent { id, .. }
            | Self::Equal { id, .. }
            | Self::PointOnLine { id, .. }
            | Self::Distance { id, .. }
            | Self::Angle { id, .. }
            | Self::Radius { id, .. } => id,
        }
    }

    /// 這條約束目前是否啟用。停用的約束不參與求解（`solve` 直接跳過），
    /// 但定義保留在草圖裡，重新啟用就恢復，不用重加。
    pub fn is_enabled(&self) -> bool {
        match self {
            Self::Coincident { enabled, .. }
            | Self::Horizontal { enabled, .. }
            | Self::Vertical { enabled, .. }
            | Self::Parallel { enabled, .. }
            | Self::Perpendicular { enabled, .. }
            | Self::Tangent { enabled, .. }
            | Self::Equal { enabled, .. }
            | Self::PointOnLine { enabled, .. }
            | Self::Distance { enabled, .. }
            | Self::Angle { enabled, .. }
            | Self::Radius { enabled, .. } => *enabled,
        }
    }

    pub fn set_enabled(&mut self, value: bool) {
        match self {
            Self::Coincident { enabled, .. }
            | Self::Horizontal { enabled, .. }
            | Self::Vertical { enabled, .. }
            | Self::Parallel { enabled, .. }
            | Self::Perpendicular { enabled, .. }
            | Self::Tangent { enabled, .. }
            | Self::Equal { enabled, .. }
            | Self::PointOnLine { enabled, .. }
            | Self::Distance { enabled, .. }
            | Self::Angle { enabled, .. }
            | Self::Radius { enabled, .. } => *enabled = value,
        }
    }

    /// 參考尺寸（只顯示、不驅動）。非尺寸約束一律 false。
    pub fn is_reference(&self) -> bool {
        match self {
            Self::Distance { reference, .. } | Self::Angle { reference, .. } | Self::Radius { reference, .. } => *reference,
            _ => false,
        }
    }

    /// 改成參考／驅動尺寸；非尺寸約束不動，回傳 false。
    pub fn set_reference(&mut self, value: bool) -> bool {
        match self {
            Self::Distance { reference, .. } | Self::Angle { reference, .. } | Self::Radius { reference, .. } => {
                *reference = value;
                true
            }
            _ => false,
        }
    }

    /// 參與求解與自由度計算：啟用、且不是參考尺寸。
    pub fn is_driving(&self) -> bool {
        self.is_enabled() && !self.is_reference()
    }

    /// 是不是尺寸（Distance／Angle／Radius）。
    pub fn is_dimension(&self) -> bool {
        matches!(self, Self::Distance { .. } | Self::Angle { .. } | Self::Radius { .. })
    }

    /// 尺寸值（Angle 為弧度）；非尺寸約束回 None。
    pub fn dimension_value(&self) -> Option<f64> {
        match self {
            Self::Distance { value, .. } | Self::Angle { value, .. } | Self::Radius { value, .. } => Some(*value),
            _ => None,
        }
    }

    /// 參照到的圖元 id（成對約束兩個，其餘一個；Coincident 等兩點約束可能同一個）。
    pub fn entity_ids(&self) -> Vec<&str> {
        match self {
            Self::Coincident { a, b, .. } | Self::Distance { a, b, .. } => vec![a.entity.as_str(), b.entity.as_str()],
            Self::Horizontal { line, .. } | Self::Vertical { line, .. } => vec![line.as_str()],
            Self::Parallel { a, b, .. }
            | Self::Perpendicular { a, b, .. }
            | Self::Tangent { a, b, .. }
            | Self::Equal { a, b, .. }
            | Self::Angle { a, b, .. } => vec![a.as_str(), b.as_str()],
            Self::PointOnLine { point, line, .. } => vec![point.entity.as_str(), line.as_str()],
            Self::Radius { circle, .. } => vec![circle.as_str()],
        }
    }

    /// 工具列用：這個選取組合能加哪些約束。只回傳「能用的」，
    /// 不能用的不要顯示，而不是顯示出來再報錯。
    /// `selection` 是被選到的圖元 id（1 或 2 個）。
    pub fn applicable(selection: &[String]) -> Vec<&'static str> {
        match selection.len() {
            1 => vec!["horizontal", "vertical", "radius"],
            2 => vec![
                "coincident",
                "parallel",
                "perpendicular",
                "tangent",
                "equal",
                "point_on_line",
                "distance",
                "angle",
            ],
            _ => vec![],
        }
    }
}

/// 求解結果。`failed` 是參照遺失或不支援的圖元（例如約束到 Spline），
// 呼叫端用它顯示 toast、保留上一個好的狀態，不要把半成品寫進檔案。
#[derive(Clone, Debug, Default)]
pub struct SolveResult {
    pub iterations: usize,
    pub max_error: f64,
    pub converged: bool,
    pub failed: Vec<String>,
}

/// 迭代上限。矩形閉環（4 重合＋2 水平＋2 垂直）投影殘差每輪只減半：
/// 拖角 10mm 量級要 20 幾輪才壓到 TOL 以下，舊值 20 會在差一點點時
/// 誤判不收斂、rollback，拖曳看起來像凍結。100 輪斜拖 100mm 也只要
/// 28 輪左右，每輪只是幾條約束的投影，成本可忽略；收斂會提早 break，
/// 一般小拖曳不會真的跑滿。
const MAX_ITER: usize = 100;
const TOL: f64 = 1e-6;

// ---------------------------------------------------------------------------
// 取點 / 放點：求解器只透過這兩個函式碰圖元
// ---------------------------------------------------------------------------

fn point_of(e: &SketchEntity, p: EndPoint) -> Option<Vec2> {
    match (e, p) {
        (SketchEntity::Line { a, .. }, EndPoint::Start) => Some(*a),
        (SketchEntity::Line { b, .. }, EndPoint::End) => Some(*b),
        (SketchEntity::Circle { c, .. }, EndPoint::Center) => Some(*c),
        (SketchEntity::Arc { c, .. }, EndPoint::Center) => Some(*c),
        (SketchEntity::Arc { c, r, a0, .. }, EndPoint::Start) => Some(polar2(*c, *r, *a0)),
        (SketchEntity::Arc { c, r, a1, .. }, EndPoint::End) => Some(polar2(*c, *r, *a1)),
        _ => None,
    }
}

/// 移動一個點。Line 端點直接改；Circle / Arc 圓心移動是整顆平移；
/// Arc 端點移動是整顆平移（圓心跟著端點走，角度、半徑不變），不是繞圓心轉：
/// `Coincident` / `Distance` / `PointOnLine` 的目標點通常不在圓上，繞圓心轉
/// 只能把端點轉到同方向的圓周點，永遠到不了目標點，求解器會白跑到迭代上限。
/// 回傳 false 表示這個組合不支援（例如 Ellipse、Spline）。
fn set_point(e: &mut SketchEntity, p: EndPoint, v: Vec2) -> bool {
    match (e, p) {
        (SketchEntity::Line { a, .. }, EndPoint::Start) => *a = v,
        (SketchEntity::Line { b, .. }, EndPoint::End) => *b = v,
        (SketchEntity::Circle { c, .. }, EndPoint::Center) => *c = v,
        (SketchEntity::Arc { c, .. }, EndPoint::Center) => *c = v,
        (SketchEntity::Arc { c, r, a0, .. }, EndPoint::Start) => {
            let cur = polar2(*c, *r, *a0);
            *c = add2(*c, sub2(v, cur)); // 圓心跟著端點平移，端點才能真的到 v
        }
        (SketchEntity::Arc { c, r, a1, .. }, EndPoint::End) => {
            let cur = polar2(*c, *r, *a1);
            *c = add2(*c, sub2(v, cur));
        }
        _ => return false,
    }
    true
}

fn find_mut<'a>(ents: &'a mut [SketchEntity], id: &str) -> Option<&'a mut SketchEntity> {
    ents.iter_mut().find(|e| entity_id(e) == id)
}

fn find<'a>(ents: &'a [SketchEntity], id: &str) -> Option<&'a SketchEntity> {
    ents.iter().find(|e| entity_id(e) == id)
}

fn line_of(e: &SketchEntity) -> Option<(Vec2, Vec2)> {
    match e {
        SketchEntity::Line { a, b, .. } => Some((*a, *b)),
        _ => None,
    }
}

fn circle_of(e: &SketchEntity) -> Option<(Vec2, f64)> {
    match e {
        SketchEntity::Circle { c, r, .. } => Some((*c, *r)),
        SketchEntity::Arc { c, r, .. } => Some((*c, *r)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// 求解器：迭代投影法
// ---------------------------------------------------------------------------
//
// 每條約束是一個「把圖元拉回滿足條件」的小投影；全部輪流跑、
// 跑 MAX_ITER 次、最大誤差 < TOL 就停。夠用就好：對一般草圖
// （矩形、圓孔、長圓槽）完全夠，複雜連動會慢一點，但穩定、好除錯。
// 拖動時即時求解：每次 pointer move 跑一次 `solve`，預覽不要卡；
// 跑不收斂時保留上一個好的狀態，不要把中間態寫進 Session 的 Command。

pub fn solve(ents: &mut [SketchEntity], constraints: &[SketchConstraint]) -> SolveResult {
    solve_pinned(ents, constraints, None)
}

/// 同 `solve`，但把 `pinned` 這個點釘在它目前的位置（拖端點即時求解用）。
/// 不 pin 的話 Coincident 把兩點拉到中點、Horizontal 取平均 y，被拖的角落
/// 只移動目標位移的一小部分，拖曳會有明顯 lag（手已經到了、角落還在路上）。
/// pin 的做法：
/// - 沿啟用的 Coincident 把夥伴點一起納入「釘住集合」，全部釘在被拖點的位置
///   （夥伴還沒到位置時，Coincident 投影直接把對方拉到釘住位置，不取中點）。
/// - Horizontal / Vertical 若有一端被釘，另一端直接對齊釘住端的座標。
/// - Distance 若 b 被釘就改動 a（平常只動 b）。
/// - 其他約束（平行、相切等）不特別處理，靠每輪結束把釘住集合拉回釘住位置
///   守住；跟釘住位置真的衝突時就不收斂、rollback，跟沒 pin 時一樣安全。
/// 停用的約束一律跳過，不參與求解、也不進 `failed`。
pub fn solve_pinned(
    ents: &mut [SketchEntity],
    constraints: &[SketchConstraint],
    pinned: Option<&PointRef>,
) -> SolveResult {
    // 先備份：跑不收斂就整個還原，不要留半成品。
    let backup = ents.to_vec();
    // 釘住集合：被拖點 + 沿啟用 Coincident 連到的夥伴點，位置以被拖點為準。
    let pin: Option<(Vec<PointRef>, Vec2)> = pinned.and_then(|p| {
        let pos = get_point(ents, p)?;
        let mut held = vec![p.clone()];
        let mut grew = true;
        while grew {
            grew = false;
            for c in constraints.iter().filter(|c| c.is_driving()) {
                if let SketchConstraint::Coincident { a, b, .. } = c {
                    for (x, y) in [(a, b), (b, a)] {
                        if held.contains(x) && !held.contains(y) {
                            held.push(y.clone());
                            grew = true;
                        }
                    }
                }
            }
        }
        Some((held, pos))
    });
    let mut result = SolveResult::default();
    for iter in 0..MAX_ITER {
        result.failed.clear(); // 只留最後一輪的失敗，免得早輪的失敗殘留
        let mut max_err: f64 = 0.0;
        for c in constraints.iter().filter(|c| c.is_driving()) {
            let err = project(ents, c, &mut result.failed, pin.as_ref());
            max_err = max_err.max(err);
        }
        if let Some((held, pos)) = &pin {
            for r in held {
                set_point_by_ref(ents, r, *pos);
            }
        }
        result.iterations = iter + 1;
        if max_err < TOL {
            break;
        }
    }
    // 驗證 pass：`max_err` 是每條約束投影「當下」量到的，後面投影可能又破壞
    // 前面約束，最後一輪量到 < TOL 不代表終態真的收斂。複製一份再跑兩輪，
    // 用終態殘差決定 converged。跑兩輪的原因：單輪只量到投影前的殘差，
    // 最後一條約束投影後對前面約束的擾動量不到；第二輪的量測值才是貼近
    // 終態的殘差（完全不動圖元的純量測函式以後再補；兩輪已能擋住絕大多數誤判）。
    // 每輪的 verify_err / verify_failed 都要重置，只看最後一輪：跨輪取 max
    // 會把第一輪的大殘差留下來，白吃掉收斂餘裕。
    let verify = |ents: &[SketchEntity]| {
        let mut probe = ents.to_vec();
        let mut verify_failed = Vec::new();
        let mut verify_err: f64 = 0.0;
        for _ in 0..2 {
            verify_failed.clear();
            verify_err = 0.0;
            for c in constraints.iter().filter(|c| c.is_driving()) {
                verify_err = verify_err.max(project(&mut probe, c, &mut verify_failed, pin.as_ref()));
            }
            if let Some((held, pos)) = &pin {
                for r in held {
                    set_point_by_ref(&mut probe, r, *pos);
                }
            }
        }
        (verify_err, verify_failed)
    };
    let (mut verify_err, mut verify_failed) = verify(ents);
    // 投影法卡住（兩條約束搶同一個點、來回拉扯）時，沒拖點的求解改用
    // 「改動最小」的後備解法，從原圖重解一次，再用同樣的驗證把關。
    if pin.is_none() && verify_failed.is_empty() && verify_err >= TOL {
        if let Some(alt) = crate::sketch_diagnosis::least_change_solve(&backup, constraints) {
            let (e2, f2) = verify(&alt);
            if e2 < TOL && f2.is_empty() {
                ents.clone_from_slice(&alt);
                verify_err = e2;
                verify_failed = f2;
            }
        }
    }
    result.max_error = verify_err;
    result.failed = verify_failed;
    // 退化檢查：求解過程不能把非零長的線壓成一點（例如同一條線又 Horizontal
    // 又 Vertical 時，兩條約束在零長點上都「滿足」，線卻被壓扁了）。
    let degenerate = ents.iter().zip(backup.iter()).any(|(e, b)| match (line_of(e), line_of(b)) {
        (Some((p, q)), Some((p0, q0))) => dist2(p, q) < 1e-12 && dist2(p0, q0) >= 1e-12,
        _ => false,
    });
    // 殘差夠小還不夠：有任何一條約束進 failed（參照遺失、不支援的圖元），
    // 或求解壓扁了圖元，也不能算收斂，否則呼叫端會以為全解出來了。
    result.converged = verify_err < TOL && result.failed.is_empty() && !degenerate;
    if !result.converged {
        // `ents` 是 `&mut [SketchEntity]` 切片，不能用 `*ents = backup` 指派
        // 整個 Vec（E0308/E0277）。backup 是開頭從同一份 ents 複製的，
        // 求解過程只改座標、不增減圖元，長度一定一致。
        // 注意：`copy_from_slice` 要求 `T: Copy`，但 `SketchEntity` 含
        // `String` / `Vec`，只有 `Clone` 沒有 `Copy`，所以要用
        // `clone_from_slice`（只要求 `T: Clone`）還原。
        ents.clone_from_slice(&backup); // 跑不收斂就整個還原
    }
    result
}

/// 移動一個草圖端點並即時求解（拖端點／CLI `move_sketch_point` 共用）：
/// 被移點 pin 在目標位置，Coincident 夥伴與其他約束跟著解；不收斂
/// 回 `Err` 且圖元不變（呼叫端不要寫入）。Ellipse／Spline 沒有可
/// 參照點，回 `Err`。
pub fn move_point_solved(
    ents: &mut [SketchEntity],
    constraints: &[SketchConstraint],
    point: &PointRef,
    to: Vec2,
) -> Result<(), String> {
    if !to.iter().all(|v| v.is_finite()) {
        return Err("端點座標必須為有限數值".into());
    }
    let mut cand = ents.to_vec();
    if !set_point_by_ref(&mut cand, point, to) {
        return Err("找不到要移動的草圖端點".into());
    }
    let r = solve_pinned(&mut cand, constraints, Some(point));
    if !r.converged || !r.failed.is_empty() {
        return Err("移動端點後求解不收斂，已還原".into());
    }
    ents.clone_from_slice(&cand);
    Ok(())
}

/// 沿邊方向拉伸一條線段到指定邊長（拖邊／輸入邊長／CLI
/// `stretch_sketch_edge` 共用）：`moving` 那端沿邊方向移動、另一端
/// 固定，被移端 pin 住求解，Coincident 夥伴（相鄰邊角落）跟著走。
/// 這條邊若有啟用的 Distance 尺寸約束（兩端之間），約束值同步改成
/// 新邊長再求解，不會跟拉伸打架；停用的尺寸約束不動。其他約束
/// （水平／垂直／平行／相等…）照常參與求解，不收斂回 `Err` 且
/// 圖元與約束都不變。
pub fn stretch_line(
    ents: &mut [SketchEntity],
    constraints: &mut [SketchConstraint],
    entity_id: &str,
    length: f64,
    moving: EndPoint,
) -> Result<(), String> {
    if !length.is_finite() || length <= 0.0 {
        return Err("邊長必須大於 0".into());
    }
    if moving == EndPoint::Center {
        return Err("找不到要拉伸的線段".into());
    }
    let Some((a, b)) = find(ents, entity_id).and_then(line_of) else {
        return Err("找不到要拉伸的線段".into());
    };
    let (fixed, cur) = match moving {
        EndPoint::Start => (b, a),
        _ => (a, b),
    };
    let dir = sub2(cur, fixed);
    let cur_len = len2(dir);
    if cur_len < 1e-12 {
        return Err("找不到要拉伸的線段".into());
    }
    let target = add2(fixed, mul2(dir, length / cur_len));
    let mut cand = ents.to_vec();
    let mut cons = constraints.to_vec();
    // 同步這條邊的啟用中 Distance 尺寸約束（兩端之間，順序不限）。
    let start_ref = PointRef { entity: entity_id.to_owned(), point: EndPoint::Start };
    let end_ref = PointRef { entity: entity_id.to_owned(), point: EndPoint::End };
    for c in cons.iter_mut() {
        if let SketchConstraint::Distance { a, b, value, enabled: true, reference: false, axis: DimAxis::Aligned, .. } = c
            && ((a == &start_ref && b == &end_ref) || (a == &end_ref && b == &start_ref))
        {
            *value = length;
        }
    }
    let moving_ref = PointRef { entity: entity_id.to_owned(), point: moving };
    if !set_point_by_ref(&mut cand, &moving_ref, target) {
        return Err("找不到要拉伸的線段".into());
    }
    let r = solve_pinned(&mut cand, &cons, Some(&moving_ref));
    if !r.converged || !r.failed.is_empty() {
        return Err("邊長拉伸後求解不收斂，已還原".into());
    }
    ents.clone_from_slice(&cand);
    constraints.clone_from_slice(&cons);
    Ok(())
}

/// 投一條約束，回傳這條約束投影前後的殘差（0 表示已滿足或不適用）。
/// 參照遺失 / 型別不合時把約束 id 記進 `failed`，回傳 0，不中斷其他約束。
/// 一條約束的投影分派：每種約束一個 project_* helper，殘差與
/// failed 記錄規則一致（參照遺失記 failed 回 0，不中斷其他約束）；
/// 釘住點（pin）的處理在各 helper 內，見 solve_pinned。
fn project(
    ents: &mut [SketchEntity],
    c: &SketchConstraint,
    failed: &mut Vec<String>,
    pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    match c {
        SketchConstraint::Coincident { a, b, .. } => {
            project_coincident(ents, a, b, failed, c, pin)
        }
        SketchConstraint::Horizontal { line, .. } => {
            project_horizontal(ents, line, failed, c, pin)
        }
        SketchConstraint::Vertical { line, .. } => {
            project_vertical(ents, line, failed, c, pin)
        }
        SketchConstraint::Parallel { a, b, .. } => rotate_line_to(ents, a, b, 0.0, failed, c),
        SketchConstraint::Perpendicular { a, b, .. } => {
            rotate_line_to(ents, a, b, std::f64::consts::FRAC_PI_2, failed, c)
        }
        SketchConstraint::Tangent { a, b, .. } => project_tangent(ents, a, b, failed, c),
        SketchConstraint::Equal { a, b, .. } => project_equal(ents, a, b, failed, c),
        SketchConstraint::PointOnLine { point, line, .. } => {
            project_point_on_line(ents, point, line, failed, c, pin)
        }
        SketchConstraint::Distance { a, b, value, axis, .. } if !axis.is_aligned() => {
            project_distance_axis(ents, a, b, *value, *axis, failed, c, pin)
        }
        SketchConstraint::Distance { a, b, value, .. } => {
            project_distance(ents, a, b, *value, failed, c, pin)
        }
        SketchConstraint::Angle { a, b, value, .. } => {
            project_angle(ents, a, b, *value, failed, c)
        }
        SketchConstraint::Radius { circle, value, .. } => {
            project_radius(ents, circle, *value, failed, c)
        }
    }
}

fn project_coincident(
    ents: &mut [SketchEntity], a: &PointRef, b: &PointRef,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let (Some(pa), Some(pb)) = (get_point(ents, a), get_point(ents, b)) else {
        return fail(failed);
    };
    let err = dist2(pa, pb);
    if err < TOL {
        return 0.0;
    }
    if let Some(pos) = pin_pos.filter(|_| is_pinned(a) || is_pinned(b)) {
        // 有一端被釘（拖端點）：兩點都直接到釘住位置，不取中點，
        // 被拖的角落才不會 lag 在目標後面。
        let ok_a = set_point_by_ref(ents, a, pos);
        let ok_b = set_point_by_ref(ents, b, pos);
        if !(ok_a && ok_b) {
            return fail(failed);
        }
        return err;
    }
    // 兩點拉到中點，各讓一半，避免一邊被釘死、另一邊亂跑。
    let mid = mul2(add2(pa, pb), 0.5);
    let ok_a = set_point_by_ref(ents, a, mid);
    let ok_b = set_point_by_ref(ents, b, mid);
    if !(ok_a && ok_b) {
        return fail(failed);
    }
    err
}

fn project_horizontal(
    ents: &mut [SketchEntity], line: &str,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let Some(e) = find_mut(ents, line) else { return fail(failed) };
    let Some((a, b)) = line_of(e) else { return fail(failed) };
    let err = (b[1] - a[1]).abs();
    if err < TOL {
        return 0.0;
    }
    // 有一端被釘：整條線的 y 對齊釘住位置，不取平均（拖角落不 lag）。
    let start_ref = PointRef { entity: line.to_owned(), point: EndPoint::Start };
    let end_ref = PointRef { entity: line.to_owned(), point: EndPoint::End };
    let y = match pin_pos.filter(|_| is_pinned(&start_ref) || is_pinned(&end_ref)) {
        Some(pos) => pos[1],
        None => 0.5 * (a[1] + b[1]),
    };
    if let SketchEntity::Line { a, b, .. } = e {
        a[1] = y;
        b[1] = y;
    }
    err
}

fn project_vertical(
    ents: &mut [SketchEntity], line: &str,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let Some(e) = find_mut(ents, line) else { return fail(failed) };
    let Some((a, b)) = line_of(e) else { return fail(failed) };
    let err = (b[0] - a[0]).abs();
    if err < TOL {
        return 0.0;
    }
    // 有一端被釘：整條線的 x 對齊釘住位置，不取平均（拖角落不 lag）。
    let start_ref = PointRef { entity: line.to_owned(), point: EndPoint::Start };
    let end_ref = PointRef { entity: line.to_owned(), point: EndPoint::End };
    let x = match pin_pos.filter(|_| is_pinned(&start_ref) || is_pinned(&end_ref)) {
        Some(pos) => pos[0],
        None => 0.5 * (a[0] + b[0]),
    };
    if let SketchEntity::Line { a, b, .. } = e {
        a[0] = x;
        b[0] = x;
    }
    err
}

fn project_tangent(
    ents: &mut [SketchEntity], a: &str, b: &str,
    failed: &mut Vec<String>, c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    // 直線切圓：把圓心移到「到直線距離 = r」的位置（沿法線推）。
    // 圓切圓：把第二圓圓心移到「兩圓心距 = r1 + r2」（外切）。
    // a / b 誰是線誰是圓都行，先正規化順序再算；Arc 也算 circle_of，
    // 所以弧切線反過來寫一樣要能解。
    let (Some(ea), Some(eb)) = (find(ents, a).cloned(), find(ents, b).cloned()) else {
        return fail(failed);
    };
    // (線, 圓, 圓的 id)：兩種順序都支援。
    let line_circle: Option<((Vec2, Vec2), (Vec2, f64), &str)> =
        match (line_of(&ea), circle_of(&eb)) {
            (Some(l), Some(c)) => Some((l, c, b)),
            _ => match (line_of(&eb), circle_of(&ea)) {
                (Some(l), Some(c)) => Some((l, c, a)),
                _ => None,
            },
        };
    if let Some(((p, q), (cc, r), circle_id)) = line_circle {
        if len2(sub2(q, p)) < 1e-12 {
            return fail(failed); // 零長線沒有法線方向，先擋掉
        }
        let n = line_normal(p, q);
        // 有號距離：`dist_point_to_line` 回傳 abs() 無號距離，直接拿它
        // 乘法線方向會在圓心位於法線反側時越推越近（一半機率錯）。
        let s = dot2(sub2(cc, p), n); // +n 側為正
        let err = (s.abs() - r).abs();
        if err < TOL {
            return 0.0;
        }
        // s == 0（圓心正好在線上）時 signum() 是 0，推不動、永遠不收斂，
        // 所以方向用 s >= 0 判，不要用 signum()。
        let dir = if s >= 0.0 { 1.0 } else { -1.0 };
        let delta = dir * (r - s.abs()); // 往正確那側推到 |s| = r
        let target = add2(cc, mul2(n, delta));
        move_center(ents, circle_id, target);
        return err;
    }
    match (circle_of(&ea), circle_of(&eb)) {
        (Some((c1, r1)), Some((c2, r2))) => {
            let d = dist2(c1, c2);
            let err = (d - (r1 + r2)).abs();
            if err < TOL || d < 1e-12 {
                return if d < 1e-12 { fail(failed) } else { 0.0 };
            }
            let dir = mul2(sub2(c2, c1), 1.0 / d);
            move_center(ents, b, add2(c1, mul2(dir, r1 + r2)));
            err
        }
        _ => fail(failed),
    }
}

fn project_equal(
    ents: &mut [SketchEntity], a: &str, b: &str,
    failed: &mut Vec<String>, c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let (Some(ea), Some(eb)) = (find(ents, a).cloned(), find(ents, b).cloned()) else {
        return fail(failed);
    };
    match (line_of(&ea), line_of(&eb)) {
        (Some((p, q)), Some((_, _))) => {
            // 只動 b 線：a 是使用者剛畫好的錨點，b 跟著 a 的長度走（設計取捨，見檔頭）。
            let target = dist2(p, q);
            // a 線零長時 target = 0，b 會先被縮成一點才進 failed；先擋掉。
            if target < 1e-12 {
                return fail(failed);
            }
            scale_line_to(ents, b, target, failed, c)
        }
        _ => match (circle_of(&ea), circle_of(&eb)) {
            (Some((_, r1)), Some(_)) => {
                // 只動 b 圓：a 是錨點，b 的半徑跟著 a 走（設計取捨，見檔頭）。
                let Some(e) = find_mut(ents, b) else { return fail(failed) };
                let err = match e {
                    SketchEntity::Circle { r, .. } => (*r - r1).abs(),
                    SketchEntity::Arc { r, .. } => (*r - r1).abs(),
                    _ => return fail(failed),
                };
                match e {
                    SketchEntity::Circle { r, .. } => *r = r1,
                    SketchEntity::Arc { r, .. } => *r = r1,
                    _ => {}
                }
                err
            }
            _ => fail(failed),
        },
    }
}

fn project_point_on_line(
    ents: &mut [SketchEntity], point: &PointRef, line: &str,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let (Some(p), Some(e)) = (get_point(ents, point), find(ents, line).cloned()) else {
        return fail(failed);
    };
    let Some((a, b)) = line_of(&e) else { return fail(failed) };
    let q = closest_on_seg(p, a, b);
    let err = dist2(p, q);
    if err < TOL {
        return 0.0;
    }
    if is_pinned(point) {
        // 點被釘住不能拉回線上：回報殘差，讓求解不收斂、rollback，
        // 不要把被拖的點從使用者手上扯走。
        return err;
    }
    if !set_point_by_ref(ents, point, q) {
        return fail(failed);
    }
    err
}

fn project_distance_axis(
    ents: &mut [SketchEntity], a: &PointRef, b: &PointRef, value: f64, axis: DimAxis,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    if value <= 0.0 {
        return fail(failed);
    }
    let (Some(pa), Some(pb)) = (get_point(ents, a), get_point(ents, b)) else {
        return fail(failed);
    };
    // 水平／垂直距：只沿那個軸移動，另一軸不動；方向沿用目前的正負號
    // （剛好重疊時往正方向推）。
    let k = if axis == DimAxis::Horizontal { 0 } else { 1 };
    let d = pb[k] - pa[k];
    let err = (d.abs() - value).abs();
    if err < TOL {
        return 0.0;
    }
    let sign = if d < 0.0 { -1.0 } else { 1.0 };
    let ok = if is_pinned(b) && !is_pinned(a) {
        let mut q = pa;
        q[k] = pb[k] - sign * value;
        set_point_by_ref(ents, a, q)
    } else {
        let mut q = pb;
        q[k] = pa[k] + sign * value;
        set_point_by_ref(ents, b, q)
    };
    if !ok {
        return fail(failed);
    }
    err
}

fn project_distance(
    ents: &mut [SketchEntity], a: &PointRef, b: &PointRef, value: f64,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    if value <= 0.0 {
        return fail(failed); // 距離 <= 0 沒有意義，直接擋掉，不要反向推 b 點
    }
    let (Some(pa), Some(pb)) = (get_point(ents, a), get_point(ents, b)) else {
        return fail(failed);
    };
    let d = dist2(pa, pb);
    let err = (d - value).abs();
    if err < TOL || d < 1e-12 {
        return if d < 1e-12 { fail(failed) } else { 0.0 };
    }
    // 只動 b 點：a 是使用者剛畫好的錨點，b 跟著尺寸走。
    // 例外：b 被釘（正在拖 b）時改動 a，不然被拖的點會被尺寸扯回去。
    let dir = mul2(sub2(pb, pa), 1.0 / d);
    let ok = if is_pinned(b) && !is_pinned(a) {
        set_point_by_ref(ents, a, sub2(pb, mul2(dir, value)))
    } else {
        set_point_by_ref(ents, b, add2(pa, mul2(dir, value)))
    };
    if !ok {
        return fail(failed);
    }
    err
}

fn project_angle(
    ents: &mut [SketchEntity], a: &str, b: &str, value: f64,
    failed: &mut Vec<String>, c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    // 角度內部是弧度 0..PI；超出範圍永遠對不上，直接擋掉，不要白跑到迭代上限。
    if value < 0.0 || value > std::f64::consts::PI {
        return fail(failed);
    }
    rotate_line_to(ents, a, b, value, failed, c)
}

fn project_radius(
    ents: &mut [SketchEntity], circle: &str, value: f64,
    failed: &mut Vec<String>, c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    if value <= 0.0 {
        return fail(failed); // 負半徑 / 零半徑直接擋掉，`UpdateDimension` 那邊也要擋一次
    }
    let Some(e) = find_mut(ents, circle) else { return fail(failed) };
    let err = match e {
        SketchEntity::Circle { r, .. } => (*r - value).abs(),
        SketchEntity::Arc { r, .. } => (*r - value).abs(),
        _ => return fail(failed),
    };
    if err < TOL {
        return 0.0;
    }
    match e {
        SketchEntity::Circle { r, .. } => *r = value,
        SketchEntity::Arc { r, .. } => *r = value,
        _ => {}
    }
    err
}

// --- 投影用的小工具（都用 sketch.rs 現成的 2D 函式）---

fn get_point(ents: &[SketchEntity], r: &PointRef) -> Option<Vec2> {
    find(ents, &r.entity).and_then(|e| point_of(e, r.point))
}

fn set_point_by_ref(ents: &mut [SketchEntity], r: &PointRef, v: Vec2) -> bool {
    match find_mut(ents, &r.entity) {
        Some(e) => set_point(e, r.point, v),
        None => false,
    }
}

fn move_center(ents: &mut [SketchEntity], id: &str, v: Vec2) {
    if let Some(e) = find_mut(ents, id) {
        match e {
            SketchEntity::Circle { c, .. } => *c = v,
            SketchEntity::Arc { c, .. } => *c = v,
            _ => {}
        }
    }
}

/// 把 b 線繞自己的中點轉到「與 a 線夾 `delta` 角」。平行 delta=0，
/// 垂直 delta=PI/2，Angle 約束直接帶使用者輸入的角度。
/// 繞中點轉、長度不變，是刻意選的簡化：Angle 不處理兩線交點，
/// 夠用、好預測；要交點旋轉以後再換。
fn rotate_line_to(
    ents: &mut [SketchEntity],
    a: &str,
    b: &str,
    delta: f64,
    failed: &mut Vec<String>,
    c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let (Some(ea), Some(eb)) = (find(ents, a).cloned(), find(ents, b).cloned()) else {
        return fail(failed);
    };
    let (Some((p1, q1)), Some((p2, q2))) = (line_of(&ea), line_of(&eb)) else {
        return fail(failed);
    };
    // 零長保護：repo 的 `norm2([0,0])` 回傳 `[1.0, 0.0]` 而不是 NaN，
    // 零長線在這裡會被靜悄悄當成朝東的線：平行誤判成已收斂、垂直永遠解不收斂。
    // 所以先擋掉，不要依賴 `norm2` 的 fallback。
    let v1 = sub2(q1, p1);
    let v2 = sub2(q2, p2);
    if len2(v1) < 1e-12 || len2(v2) < 1e-12 {
        return fail(failed);
    }
    let d1 = norm2(v1);
    let d2 = norm2(v2);
    // 目前夾角（0..PI），與目標 delta 比。
    let cos = dot2(d1, d2).clamp(-1.0, 1.0);
    let cur = cos.acos();
    let err = (cur - delta).abs();
    if err < TOL {
        return 0.0;
    }
    let target_ang = (q1[1] - p1[1]).atan2(q1[0] - p1[0]) + delta;
    let mid = mul2(add2(p2, q2), 0.5);
    let half = mul2(sub2(q2, p2), 0.5);
    let len = len2(half);
    let dir = [target_ang.cos(), target_ang.sin()];
    let Some(e) = find_mut(ents, b) else { return fail(failed) };
    if let SketchEntity::Line { a, b, .. } = e {
        *a = sub2(mid, mul2(dir, len));
        *b = add2(mid, mul2(dir, len));
    }
    err
}

/// b 線以中點為準縮放到 `target` 長。
/// 只動 b 線：a 是使用者剛畫好的錨點，b 跟著 a 的長度走（設計取捨，不是 bug，
/// 見檔頭說明）；缺點是 a 錯了全部由 b 吸收。
fn scale_line_to(
    ents: &mut [SketchEntity],
    b: &str,
    target: f64,
    failed: &mut Vec<String>,
    c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let Some(e) = find(ents, b).cloned() else { return fail(failed) };
    let Some((p, q)) = line_of(&e) else { return fail(failed) };
    let cur = dist2(p, q);
    let err = (cur - target).abs();
    if err < TOL || cur < 1e-12 {
        return if cur < 1e-12 { fail(failed) } else { 0.0 };
    }
    let mid = mul2(add2(p, q), 0.5);
    let half = mul2(sub2(q, p), target / (2.0 * cur));
    let Some(e) = find_mut(ents, b) else { return fail(failed) };
    if let SketchEntity::Line { a, b, .. } = e {
        *a = sub2(mid, half);
        *b = add2(mid, half);
    }
    err
}

fn line_normal(p: Vec2, q: Vec2) -> Vec2 {
    // 注意：呼叫端要先擋零長線。`norm2([0,0])` 回傳 `[1.0, 0.0]`，
    // 零長線在這裡會拿到一個假的法線方向，不會炸、只會靜悄悄算錯。
    let d = norm2(sub2(q, p));
    [-d[1], d[0]]
}

fn closest_on_seg(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = sub2(b, a);
    let l2 = dot2(ab, ab);
    if l2 < 1e-18 {
        return a;
    }
    let t = (dot2(sub2(p, a), ab) / l2).clamp(0.0, 1.0);
    add2(a, mul2(ab, t))
}

// ---------------------------------------------------------------------------
// 自動約束：把「畫的時候吸一下」變成「吸完留下來」
// ---------------------------------------------------------------------------
//
// 接在現有 `SketchSession`（`apps/drawing123d/src/sketch_ctrl.rs`）後面就好，
// 不用改吸附本身：畫線完成處，`snap_points` 回傳後、commit 前，先把線放進
// 工作副本，再試約束，成功才走 `Command::AddConstraint`。
//
// ⚠️ 對 repo 驗證後的接法（2026-12-11，v0.17.0，commit 374579a）：
//   - 沒有 `SnapConfig` 這個型別：`grid_step_mm` 是 `SketchSession` 上的一個
//     `f64` 欄位；`angle_step_deg` 與角度吸附在 repo 裡根本不存在。
//     Horizontal / Vertical 不能吃吸附的角度，只能從畫好的線的角度自己算
//     （見 `auto_orientation`，用角度容差，不用絕對 mm 容差）。
//   - `SketchSnapKind` 有 6 種：End / Mid / Center / Edge / Grid / Free，
//     沒有 AngleSnap。End 吸到端點、Center 吸到圓心可以生 Coincident；
//     Grid / Mid / Edge 只吸附，不生約束。
//   - `snap_points` 回傳的 `SketchSnapPoint` 只有 `{ p, kind }`，沒有來源圖元，
//     `sketch_snap` 回傳的 `SketchSnapHit` 也只有 `{ local, world, kind }`。
//     自動重合的 `snapped: PointRef` 要靠位置反查補（見 `find_point_near`），
//     找不到就不要生約束；`sketch_snap` 會把局部原點 `[0,0]` 當成 End 回傳，
//     那個 End 背後沒有圖元，不要拿它生 Coincident。
//   - `on_click` 的 `draft_pts` 只存點座標，畫線起點當時吸到什麼，畫完第二點
//     時已經丟了：起點的 Coincident 要嘛在點下去當下就記住 snap，要嘛 commit
//     時再用位置反查。
//
// 自動生的約束旁邊顯示一個小圖示，點圖示就能刪；使用者沒刪，
// 拖動時求解器就會守住它。自動約束就是一般的 `Command::AddConstraint` /
// `RemoveConstraint`，不要直接改 `ProfileRef.constraints`，undo / redo 才會正常。

/// 在既有圖元裡找離 `p` 最近的端點 / 圓心（容差 `tol` 內），轉成 `PointRef`。
/// `snap_points` 沒有來源圖元時，commit 時用這個反查補來源；找不到回傳 `None`，
/// 呼叫端就不要生約束。`[0,0]` 原點那個假 End 沒有對應圖元，自然查不到。
pub fn find_point_near(ents: &[SketchEntity], p: Vec2, tol: f64) -> Option<PointRef> {
    let mut best: Option<(f64, PointRef)> = None;
    for e in ents {
        let id = entity_id(e).to_string();
        let candidates: Vec<(EndPoint, Vec2)> = match e {
            SketchEntity::Line { a, b, .. } => {
                vec![(EndPoint::Start, *a), (EndPoint::End, *b)]
            }
            SketchEntity::Circle { c, .. } => vec![(EndPoint::Center, *c)],
            SketchEntity::Arc { c, r, a0, a1, .. } => vec![
                (EndPoint::Center, *c),
                (EndPoint::Start, polar2(*c, *r, *a0)),
                (EndPoint::End, polar2(*c, *r, *a1)),
            ],
            _ => vec![],
        };
        for (point, q) in &candidates {
            let d = dist2(p, *q);
            if d <= tol && best.as_ref().map_or(true, |(bd, _)| d < *bd) {
                best = Some((d, PointRef { entity: id.clone(), point: *point }));
            }
        }
    }
    best.map(|(_, r)| r)
}

/// 這條自動約束加進去會不會跟現有的打架：複製一份、在副本上解一次，
/// 收斂且沒有 failed 才回傳 false（可以加）。呼叫端在 `sketch_ctrl.rs`
/// 拿到 false 才發 `Command::AddConstraint`，true 就 toast「這個自動約束
/// 跟現有的打架，已跳過」，不要寫入。
pub fn would_conflict(
    ents: &[SketchEntity],
    cons: &[SketchConstraint],
    c: &SketchConstraint,
) -> bool {
    if cons.iter().any(|x| x.id() == c.id()) {
        return true; // id 重複就跳過
    }
    let mut test_ents = ents.to_vec();
    let mut test_cons = cons.to_vec();
    test_cons.push(c.clone());
    let r = solve(&mut test_ents, &test_cons);
    !r.converged || !r.failed.is_empty()
}

/// 畫線起點/終點吸到既有端點時，自動產生 Coincident。
/// `new_entity` 是剛畫好的線的 id，`snapped` 是被吸到的端點參照
/// （用 `find_point_near` 從位置反查來，不要直接拿 snap 當來源）。
/// id 要帶目標圖元與端點：同一端點先吸 A 再吸 B 時，舊寫法
/// `c_auto_{new}_{a/b/c}` 會撞 id。
pub fn auto_coincident(new_entity: &str, end: EndPoint, snapped: PointRef) -> SketchConstraint {
    let (end_str, _point_str) = match end {
        EndPoint::Start => ("a", "start"),
        EndPoint::End => ("b", "end"),
        EndPoint::Center => ("c", "center"),
    };
    let snapped_str = match snapped.point {
        EndPoint::Start => "start",
        EndPoint::End => "end",
        EndPoint::Center => "center",
    };
    SketchConstraint::Coincident {
        enabled: true,
        id: format!("c_auto_{new_entity}_{end_str}_{}_{snapped_str}", snapped.entity),
        a: PointRef { entity: new_entity.to_string(), point: end },
        b: snapped,
    }
}

/// 剛畫好的線接近水平或垂直時自動鎖方向；差太多就不鎖。
/// `tol_rad` 是角度容差（弧度），建議取吸附步距的一半、上限 5 度，例如
/// `tol_rad = (angle_step_deg.to_radians() / 2.0).min(5f64.to_radians())`
/// （等角度吸附真的有了再接它的步距，現在先直接傳數字）。
/// 不要用絕對 mm 容差（舊寫法 `dy <= tol`）：100mm 的線 dy 0.9mm 只有 0.5 度，
/// 2mm 的線 dy 0.9mm 是 27 度，兩個都會被判水平。
pub fn auto_orientation(line: &str, a: Vec2, b: Vec2, tol_rad: f64) -> Option<SketchConstraint> {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    if len2([dx, dy]) < 1e-12 {
        return None; // 零長線不判
    }
    let ang = dy.atan2(dx).abs(); // 0..PI
    if ang < tol_rad || (std::f64::consts::PI - ang) < tol_rad {
        Some(SketchConstraint::Horizontal { enabled: true, id: format!("c_auto_{line}_h"), line: line.to_string() })
    } else if (ang - std::f64::consts::FRAC_PI_2).abs() < tol_rad {
        Some(SketchConstraint::Vertical { enabled: true, id: format!("c_auto_{line}_v"), line: line.to_string() })
    } else {
        None
    }
}

/// 尺寸約束依目前幾何量到的值（Angle 為弧度）。參考尺寸顯示這個值；
/// 參考改回驅動時也拿它當新值，圖形不會跳。參照遺失或非尺寸約束回 None。
pub fn measure(ents: &[SketchEntity], c: &SketchConstraint) -> Option<f64> {
    match c {
        SketchConstraint::Distance { a, b, axis, .. } => Some(axis.measure(get_point(ents, a)?, get_point(ents, b)?)),
        SketchConstraint::Angle { a, b, .. } => {
            let (p1, q1) = line_of(find(ents, a)?)?;
            let (p2, q2) = line_of(find(ents, b)?)?;
            let (d1, d2) = (sub2(q1, p1), sub2(q2, p2));
            if len2(d1) < 1e-12 || len2(d2) < 1e-12 {
                return None;
            }
            Some(dot2(norm2(d1), norm2(d2)).clamp(-1.0, 1.0).acos())
        }
        SketchConstraint::Radius { circle, .. } => circle_of(find(ents, circle)?).map(|(_, r)| r),
        _ => None,
    }
}

/// 狀態列用：草圖是否完全定義（自由度 0、沒有衝突或壞掉的約束）。
/// 包裝 `sketch_diagnosis::analyze`；自由度不含整體平移，見該檔檔頭。
/// Ellipse／Spline 不參與求解，不計入。
pub fn is_fully_constrained(entities: &[SketchEntity], constraints: &[SketchConstraint]) -> bool {
    crate::sketch_diagnosis::analyze(entities, constraints).is_fully_defined()
}

// ---------------------------------------------------------------------------
// 檔案格式：.d123 加一個欄位，舊檔自動相容
// ---------------------------------------------------------------------------
//
// 草圖圖元現在放在 `geom::ProfileRef { entities, point }`（lib.rs）。
// 建議在 ProfileRef 旁邊加（不要動 SketchEntity 本身）：
//
//   #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
//   pub struct ProfileRef {
//       pub entities: Vec<SketchEntity>,
//       #[serde(default)]                       // <- 舊檔沒有這個欄位時當成空清單
//       pub constraints: Vec<SketchConstraint>,
//       pub point: Vec2,
//   }
//
// `#[serde(default)]` 是專案裡已有的寫法（lib.rs 的 Geom::FaceExtrude 等
// 欄位就是這樣標的），舊 .d123 讀進來不會壞檔，新檔才開始存約束。
// 約束 id 沿用 `new_entity_id` 的 `e_{seq}` 規則、或 `c_{seq}`，
// 不要用亂數：同一個檔案重開、重算，求解結果要是一樣的。


// ---------------------------------------------------------------------------
// 草圖智慧縮放（v0.21.1）：把倍率＋位移烘進圖元與約束，草圖平面不動
// ---------------------------------------------------------------------------
//
// 實體智慧縮放是乘 transform 的 scale；草圖不能那樣做：編輯草圖、尺寸約束
// 與擠出都以圖元局部座標為準，平面帶 scale 會讓顯示尺寸與約束值對不上。
// 所以這裡直接改圖元座標：p' = factor * p + offset（逐軸）。
//
// - 等比（fx == fy）：圓/弧半徑乘倍率，Distance/Radius 尺寸值乘倍率，
//   Angle 不變，其餘約束形狀不變，全部原樣保留。
// - 非等比：Line/Spline 座標逐軸縮放；Circle 變 Ellipse（rx = r*fx、
//   ry = r*fy，id 不變）；Ellipse 以矩陣特徵分解換算新半軸與旋轉角；
//   Arc 會變橢圓弧，資料結構沒有這種圖元，直接擋下並說明。
//   約束方面 Coincident/Horizontal/Vertical/Parallel/PointOnLine 在逐軸
//   縮放下精確保留；Distance/Angle 的值依縮放後幾何重算，約束仍成立；
//   Radius（圓已變橢圓）、Tangent（求解器只認圓/弧）擋下；
//   Perpendicular/Equal 先驗算縮放後是否仍成立（例如水平⊥垂直、兩條
//   水平線等長），不成立才擋下。停用的約束不擋：定義原樣保留，重新啟用
//   時求解器會把形狀拉回約束，是使用者自己的選擇。

/// 草圖圖元（含 2D 面輪廓點）縮放：回傳新圖元與新約束，輸入不動。
/// `factor` 兩軸都必須 > 0 且有限，`offset` 必須有限。
pub fn scale_sketch(
    entities: &[SketchEntity],
    constraints: &[SketchConstraint],
    factor: Vec2,
    offset: Vec2,
) -> Result<(Vec<SketchEntity>, Vec<SketchConstraint>), String> {
    if factor.iter().any(|v| !v.is_finite() || *v <= 0.0) || offset.iter().any(|v| !v.is_finite()) {
        return Err("尺寸必須大於 0".into());
    }
    let uniform = (factor[0] - factor[1]).abs() <= 1e-9 * factor[0].max(factor[1]);
    let at = |p: Vec2| [factor[0] * p[0] + offset[0], factor[1] * p[1] + offset[1]];

    let mut out: Vec<SketchEntity> = Vec::with_capacity(entities.len());
    for e in entities {
        out.push(match e {
            SketchEntity::Line { id, a, b } => SketchEntity::Line { id: id.clone(), a: at(*a), b: at(*b) },
            SketchEntity::Circle { id, c, r } => {
                if uniform {
                    SketchEntity::Circle { id: id.clone(), c: at(*c), r: r * factor[0] }
                } else {
                    SketchEntity::Ellipse { id: id.clone(), c: at(*c), rx: r * factor[0], ry: r * factor[1], rot: 0.0 }
                }
            }
            SketchEntity::Arc { id, c, r, a0, a1 } => {
                if !uniform {
                    return Err("非等比縮放不支援圓弧（會變成橢圓弧）：請等比縮放，或先刪除圓弧".into());
                }
                SketchEntity::Arc { id: id.clone(), c: at(*c), r: r * factor[0], a0: *a0, a1: *a1 }
            }
            SketchEntity::Ellipse { id, c, rx, ry, rot } => {
                let (rx2, ry2, rot2) = scale_ellipse_axes(*rx, *ry, *rot, factor);
                SketchEntity::Ellipse { id: id.clone(), c: at(*c), rx: rx2, ry: ry2, rot: rot2 }
            }
            SketchEntity::Spline { id, pts, closed } => SketchEntity::Spline {
                id: id.clone(),
                pts: pts.iter().map(|p| at(*p)).collect(),
                closed: *closed,
            },
        });
    }

    let mut cons: Vec<SketchConstraint> = Vec::with_capacity(constraints.len());
    for c in constraints {
        let mut c = c.clone();
        if uniform {
            match &mut c {
                SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. } => {
                    *value *= factor[0];
                }
                _ => {}
            }
            cons.push(c);
            continue;
        }
        if c.is_enabled() {
            match &c {
                SketchConstraint::Radius { .. } => {
                    return Err("非等比縮放不支援半徑約束（圓會變成橢圓）：請等比縮放，或先刪除半徑約束".into());
                }
                SketchConstraint::Tangent { .. } => {
                    return Err("非等比縮放會破壞相切約束：請等比縮放，或先停用／刪除該約束".into());
                }
                SketchConstraint::Perpendicular { a, b, .. } => {
                    let dir = |id: &str| {
                        find(&out, id).and_then(line_of).map(|(p, q)| sub2(q, p))
                    };
                    if let (Some(u), Some(v)) = (dir(a), dir(b)) {
                        let cos = dot2(u, v) / (len2(u) * len2(v)).max(1e-12);
                        if cos.abs() > 1e-6 {
                            return Err("非等比縮放會破壞垂直約束：請等比縮放，或先停用／刪除該約束".into());
                        }
                    }
                }
                SketchConstraint::Equal { a, b, .. } => {
                    let measure = |id: &str| match find(&out, id) {
                        Some(SketchEntity::Line { a: p, b: q, .. }) => Some(dist2(*p, *q)),
                        Some(SketchEntity::Circle { r, .. }) | Some(SketchEntity::Arc { r, .. }) => Some(*r),
                        _ => None,
                    };
                    match (measure(a), measure(b)) {
                        (Some(x), Some(y)) if (x - y).abs() <= 1e-6 * x.max(y).max(1.0) => {}
                        _ => {
                            return Err("非等比縮放會破壞相等約束：請等比縮放，或先停用／刪除該約束".into());
                        }
                    }
                }
                _ => {}
            }
        }
        match &mut c {
            SketchConstraint::Distance { a, b, value, axis, .. } => {
                // 依縮放後的兩點距離重算，尺寸約束跟著新形狀走（水平／垂直距只量那個軸）。
                // 參照不到的點（舊檔殘留約束）維持原值，求解時本來就會 failed。
                if let (Some(pa), Some(pb)) = (scale_point_of(&out, a), scale_point_of(&out, b)) {
                    *value = axis.measure(pa, pb);
                }
            }
            SketchConstraint::Angle { a, b, value, .. } => {
                let dir = |id: &str| find(&out, id).and_then(line_of).map(|(p, q)| sub2(q, p));
                if let (Some(u), Some(v)) = (dir(a), dir(b)) {
                    let cos = (dot2(u, v) / (len2(u) * len2(v)).max(1e-12)).clamp(-1.0, 1.0);
                    *value = cos.acos();
                }
            }
            _ => {}
        }
        cons.push(c);
    }
    Ok((out, cons))
}

/// `scale_sketch` 用的取點：比求解器的 `point_of` 多認 Ellipse 圓心
/// （圓非等比縮放後變橢圓，Distance 參照它的圓心仍要能重算）。
fn scale_point_of(ents: &[SketchEntity], r: &PointRef) -> Option<Vec2> {
    let e = find(ents, &r.entity)?;
    match (e, r.point) {
        (SketchEntity::Ellipse { c, .. }, EndPoint::Center) => Some(*c),
        _ => point_of(e, r.point),
    }
}

/// 橢圓逐軸縮放：A = diag(f) * R(rot) * diag(rx, ry)，新橢圓由
/// M = A * A^T 的特徵分解給出（半軸 = 特徵值平方根、rot = 主軸方向）。
fn scale_ellipse_axes(rx: f64, ry: f64, rot: f64, factor: Vec2) -> (f64, f64, f64) {
    let (sn, cs) = rot.sin_cos();
    // A 的兩欄：主軸與次軸縮放後的方向向量
    let u = [factor[0] * rx * cs, factor[1] * rx * sn];
    let v = [-factor[0] * ry * sn, factor[1] * ry * cs];
    let m00 = u[0] * u[0] + v[0] * v[0];
    let m01 = u[0] * u[1] + v[0] * v[1];
    let m11 = u[1] * u[1] + v[1] * v[1];
    let trace = m00 + m11;
    let disc = ((m00 - m11) * 0.5).hypot(m01);
    let l_max = (trace * 0.5 + disc).max(0.0);
    let l_min = (trace * 0.5 - disc).max(0.0);
    // 主軸方向角：對稱矩陣的標準公式
    let rot2 = 0.5 * (2.0 * m01).atan2(m00 - m11);
    (l_max.sqrt(), l_min.sqrt(), rot2)
}

// ---------------------------------------------------------------------------
// 測試：三個案例，拖一個點看其他點會不會跟著守住約束
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, a: Vec2, b: Vec2) -> SketchEntity {
        SketchEntity::Line { id: id.to_string(), a, b }
    }

    fn rect_with_coincidents() -> (Vec<SketchEntity>, Vec<SketchConstraint>) {
        // rect_entities（sketch.rs）產生的 4 條線，再補 4 個 Coincident。
        let ents = vec![
            line("e_1", [0.0, 0.0], [10.0, 0.0]),
            line("e_2", [10.0, 0.0], [10.0, 5.0]),
            line("e_3", [10.0, 5.0], [0.0, 5.0]),
            line("e_4", [0.0, 5.0], [0.0, 0.0]),
        ];
        let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
        let cons = vec![
            SketchConstraint::Coincident {
                enabled: true,
                id: "c_1".into(),
                a: pt("e_1", EndPoint::End),
                b: pt("e_2", EndPoint::Start),
            },
            SketchConstraint::Coincident {
                enabled: true,
                id: "c_2".into(),
                a: pt("e_2", EndPoint::End),
                b: pt("e_3", EndPoint::Start),
            },
            SketchConstraint::Coincident {
                enabled: true,
                id: "c_3".into(),
                a: pt("e_3", EndPoint::End),
                b: pt("e_4", EndPoint::Start),
            },
            SketchConstraint::Coincident {
                enabled: true,
                id: "c_4".into(),
                a: pt("e_4", EndPoint::End),
                b: pt("e_1", EndPoint::Start),
            },
            SketchConstraint::Horizontal { enabled: true, id: "c_5".into(), line: "e_1".into() },
            SketchConstraint::Horizontal { enabled: true, id: "c_6".into(), line: "e_3".into() },
            SketchConstraint::Vertical { enabled: true, id: "c_7".into(), line: "e_2".into() },
            SketchConstraint::Vertical { enabled: true, id: "c_8".into(), line: "e_4".into() },
        ];
        (ents, cons)
    }

    #[test]
    fn rect_stays_closed_when_a_corner_moves() {
        // 案例 1：矩形加圓角孔的前半——先測矩形封閉。
        // 拖 e_1 的尾端，Coincident 要把 e_2 的起點一起帶走，矩形不斷開。
        let (mut ents, cons) = rect_with_coincidents();
        if let SketchEntity::Line { b, .. } = &mut ents[0] {
            *b = [12.0, 0.5];
        }
        let r = solve(&mut ents, &cons);
        assert!(r.converged, "max_error={}", r.max_error);
        assert!(r.failed.is_empty());
        // e_1 尾端 == e_2 起點（重合守住了）。
        let p1 = point_of(&ents[0], EndPoint::End).unwrap();
        let p2 = point_of(&ents[1], EndPoint::Start).unwrap();
        assert!(dist2(p1, p2) < 1e-6);
    }

    #[test]
    fn rect_corner_drag_far_converges() {
        // 回歸測試：矩形閉環殘差每輪只減半，舊 MAX_ITER=20 時拖角到
        // (12,2) 第 20 輪殘差 2.7e-6 被誤判不收斂、rollback，拖曳凍結。
        // 拖到 (20,10)（斜拖 10x5mm）也要收斂、四角重合守住。
        let (mut ents, cons) = rect_with_coincidents();
        if let SketchEntity::Line { b, .. } = &mut ents[0] {
            *b = [20.0, 10.0];
        }
        let r = solve(&mut ents, &cons);
        assert!(r.converged, "max_error={} iterations={}", r.max_error, r.iterations);
        assert!(r.failed.is_empty());
        for (i, p) in [(0, EndPoint::End), (1, EndPoint::Start)] {
            let q = point_of(&ents[i], p).unwrap();
            assert!(dist2(q, [20.0, 10.0]) > 1.0, "沒 pin 時角落本來就會 lag，不該貼在目標上");
        }
        let p1 = point_of(&ents[0], EndPoint::End).unwrap();
        let p2 = point_of(&ents[1], EndPoint::Start).unwrap();
        assert!(dist2(p1, p2) < 1e-6, "四角重合沒守住");
    }

    #[test]
    fn rect_corner_drag_pinned_reaches_target() {
        // pin 被拖點：角落要真的到目標位置（不 lag），夥伴點跟著到，
        // 矩形維持水平/垂直（e_1 水平 y=10、e_2 垂直 x=20）。
        let (mut ents, cons) = rect_with_coincidents();
        if let SketchEntity::Line { b, .. } = &mut ents[0] {
            *b = [20.0, 10.0];
        }
        let pinned = PointRef { entity: "e_1".into(), point: EndPoint::End };
        let r = solve_pinned(&mut ents, &cons, Some(&pinned));
        assert!(r.converged, "max_error={} iterations={}", r.max_error, r.iterations);
        assert!(r.failed.is_empty());
        let corner = point_of(&ents[0], EndPoint::End).unwrap();
        assert!(dist2(corner, [20.0, 10.0]) < 1e-6, "被拖角落沒到目標：{corner:?}");
        let partner = point_of(&ents[1], EndPoint::Start).unwrap();
        assert!(dist2(partner, [20.0, 10.0]) < 1e-6, "Coincident 夥伴沒跟到：{partner:?}");
        let (a1, b1) = line_of(&ents[0]).unwrap();
        assert!((a1[1] - 10.0).abs() < 1e-5 && (b1[1] - 10.0).abs() < 1e-5, "e_1 不水平");
        let (a2, b2) = line_of(&ents[1]).unwrap();
        assert!((a2[0] - 20.0).abs() < 1e-5 && (b2[0] - 20.0).abs() < 1e-5, "e_2 不垂直");
    }

    #[test]
    fn disabled_constraint_does_not_solve() {
        // 停用 Horizontal 後，把線歪掉求解不該被拉平；重新啟用就拉回水平。
        let mut ents = vec![line("e_1", [0.0, 0.0], [10.0, 2.0])];
        let mut cons = vec![SketchConstraint::Horizontal { enabled: true, id: "c_1".into(), line: "e_1".into() }];
        cons[0].set_enabled(false);
        assert!(!cons[0].is_enabled());
        let r = solve(&mut ents, &cons);
        assert!(r.converged);
        let (_, b) = line_of(&ents[0]).unwrap();
        assert!((b[1] - 2.0).abs() < 1e-9, "停用的約束不該動圖元");
        cons[0].set_enabled(true);
        let r = solve(&mut ents, &cons);
        assert!(r.converged);
        let (a, b) = line_of(&ents[0]).unwrap();
        assert!((a[1] - b[1]).abs() < 1e-6, "重新啟用後要拉回水平");
    }

    #[test]
    fn constraint_enabled_serde_compat() {
        // 舊 .d123 沒有 enabled 欄位 → 預設啟用；停用的寫得出去、讀得回來；
        // 啟用的不寫 enabled，檔案形狀跟以前一樣。
        let old: SketchConstraint =
            serde_json::from_str(r#"{"type":"horizontal","id":"c_1","line":"e_1"}"#).unwrap();
        assert!(old.is_enabled());
        let mut disabled = old.clone();
        disabled.set_enabled(false);
        let json = serde_json::to_string(&disabled).unwrap();
        assert!(json.contains(r#""enabled":false"#), "{json}");
        let back: SketchConstraint = serde_json::from_str(&json).unwrap();
        assert!(!back.is_enabled());
        let json_on = serde_json::to_string(&old).unwrap();
        assert!(!json_on.contains("enabled"), "{json_on}");
    }

    #[test]
    fn reference_and_axis_serde_compat() {
        // 舊檔的距離沒有 reference／axis → 驅動、對齊；預設值不寫出去。
        let old: SketchConstraint = serde_json::from_str(
            r#"{"type":"distance","id":"d_1","a":{"entity":"e_1","point":"start"},"b":{"entity":"e_1","point":"end"},"value":10.0}"#,
        )
        .unwrap();
        assert!(old.is_driving() && !old.is_reference());
        let SketchConstraint::Distance { axis, .. } = &old else { panic!() };
        assert_eq!(*axis, DimAxis::Aligned);
        let json = serde_json::to_string(&old).unwrap();
        assert!(!json.contains("reference") && !json.contains("axis"), "{json}");

        let mut r = old.clone();
        assert!(r.set_reference(true));
        if let SketchConstraint::Distance { axis, .. } = &mut r {
            *axis = DimAxis::Vertical;
        }
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains(r#""reference":true"#) && json.contains(r#""axis":"vertical""#), "{json}");
        let back: SketchConstraint = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
        assert!(back.is_reference() && !back.is_driving());
    }

    #[test]
    fn two_dimensions_sharing_an_endpoint_fall_back() {
        // 總寬 120 與右段 40 都拉右端點：投影法會來回拉扯，後備解法要解得出來。
        let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
        let mut ents = vec![line("e_1", [0.0, 0.0], [62.0, 0.0]), line("e_2", [62.0, 0.0], [120.0, 0.0])];
        let d = |id: &str, a, b, v| SketchConstraint::Distance {
            id: id.into(),
            a,
            b,
            value: v,
            enabled: true,
            reference: false,
            axis: DimAxis::Aligned,
        };
        let cons = vec![
            SketchConstraint::Coincident { enabled: true, id: "c_1".into(), a: pt("e_1", EndPoint::End), b: pt("e_2", EndPoint::Start) },
            SketchConstraint::Horizontal { enabled: true, id: "c_2".into(), line: "e_1".into() },
            SketchConstraint::Horizontal { enabled: true, id: "c_3".into(), line: "e_2".into() },
            d("d_total", pt("e_1", EndPoint::Start), pt("e_2", EndPoint::End), 120.0),
            d("d_right", pt("e_2", EndPoint::Start), pt("e_2", EndPoint::End), 40.0),
        ];
        let r = solve(&mut ents, &cons);
        assert!(r.converged, "{r:?}");
        assert!((measure(&ents, &cons[3]).unwrap() - 120.0).abs() < 1e-6);
        assert!((measure(&ents, &cons[4]).unwrap() - 40.0).abs() < 1e-6);
    }

    #[test]
    fn reference_dimension_does_not_move_geometry() {
        let mut ents = vec![line("e_1", [0.0, 0.0], [10.0, 0.0])];
        let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
        let cons = vec![SketchConstraint::Distance {
            id: "d_1".into(),
            a: pt("e_1", EndPoint::Start),
            b: pt("e_1", EndPoint::End),
            value: 25.0,
            enabled: true,
            reference: true,
            axis: DimAxis::Aligned,
        }];
        let r = solve(&mut ents, &cons);
        assert!(r.failed.is_empty(), "{r:?}");
        let SketchEntity::Line { b, .. } = &ents[0] else { panic!() };
        assert_eq!(*b, [10.0, 0.0]);
        assert!((measure(&ents, &cons[0]).unwrap() - 10.0).abs() < 1e-12);
    }

    #[test]
    fn slot_two_arcs_and_two_lines() {
        // 案例 2：長圓槽——兩條平行線 + 兩端半圓弧，弧與線相切、等半徑。
        let mut ents = vec![
            line("e_1", [0.0, 5.0], [20.0, 5.0]),
            line("e_2", [0.0, -5.0], [20.0, -5.0]),
            SketchEntity::Arc { id: "e_3".into(), c: [0.0, 0.0], r: 5.0, a0: std::f64::consts::FRAC_PI_2, a1: 3.0 * std::f64::consts::FRAC_PI_2 },
            SketchEntity::Arc { id: "e_4".into(), c: [20.0, 0.0], r: 5.0, a0: -std::f64::consts::FRAC_PI_2, a1: std::f64::consts::FRAC_PI_2 },
        ];
        let cons = vec![
            SketchConstraint::Parallel { enabled: true, id: "c_1".into(), a: "e_1".into(), b: "e_2".into() },
            SketchConstraint::Equal { enabled: true, id: "c_2".into(), a: "e_3".into(), b: "e_4".into() },
            SketchConstraint::Radius { enabled: true, id: "c_3".into(), circle: "e_3".into(), value: 5.0, reference: false },
            SketchConstraint::Distance {
                enabled: true,
                id: "c_4".into(),
                a: PointRef { entity: "e_1".into(), point: EndPoint::Start },
                b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
                value: 10.0,
                reference: false,
                axis: DimAxis::Aligned,
            },
        ];
        // 先擾動：測試前兩線本來就平行、等半徑 5、距離 10，全部已滿足，
        // `solve` 什麼都不做也會過，solver 壞了也測不出來。先把 e_2 歪掉、
        // e_4 半徑改掉，再看求解器能不能拉回來。擾動量要小（dy 誤差 0.2）：
        // Parallel / Distance 來回拉的誤差每輪只縮一半，擾動小一點
        // 收斂輪數才穩定（迭代上限已放寬到 100，見 MAX_ITER）。
        if let SketchEntity::Line { b, .. } = &mut ents[1] {
            *b = [20.0, -4.8];
        }
        if let SketchEntity::Arc { r, .. } = &mut ents[3] {
            *r = 4.8;
        }
        let r = solve(&mut ents, &cons);
        assert!(r.converged, "max_error={}", r.max_error);
        // 還要驗終態：兩線平行、兩弧等半徑 5、兩線距離 10，缺一不可。
        let (p1, q1) = line_of(&ents[0]).unwrap();
        let (p2, q2) = line_of(&ents[1]).unwrap();
        let d1 = norm2(sub2(q1, p1));
        let d2 = norm2(sub2(q2, p2));
        assert!(dot2(d1, d2).abs() > 1.0 - 1e-6, "兩線不平行");
        let (_, r3) = circle_of(&ents[2]).unwrap();
        let (_, r4) = circle_of(&ents[3]).unwrap();
        assert!((r3 - 5.0).abs() < 1e-6 && (r4 - 5.0).abs() < 1e-6, "兩弧半徑不等於 5");
        assert!((dist2(p1, p2) - 10.0).abs() < 1e-6, "兩線距離不等於 10");
    }

    #[test]
    fn bolt_circle_equal_radii() {
        // 案例 3：等分圓孔——4 個圓等半徑，改一個半徑其他跟著變。
        let mut ents: Vec<SketchEntity> = (0..4)
            .map(|i| SketchEntity::Circle {
                id: format!("e_{}", i + 1),
                c: [10.0 * (i as f64), 0.0],
                r: 3.0,
            })
            .collect();
        let cons = vec![
            SketchConstraint::Equal { enabled: true, id: "c_1".into(), a: "e_1".into(), b: "e_2".into() },
            SketchConstraint::Equal { enabled: true, id: "c_2".into(), a: "e_1".into(), b: "e_3".into() },
            SketchConstraint::Equal { enabled: true, id: "c_3".into(), a: "e_1".into(), b: "e_4".into() },
            SketchConstraint::Radius { enabled: true, id: "c_4".into(), circle: "e_1".into(), value: 4.0, reference: false },
        ];
        let r = solve(&mut ents, &cons);
        assert!(r.converged);
        for e in &ents {
            if let SketchEntity::Circle { r, .. } = e {
                assert!((*r - 4.0).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn radius_dimension_change_drives_equal_circles() {
        // Stage 5：改 Radius 值（模擬 `UpdateDimension`）後 solve 收斂到新半徑，
        // Equal 的另一顆圓跟著變。
        let mut ents = vec![
            SketchEntity::Circle { id: "e_1".into(), c: [0.0, 0.0], r: 3.0 },
            SketchEntity::Circle { id: "e_2".into(), c: [20.0, 0.0], r: 3.0 },
        ];
        let mut cons = vec![
            SketchConstraint::Equal { enabled: true, id: "c_1".into(), a: "e_1".into(), b: "e_2".into() },
            SketchConstraint::Radius { enabled: true, id: "c_2".into(), circle: "e_1".into(), value: 4.0, reference: false },
        ];
        let r = solve(&mut ents, &cons);
        assert!(r.converged);
        for e in &ents {
            if let SketchEntity::Circle { r, .. } = e {
                assert!((*r - 4.0).abs() < 1e-6);
            }
        }
        // 使用者把尺寸從 4 改成 6：兩顆圓都要跟到 6。
        if let SketchConstraint::Radius { value, .. } = &mut cons[1] {
            *value = 6.0;
        }
        let r = solve(&mut ents, &cons);
        assert!(r.converged, "max_error={}", r.max_error);
        assert!(r.failed.is_empty());
        for e in &ents {
            if let SketchEntity::Circle { r, .. } = e {
                assert!((*r - 6.0).abs() < 1e-6, "半徑沒跟到 6：{r}");
            }
        }
    }

    #[test]
    fn angle_dimension_change_rotates_line() {
        // Stage 5：改 Angle 值（弧度，UI 顯示度）後方向正確、長度不變。
        let deg30 = 30f64.to_radians();
        let mut ents = vec![
            line("e_1", [0.0, 0.0], [10.0, 0.0]),
            line("e_2", [0.0, 0.0], [10.0 * deg30.cos(), 10.0 * deg30.sin()]),
        ];
        let mut cons = vec![SketchConstraint::Angle {
            enabled: true,
            id: "c_1".into(),
            a: "e_1".into(),
            b: "e_2".into(),
            value: deg30,
            reference: false,
        }];
        let r = solve(&mut ents, &cons);
        assert!(r.converged);
        // 角度從 30° 改成 90°：e_2 轉到與 e_1 垂直，長度仍是 10。
        if let SketchConstraint::Angle { value, .. } = &mut cons[0] {
            *value = std::f64::consts::FRAC_PI_2;
        }
        let r = solve(&mut ents, &cons);
        assert!(r.converged, "max_error={}", r.max_error);
        assert!(r.failed.is_empty());
        let (p1, q1) = line_of(&ents[0]).unwrap();
        let (p2, q2) = line_of(&ents[1]).unwrap();
        let d1 = norm2(sub2(q1, p1));
        let d2 = norm2(sub2(q2, p2));
        assert!(dot2(d1, d2).abs() < 1e-6, "兩線夾角不是 90°：dot={}", dot2(d1, d2));
        assert!((dist2(p2, q2) - 10.0).abs() < 1e-6, "e_2 長度變了");
    }

    #[test]
    fn distance_dimension_change_moves_b_only() {
        // Stage 5：改 Distance 值後 b 點跟著走、a 點不動（§5(i) 只動 b 的取捨）。
        let mut ents = vec![line("e_1", [0.0, 0.0], [10.0, 0.0]), line("e_2", [20.0, 0.0], [30.0, 0.0])];
        let mut cons = vec![SketchConstraint::Distance {
            enabled: true,
            id: "c_1".into(),
            a: PointRef { entity: "e_1".into(), point: EndPoint::End },
            b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
            value: 10.0,
            reference: false,
            axis: DimAxis::Aligned,
        }];
        let r = solve(&mut ents, &cons);
        assert!(r.converged);
        if let SketchConstraint::Distance { value, .. } = &mut cons[0] {
            *value = 15.0;
        }
        let r = solve(&mut ents, &cons);
        assert!(r.converged, "max_error={}", r.max_error);
        let p1 = point_of(&ents[0], EndPoint::End).unwrap();
        let p2 = point_of(&ents[1], EndPoint::Start).unwrap();
        assert!((p1[0] - 10.0).abs() < 1e-6, "a 點不該動：{p1:?}");
        assert!((dist2(p1, p2) - 15.0).abs() < 1e-6, "b 點沒拉到 15：{p2:?}");
    }

    #[test]
    fn dimension_bad_value_fails_softly() {
        // Stage 5：Radius／Distance ≤ 0、Angle 超出 0..PI 時進 failed、不收斂、
        // 圖元整個 rollback（求解器端防呆，`UpdateDimension` 那邊還會再擋一次）。
        let bad = vec![
            (vec![SketchEntity::Circle { id: "e_1".into(), c: [0.0, 0.0], r: 3.0 }],
             vec![SketchConstraint::Radius { enabled: true, id: "c_1".into(), circle: "e_1".into(), value: 0.0, reference: false }]),
            (vec![line("e_1", [0.0, 0.0], [10.0, 0.0]), line("e_2", [20.0, 0.0], [30.0, 0.0])],
             vec![SketchConstraint::Distance {
                enabled: true,
                id: "c_1".into(),
                a: PointRef { entity: "e_1".into(), point: EndPoint::End },
                b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
                value: -5.0,
                reference: false,
                axis: DimAxis::Aligned,
            }]),
            (vec![line("e_1", [0.0, 0.0], [10.0, 0.0]), line("e_2", [0.0, 0.0], [0.0, 10.0])],
             vec![SketchConstraint::Angle { enabled: true, id: "c_1".into(), a: "e_1".into(), b: "e_2".into(), value: 4.0, reference: false }]),
        ];
        for (mut ents, cons) in bad {
            let before = ents.clone();
            let r = solve(&mut ents, &cons);
            assert!(r.failed.contains(&"c_1".to_string()), "壞尺寸沒進 failed：{r:?}");
            assert!(!r.converged);
            assert_eq!(ents, before, "壞尺寸求解後圖元被改了");
        }
    }

    #[test]
    fn fully_constrained_needs_every_entity_referenced() {
        // 矩形補上寬、高兩個尺寸 → 已約束；沒約束、或只有一條 → 未完全約束。
        // （v0.24 起改成真的自由度計算：只有重合＋水平／垂直的矩形還缺寬、高 2 個自由度。）
        let (ents, mut cons) = rect_with_coincidents();
        assert!(!is_fully_constrained(&ents, &cons), "沒標尺寸的矩形不該算已約束");
        let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
        cons.push(SketchConstraint::Distance {
            enabled: true,
            id: "d_w".into(),
            a: pt("e_1", EndPoint::Start),
            b: pt("e_1", EndPoint::End),
            value: 10.0,
            reference: false,
            axis: DimAxis::Aligned,
        });
        cons.push(SketchConstraint::Distance {
            enabled: true,
            id: "d_h".into(),
            a: pt("e_2", EndPoint::Start),
            b: pt("e_2", EndPoint::End),
            value: 5.0,
            reference: false,
            axis: DimAxis::Aligned,
        });
        assert!(is_fully_constrained(&ents, &cons));
        assert!(!is_fully_constrained(&ents, &[]));
        assert!(!is_fully_constrained(&ents, &cons[..1]));
    }

    #[test]
    fn missing_reference_fails_softly() {
        // 參照遺失（圖元被刪）時：該條約束進 failed，其他約束照常試解，
        // 整體不收斂就整個 rollback，不靜悄悄算錯、不把半成品寫檔。
        let (mut ents, cons) = rect_with_coincidents();
        let mut expected = ents.clone();
        expected.retain(|e| entity_id(e) != "e_2");
        ents.retain(|e| entity_id(e) != "e_2");
        let r = solve(&mut ents, &cons);
        assert!(r.failed.contains(&"c_1".to_string()));
        assert!(!r.converged);
        assert_eq!(ents, expected);
    }
    #[test]
    fn scale_sketch_uniform_scales_entities_and_dimensions() {
        // 矩形＋圓：等比 2 倍、位移 (5,-3)，尺寸約束值跟著 2 倍，
        // 角度不變，縮放後求解仍收斂（形狀比例不變）。
        let (mut ents, mut cons) = rect_with_coincidents();
        ents.push(SketchEntity::Circle { id: "e_9".into(), c: [5.0, 2.5], r: 2.0 });
        let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
        cons.push(SketchConstraint::Distance {
            enabled: true,
            id: "c_d".into(),
            a: pt("e_1", EndPoint::Start),
            b: pt("e_1", EndPoint::End),
            value: 10.0,
            reference: false,
            axis: DimAxis::Aligned,
        });
        cons.push(SketchConstraint::Radius { enabled: true, id: "c_r".into(), circle: "e_9".into(), value: 2.0, reference: false });
        cons.push(SketchConstraint::Angle { enabled: true, id: "c_a".into(), a: "e_1".into(), b: "e_2".into(), value: std::f64::consts::FRAC_PI_2, reference: false });
        let (out, cons2) = scale_sketch(&ents, &cons, [2.0, 2.0], [5.0, -3.0]).unwrap();
        assert_eq!(line_of(&out[0]).unwrap(), ([5.0, -3.0], [25.0, -3.0]));
        assert!(matches!(&out[4], SketchEntity::Circle { c, r, .. } if *c == [15.0, 2.0] && *r == 4.0));
        let values: Vec<f64> = cons2
            .iter()
            .filter_map(|c| match c {
                SketchConstraint::Distance { value, .. }
                | SketchConstraint::Radius { value, .. }
                | SketchConstraint::Angle { value, .. } => Some(*value),
                _ => None,
            })
            .collect();
        assert_eq!(values[0], 20.0);
        assert_eq!(values[1], 4.0);
        assert!((values[2] - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        let mut solved = out.clone();
        assert!(solve(&mut solved, &cons2).converged);
    }

    #[test]
    fn scale_sketch_nonuniform_circle_becomes_ellipse_and_dims_recompute() {
        // 非等比 (2, 0.5)：圓變橢圓、水平距離尺寸 ×2、垂直距離 ×0.5、
        // 水平⊥垂直仍成立不擋；圓弧與半徑約束擋下並說明。
        let ents = vec![
            line("e_1", [0.0, 0.0], [10.0, 0.0]),
            line("e_2", [10.0, 0.0], [10.0, 5.0]),
            SketchEntity::Circle { id: "e_3".into(), c: [5.0, 2.5], r: 2.0 },
        ];
        let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
        let cons = vec![
            SketchConstraint::Perpendicular { enabled: true, id: "c_p".into(), a: "e_1".into(), b: "e_2".into() },
            SketchConstraint::Distance {
                enabled: true,
                id: "c_dx".into(),
                a: pt("e_1", EndPoint::Start),
                b: pt("e_1", EndPoint::End),
                value: 10.0,
                reference: false,
                axis: DimAxis::Aligned,
            },
            SketchConstraint::Distance {
                enabled: true,
                id: "c_dy".into(),
                a: pt("e_2", EndPoint::Start),
                b: pt("e_2", EndPoint::End),
                value: 5.0,
                reference: false,
                axis: DimAxis::Aligned,
            },
        ];
        let (out, cons2) = scale_sketch(&ents, &cons, [2.0, 0.5], [0.0, 0.0]).unwrap();
        assert!(matches!(&out[2], SketchEntity::Ellipse { c, rx, ry, rot, .. }
            if *c == [10.0, 1.25] && *rx == 4.0 && *ry == 1.0 && *rot == 0.0));
        let dists: Vec<f64> = cons2
            .iter()
            .filter_map(|c| match c {
                SketchConstraint::Distance { value, .. } => Some(*value),
                _ => None,
            })
            .collect();
        assert_eq!(dists, vec![20.0, 2.5]);

        let arc = vec![SketchEntity::Arc { id: "e_1".into(), c: [0.0, 0.0], r: 5.0, a0: 0.0, a1: 1.0 }];
        let err = scale_sketch(&arc, &[], [2.0, 1.0], [0.0, 0.0]).unwrap_err();
        assert!(err.contains("橢圓弧"), "{err}");
        // 等比縮放圓弧正常
        let (out, _) = scale_sketch(&arc, &[], [2.0, 2.0], [1.0, 1.0]).unwrap();
        assert!(matches!(&out[0], SketchEntity::Arc { c, r, .. } if *c == [1.0, 1.0] && *r == 10.0));

        let radius = vec![SketchConstraint::Radius { enabled: true, id: "c_r".into(), circle: "e_3".into(), value: 2.0, reference: false }];
        let err = scale_sketch(&ents, &radius, [2.0, 1.0], [0.0, 0.0]).unwrap_err();
        assert!(err.contains("半徑約束"), "{err}");
        // 停用的半徑約束不擋，定義原樣保留
        let mut off = radius.clone();
        off[0].set_enabled(false);
        assert!(scale_sketch(&ents, &off, [2.0, 1.0], [0.0, 0.0]).is_ok());
        // 斜線垂直在非等比下會破壞，擋下
        let diag = vec![line("e_1", [0.0, 0.0], [10.0, 10.0]), line("e_2", [0.0, 10.0], [10.0, 0.0])];
        let perp = vec![SketchConstraint::Perpendicular { enabled: true, id: "c_p".into(), a: "e_1".into(), b: "e_2".into() }];
        assert!(scale_sketch(&diag, &perp, [2.0, 1.0], [0.0, 0.0]).is_err());
        assert!(scale_sketch(&diag, &perp, [2.0, 2.0], [0.0, 0.0]).is_ok());
        assert!(scale_sketch(&ents, &[], [0.0, 1.0], [0.0, 0.0]).is_err());
    }

    #[test]
    fn stretch_line_moves_moving_end_and_partner_follows() {
        // 矩形底邊拉長到 16：起點固定、終點沿邊移動，重合的右邊起點跟著走。
        let (mut ents, mut cons) = rect_with_coincidents();
        stretch_line(&mut ents, &mut cons, "e_1", 16.0, EndPoint::End).unwrap();
        let (a, b) = line_of(&ents[0]).unwrap();
        assert!(dist2(a, [0.0, 0.0]) < 1e-6, "固定端不該動：{a:?}");
        assert!(dist2(b, [16.0, 0.0]) < 1e-6, "移動端應到 (16,0)：{b:?}");
        let partner = point_of(&ents[1], EndPoint::Start).unwrap();
        assert!(dist2(partner, b) < 1e-6, "Coincident 夥伴沒跟到：{partner:?}");
        // 往起點方向拉伸：終點固定、起點沿邊移動到 -4。
        stretch_line(&mut ents, &mut cons, "e_1", 20.0, EndPoint::Start).unwrap();
        let (a, b) = line_of(&ents[0]).unwrap();
        assert!(dist2(b, [16.0, 0.0]) < 1e-6, "固定端不該動：{b:?}");
        assert!(dist2(a, [-4.0, 0.0]) < 1e-6, "移動端應到 (-4,0)：{a:?}");
    }

    #[test]
    fn stretch_line_syncs_distance_constraint() {
        // 邊上有啟用的 Distance 尺寸約束：拉伸同步改約束值，不打架。
        let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
        let mut ents = vec![line("e_1", [0.0, 0.0], [10.0, 0.0])];
        let mut cons = vec![
            SketchConstraint::Horizontal { enabled: true, id: "c_h".into(), line: "e_1".into() },
            SketchConstraint::Distance {
                enabled: true,
                id: "c_d".into(),
                a: pt("e_1", EndPoint::End),
                b: pt("e_1", EndPoint::Start),
                value: 10.0,
                reference: false,
                axis: DimAxis::Aligned,
            },
        ];
        stretch_line(&mut ents, &mut cons, "e_1", 14.0, EndPoint::End).unwrap();
        let (a, b) = line_of(&ents[0]).unwrap();
        assert!((dist2(a, b) - 14.0).abs() < 1e-6);
        assert!(matches!(&cons[1], SketchConstraint::Distance { value, .. } if *value == 14.0));
        // 停用的尺寸約束不跟著改值（定義保留），拉伸照常。
        cons[1].set_enabled(false);
        stretch_line(&mut ents, &mut cons, "e_1", 8.0, EndPoint::End).unwrap();
        assert!(matches!(&cons[1], SketchConstraint::Distance { value, .. } if *value == 14.0));
        // 無效邊長／找不到線段：錯誤且不動圖元。
        let before = ents.clone();
        assert!(stretch_line(&mut ents, &mut cons, "e_1", 0.0, EndPoint::End).is_err());
        assert!(stretch_line(&mut ents, &mut cons, "nope", 5.0, EndPoint::End).is_err());
        assert_eq!(ents, before);
    }

    #[test]
    fn move_point_solved_drags_endpoint_with_partner() {
        let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
        let (mut ents, cons) = rect_with_coincidents();
        let p = pt("e_1", EndPoint::End);
        move_point_solved(&mut ents, &cons, &p, [20.0, 10.0]).unwrap();
        let corner = point_of(&ents[0], EndPoint::End).unwrap();
        assert!(dist2(corner, [20.0, 10.0]) < 1e-6, "{corner:?}");
        let partner = point_of(&ents[1], EndPoint::Start).unwrap();
        assert!(dist2(partner, [20.0, 10.0]) < 1e-6, "{partner:?}");
        assert!(move_point_solved(&mut ents, &cons, &pt("nope", EndPoint::End), [0.0, 0.0]).is_err());
    }

    #[test]
    fn scale_sketch_rotated_ellipse_axes() {
        // 旋轉 90° 的橢圓 rx=10（沿 Y）、ry=5（沿 X），X 放大 2 倍後
        // 變成 rx=10 沿 X、ry=10 沿 Y 的圓形橢圓（半軸皆 10）。
        let ents = vec![SketchEntity::Ellipse {
            id: "e_1".into(),
            c: [0.0, 0.0],
            rx: 10.0,
            ry: 5.0,
            rot: std::f64::consts::FRAC_PI_2,
        }];
        let (out, _) = scale_sketch(&ents, &[], [2.0, 1.0], [0.0, 0.0]).unwrap();
        let SketchEntity::Ellipse { rx, ry, .. } = out[0] else { panic!("expected ellipse") };
        assert!((rx - 10.0).abs() < 1e-9 && (ry - 10.0).abs() < 1e-9, "rx={rx} ry={ry}");
    }
}

// ---------------------------------------------------------------------------
// 修正紀錄（2026-12-11，任務 1 + 任務 3 審查，對 repo v0.17.0 commit 374579a
// 實測驗證後寫回；組裝、STEP 匯入完全沒動，全部是 2D 約束的修正）
// ---------------------------------------------------------------------------
//
// 任務 1（自動約束接進 SketchSession / SnapConfig）——1 個真 bug：
//   1. `auto_orientation` 用絕對 mm 容差（`dy <= tol`）判水平/垂直：
//      改用角度容差 `tol_rad`（弧度），簽名改成
//      `auto_orientation(line, a, b, tol_rad)`，零長線回傳 None。
//
// 任務 3（投影邏輯逐項驗證）——8 個要改、1 個設計取捨：
//   1. Tangent 直線切圓正負號 bug：`dist_point_to_line` 回傳 abs() 無號距離，
//      圓心在法線反側時越推越近。改用有號距離 `s = dot(cc - p, n)`，
//      `delta = dir * (r - |s|)` 往正確那側推；方向用 `s >= 0` 判，
//      不用 `signum()`（s == 0 時 signum 是 0，推不動）。
//   2. Tangent 順序敏感 bug：`a` 是圓、`b` 是線時直接 fail。先正規化順序，
//      兩種寫法都支援，Arc 切線反過來也一起 cover。
//   3. `solve()` 收斂判斷過樂觀、沒 rollback：`max_err` 是投影當下量到的，
//      後面投影可能破壞前面約束。改成備份 + 驗證 pass（複製一份再跑一輪，
//      只量終態殘差），不收斂就整個還原。
//   4. Arc 端點問題：`set_point` 舊寫法繞圓心轉角度、半徑不變，目標點不在圓上
//      時永遠到不了。改成整顆平移（圓心跟著端點走，角度、半徑不變）。
//   5. `rotate_line_to` 沒零長保護：`norm2([0,0])` 回傳 `[1.0, 0.0]` 不是 NaN，
//      零長線會被靜悄悄判錯（平行誤判已收斂、垂直白跑 20 次）。呼叫端先擋
//      零長；`line_normal` 也一樣，註解已標明。
//   6. Angle 單位不一致：內部統一弧度、UI 才顯示度；md 草稿的「單位度」已改。
//   7. Radius 沒防呆：`value <= 0` 直接設出負半徑。求解器先擋進 failed，
//      `UpdateDimension` 改尺寸那邊也要擋一次。
//   8. slot 測試無效：測試前全部已滿足，solver 壞了也測不出來。先擾動
//      （e_2 尾端改 -4.8、e_4 半徑改 4.8；擾動量要小，否則 20 輪收斂不到
//      1e-6），再驗終態平行、等半徑 5、距離 10。
//   9. Equal / Distance 只動 b 不動 a：設計取捨，不是 bug。a 是錨點、b 跟著走；
//      md 草稿舊版「Equal 取平均」已改成只動 b。
//
// 對 repo 驗證後修正的前提（任務 1 接法要照這個修）：
//   - `SketchEntity`、`Vec2`、`new_entity_id`、`entity_id`、`rect_entities`
//     全部跟草稿一致，可直接用。
//   - `SnapConfig` 不存在，`grid_step_mm` 在 `SketchSession` 上，`angle_step_deg`
//     與角度吸附不存在：Horizontal / Vertical 改從幾何角度算。
//   - `SketchSnapKind` 有 6 種（End / Mid / Center / Edge / Grid / Free），
//     無 AngleSnap；`snap_points` 只回傳 `{ p, kind }` 無來源圖元：
//     自動重合改用 `find_point_near` 位置反查，`auto_coincident` 的 id 改帶
//     目標圖元與端點防撞；衝突檢查用 `would_conflict` 在副本上先解一次。
//   - `SketchSession` 在 `apps/drawing123d/src/sketch_ctrl.rs`，不在 geom。
//
// Stage 5 補修（2026-12-11，審查員對分支版的再審查；見 v0.18 規劃 §5）
//   1. Distance 補 `value <= 0` 防呆（§5(g) 漏了 Distance，只擋了 Radius）。
//   2. Equal 兩處補現場註解（§5(i)：`scale_line_to`、圓等半徑分支）。
//   3. Angle 補 value 範圍檢查（0..PI 弧度，超出直接進 failed）。
//   4. Equal 線分支補 a 零長檢查（target = 0 時不要先把 b 縮成一點）。
//   5. `solve()` 驗證 pass 改跑兩輪再量殘差；另加退化檢查：求解不能把
//      非零長的線壓成一點（同一條線又 Horizontal 又 Vertical 時，兩條約束
//      在零長點上都「滿足」，線卻被壓扁了——要算不收斂、rollback）。
//   6. `missing_reference_fails_softly` 補強：斷言不收斂、斷言圖元整個
//      rollback 回求解前狀態。
