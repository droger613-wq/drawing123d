// sketch_diagnosis.rs — 草圖約束診斷：自由度、固定／可動圖元、衝突／多餘約束
// ============================================================
// 求解器（`sketch_constraints.rs`）是逐條投影的迭代法，只會回答「解得開／解不開」，
// 不知道還差幾個自由度、哪條約束跟誰打架。這裡在它旁邊加一個獨立的診斷：
// 不改求解器、不改圖元，只讀。
//
// 做法：
//   1. 把每個 Line／Circle／Arc 的座標攤成參數向量：
//      Line = [ax, ay, bx, by]、Circle = [cx, cy, r]、Arc = [cx, cy, r, a0, a1]。
//      Ellipse／Spline 不參與求解（見 `solve`），這裡也不計自由度。
//   2. 每條啟用的約束寫成殘差函式（滿足時為 0），用中央差分取數值雅可比。
//      每條約束只碰得到它參照的 1～2 個圖元，所以每列最多 10 個非零。
//   3. 依約束在清單裡的順序逐列做稀疏高斯消去（列帶著殘差一起消，等於增廣矩陣）：
//      - 消完還有非零 → 獨立，加入基底，秩 +1。
//      - 消成 0、殘差也消成 0 → 多餘（重複但不矛盾，例如同一條線加兩次水平）。
//      - 消成 0、殘差消不掉 → 衝突（例如 120 的總長再加 62＋58 ≠ 120 的分段）。
//      衝突與多餘的列都不進基底，所以後面的判斷不會被它們帶歪。
//   4. 自由度 = 參數數 − 秩。
//
// 整體平移不算自由度（2026-12-13 Droger 確認）：
//   草圖沒有「固定在原點」的約束，整個草圖一起平移永遠解得開。這 2 個自由度
//   使用者補不掉，算進去狀態列就永遠不會是 0。做法是挑一個基準點釘住：
//   離草圖局部原點 [0,0] 最近的端點／圓心（通常就是從原點畫起的矩形角）。
//   先把基準點的 x、y 兩列放進基底，等於把平移扣掉；也因為有基準，
//   「哪些圖元已固定」才有意義：矩形尺寸補齊就固定，孔沒定位尺寸就還能動。
// 整體旋轉要算（同日確認）：畫線時會自動推斷水平／垂直，多半已經鎖住；
//   沒鎖住時狀態列就顯示還缺 1 個，使用者加一條水平或垂直即可。
//
// 成本：每列消去只碰非零項，一般草圖（數十條約束）在微秒級；200 個圖元、
// 一條鏈連到底的最壞情況見 `tests::two_hundred_entities_is_fast`。
// 拖曳時約束清單不變、自由度在一般位置也不變，呼叫端可以只在約束增刪時重算。

use crate::sketch::entity_id;
use crate::sketch_constraints::{DimAxis, EndPoint, PointRef, SketchConstraint};
use crate::{SketchEntity, Vec2};
use std::collections::HashMap;

/// 診斷結果。圖元與約束都用 id 表示，順序跟輸入一致。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SketchDiagnosis {
    /// 還缺幾個自由度（不含整體平移，見檔頭）。0 表示完全定義。
    pub dof: usize,
    /// 位置與大小都被約束定死的圖元（相對基準點）。
    pub fixed: Vec<String>,
    /// 還能動的圖元（拖得動、或大小還能變）。
    pub free: Vec<String>,
    /// 跟前面的約束矛盾、解不開的約束。
    pub conflicting: Vec<String>,
    /// 重複但不矛盾的約束（拿掉也不影響形狀）。
    pub redundant: Vec<String>,
    /// 參照遺失或參照到不支援圖元（Ellipse／Spline）的約束；`solve` 也會把它們列進 failed。
    pub invalid: Vec<String>,
    /// 每條衝突／多餘約束跟哪幾條更早的約束線性相依（介面標紅、「取代衝突的約束」用）。
    /// 順序同 `conflicting`＋`redundant` 的出現順序。
    pub depends_on: Vec<(String, Vec<String>)>,
}

impl SketchDiagnosis {
    /// 完全定義：沒有剩餘自由度，也沒有衝突或壞掉的約束。
    pub fn is_fully_defined(&self) -> bool {
        self.dof == 0 && self.conflicting.is_empty() && self.invalid.is_empty()
    }
}

/// 新加一條約束會不會過度約束：會的話回傳它跟哪些現有約束相依（id），
/// 不會（或參照壞掉）回 `None`。不論新約束的值對不對得上都算：
/// 值剛好相等是「多餘」，不等是「衝突」，兩種都會讓圖形多一條管不到的約束。
/// `candidate` 一律當驅動約束看（呼叫端要加的是驅動尺寸）。
pub fn overconstraint(
    entities: &[SketchEntity],
    constraints: &[SketchConstraint],
    candidate: &SketchConstraint,
) -> Option<Vec<String>> {
    let mut cand = candidate.clone();
    cand.set_enabled(true);
    cand.set_reference(false);
    let mut all: Vec<SketchConstraint> = constraints.to_vec();
    all.push(cand);
    let d = analyze(entities, &all);
    let id = candidate.id();
    if !d.conflicting.iter().chain(d.redundant.iter()).any(|c| c == id) {
        return None;
    }
    let deps = d.depends_on.into_iter().find(|(c, _)| c == id).map(|(_, v)| v).unwrap_or_default();
    Some(deps)
}

/// 投影法解不出來時的後備解法：阻尼 Gauss-Newton，每步取「改動最小」的解
/// （J·Jᵀ+λI）y = −r、dx = Jᵀy，所以結果會盡量貼近原本的圖形。
/// 投影法一次只動一個點，兩條尺寸搶同一個點（例如總寬＋右段都拉右端點）
/// 就會來回拉扯；這裡同時考慮全部約束，沒有這個問題。
/// 解得出來回傳新的圖元（順序、id 不變），解不出來回 `None`。只看驅動約束。
pub fn least_change_solve(entities: &[SketchEntity], constraints: &[SketchConstraint]) -> Option<Vec<SketchEntity>> {
    let mut model = Model::new(entities);
    if model.n_params == 0 {
        return None;
    }
    let driving: Vec<&SketchConstraint> = constraints.iter().filter(|c| c.is_driving()).collect();
    let tol = 1e-9 * model.scale;
    // 端點相接又相切時，切點整個過程都是那個端點。迭代途中接點會暫時分開，
    // 逐步用位置判斷會來回換寫法，殘差忽大忽小而解不開。
    let touches: Vec<Option<PointRef>> = driving.iter().map(|c| joined_touch(c, &driving)).collect();
    let eval = |m: &Model| -> Option<(Vec<SparseRow>, Vec<f64>)> {
        let mut rows = Vec::new();
        let mut res = Vec::new();
        for (c, touch) in driving.iter().zip(&touches) {
            for (row, r) in m.rows_touching(c, touch.as_ref())? {
                rows.push(row);
                res.push(r);
            }
        }
        Some((rows, res))
    };
    let norm = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>().sqrt();
    let (mut rows, mut res) = eval(&model)?;
    for _ in 0..60 {
        if res.iter().all(|v| v.abs() < tol) {
            let mut out = entities.to_vec();
            model.write_back(&mut out);
            return Some(out);
        }
        let m = rows.len();
        // A = J·Jᵀ（稀疏列兩兩內積）＋ λI。
        let mut a = vec![0.0; m * m];
        for i in 0..m {
            for j in i..m {
                let mut v = 0.0;
                for &(k, x) in &rows[i].0 {
                    v += x * rows[j].get(k);
                }
                a[i * m + j] = v;
                a[j * m + i] = v;
            }
        }
        let lambda = 1e-9 * (1.0 + (0..m).map(|i| a[i * m + i]).fold(0.0, f64::max));
        for i in 0..m {
            a[i * m + i] += lambda;
        }
        let mut b: Vec<f64> = res.iter().map(|v| -v).collect();
        let y = dense_solve(&mut a, &mut b, m)?;
        let mut dx = vec![0.0; model.n_params];
        for (i, row) in rows.iter().enumerate() {
            for &(k, v) in &row.0 {
                dx[k] += v * y[i];
            }
        }
        // 回溯線搜尋：殘差有變小才接受。
        let base = model.x.clone();
        let n0 = norm(&res);
        let mut step = 1.0;
        let mut accepted = false;
        for _ in 0..12 {
            model.x = base.iter().zip(&dx).map(|(x, d)| x + step * d).collect();
            if let Some((r2, s2)) = eval(&model) {
                if s2.iter().all(|v| v.is_finite()) && norm(&s2) < n0 {
                    rows = r2;
                    res = s2;
                    accepted = true;
                    break;
                }
            }
            step *= 0.5;
        }
        if !accepted {
            return None;
        }
    }
    None
}

/// 相切的兩個圖元若另有重合約束把端點接在一起，回傳那個端點。
fn joined_touch(c: &SketchConstraint, all: &[&SketchConstraint]) -> Option<PointRef> {
    let SketchConstraint::Tangent { a, b, .. } = c else { return None };
    all.iter().find_map(|o| match o {
        SketchConstraint::Coincident { a: p, b: q, .. }
            if p.point != EndPoint::Center
                && q.point != EndPoint::Center
                && ((&p.entity == a && &q.entity == b) || (&p.entity == b && &q.entity == a)) =>
        {
            Some(p.clone())
        }
        _ => None,
    })
}

/// 部分主元高斯消去解稠密方程組 `a·y = b`（`a` 是 m×m 列主序）。奇異回 `None`。
fn dense_solve(a: &mut [f64], b: &mut [f64], m: usize) -> Option<Vec<f64>> {
    for col in 0..m {
        let piv = (col..m).max_by(|&i, &j| a[i * m + col].abs().total_cmp(&a[j * m + col].abs()))?;
        if a[piv * m + col].abs() < 1e-300 {
            return None;
        }
        if piv != col {
            for k in 0..m {
                a.swap(piv * m + k, col * m + k);
            }
            b.swap(piv, col);
        }
        let d = a[col * m + col];
        for i in col + 1..m {
            let f = a[i * m + col] / d;
            if f != 0.0 {
                for k in col..m {
                    a[i * m + k] -= f * a[col * m + k];
                }
                b[i] -= f * b[col];
            }
        }
    }
    let mut y = vec![0.0; m];
    for i in (0..m).rev() {
        let mut v = b[i];
        for k in i + 1..m {
            v -= a[i * m + k] * y[k];
        }
        y[i] = v / a[i * m + i];
    }
    y.iter().all(|v| v.is_finite()).then_some(y)
}

/// 分析草圖目前的約束狀態。只讀，不改圖元。停用的約束與參考尺寸不計。
pub fn analyze(entities: &[SketchEntity], constraints: &[SketchConstraint]) -> SketchDiagnosis {
    let model = Model::new(entities);
    let mut diag = SketchDiagnosis::default();
    if model.n_params == 0 {
        // 沒有可求解的圖元：沒有自由度可談；約束若參照到東西就是壞掉的。
        for c in constraints.iter().filter(|c| c.is_driving()) {
            diag.invalid.push(c.id().to_string());
        }
        return diag;
    }

    let mut basis = Basis::new(constraints.len());
    let scale = model.scale;

    // 基準點：先放進基底，把整體平移扣掉（見檔頭）。
    if let Some(anchor) = model.anchor() {
        for axis in 0..2 {
            let ents = [anchor.0.clone()];
            let row = model.jacobian_row(&ents, |m, x| m.point(&anchor.1, x).map(|v| vec![v[axis]]), 0);
            if let Some(row) = row {
                basis.insert(row, 0.0, scale, ANCHOR);
            }
        }
    }

    for (ci, c) in constraints.iter().enumerate().filter(|(_, c)| c.is_driving()) {
        let Some(rows) = model.constraint_rows(c) else {
            diag.invalid.push(c.id().to_string());
            continue;
        };
        let mut dependent_any = false;
        let mut inconsistent = false;
        let mut deps: Vec<usize> = Vec::new();
        for (row, res) in rows {
            let (ins, used) = basis.insert(row, res, scale, ci);
            match ins {
                Insert::Independent => continue,
                Insert::Redundant => dependent_any = true,
                Insert::Conflict => {
                    dependent_any = true;
                    inconsistent = true;
                }
            }
            for u in used.iter() {
                if u != ci && !deps.contains(&u) {
                    deps.push(u);
                }
            }
        }
        if inconsistent {
            diag.conflicting.push(c.id().to_string());
        } else if dependent_any {
            diag.redundant.push(c.id().to_string());
        }
        if dependent_any {
            deps.sort_unstable();
            diag.depends_on.push((c.id().to_string(), deps.iter().map(|&k| constraints[k].id().to_string()).collect()));
        }
    }

    // 秩 = 基底列數，扣掉基準點的 2 列就是約束的秩；自由度 = 參數 − 秩。
    diag.dof = model.n_params.saturating_sub(basis.rows.len());

    // 固定判斷：某參數的單位向量落在基底的列空間裡，代表這個參數被定死。
    for (id, off, len) in &model.layout {
        let all_fixed = (0..*len).all(|k| basis.contains_unit(off + k));
        if all_fixed {
            diag.fixed.push(id.clone());
        } else {
            diag.free.push(id.clone());
        }
    }
    diag
}

// ---------------------------------------------------------------------------
// 參數模型
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Line,
    Circle,
    Arc,
}

struct Model {
    /// 全部參數攤平。
    x: Vec<f64>,
    n_params: usize,
    /// 圖元 id → (kind, 參數起點)。
    index: HashMap<String, (Kind, usize)>,
    /// 依輸入順序：(id, 參數起點, 參數數)。
    layout: Vec<(String, usize, usize)>,
    /// 草圖尺度（mm），用來訂差分步長與容差。
    scale: f64,
}

impl Model {
    fn new(entities: &[SketchEntity]) -> Self {
        let mut x = Vec::new();
        let mut index = HashMap::new();
        let mut layout = Vec::new();
        let mut extent: f64 = 0.0;
        for e in entities {
            let off = x.len();
            let kind = match e {
                SketchEntity::Line { a, b, .. } => {
                    x.extend_from_slice(&[a[0], a[1], b[0], b[1]]);
                    extent = extent.max(a[0].abs()).max(a[1].abs()).max(b[0].abs()).max(b[1].abs());
                    Kind::Line
                }
                SketchEntity::Circle { c, r, .. } => {
                    x.extend_from_slice(&[c[0], c[1], *r]);
                    extent = extent.max(c[0].abs() + r.abs()).max(c[1].abs() + r.abs());
                    Kind::Circle
                }
                SketchEntity::Arc { c, r, a0, a1, .. } => {
                    x.extend_from_slice(&[c[0], c[1], *r, *a0, *a1]);
                    extent = extent.max(c[0].abs() + r.abs()).max(c[1].abs() + r.abs());
                    Kind::Arc
                }
                SketchEntity::Ellipse { .. } | SketchEntity::Spline { .. } => continue,
            };
            let id = entity_id(e).to_string();
            index.insert(id.clone(), (kind, off));
            layout.push((id, off, x.len() - off));
        }
        let n_params = x.len();
        let scale = if extent.is_finite() { extent.max(1.0) } else { 1.0 };
        Self { x, n_params, index, layout, scale }
    }

    /// 把 `x` 寫回圖元座標（Ellipse／Spline 不在模型裡，原樣保留）。
    fn write_back(&self, ents: &mut [SketchEntity]) {
        let x = &self.x;
        for e in ents.iter_mut() {
            let Some((_, o)) = self.ent(entity_id(e)) else { continue };
            match e {
                SketchEntity::Line { a, b, .. } => {
                    *a = [x[o], x[o + 1]];
                    *b = [x[o + 2], x[o + 3]];
                }
                SketchEntity::Circle { c, r, .. } => {
                    *c = [x[o], x[o + 1]];
                    *r = x[o + 2];
                }
                SketchEntity::Arc { c, r, a0, a1, .. } => {
                    *c = [x[o], x[o + 1]];
                    *r = x[o + 2];
                    *a0 = x[o + 3];
                    *a1 = x[o + 4];
                }
                _ => {}
            }
        }
    }

    fn ent(&self, id: &str) -> Option<(Kind, usize)> {
        self.index.get(id).copied()
    }

    /// 某圖元某點的座標（用目前的 `x`）。
    fn point(&self, r: &PointRef, x: &[f64]) -> Option<Vec2> {
        let (kind, o) = self.ent(&r.entity)?;
        match (kind, r.point) {
            (Kind::Line, EndPoint::Start) => Some([x[o], x[o + 1]]),
            (Kind::Line, EndPoint::End) => Some([x[o + 2], x[o + 3]]),
            (Kind::Circle | Kind::Arc, EndPoint::Center) => Some([x[o], x[o + 1]]),
            (Kind::Arc, EndPoint::Start) => Some(polar([x[o], x[o + 1]], x[o + 2], x[o + 3])),
            (Kind::Arc, EndPoint::End) => Some(polar([x[o], x[o + 1]], x[o + 2], x[o + 4])),
            _ => None,
        }
    }

    fn line(&self, id: &str, x: &[f64]) -> Option<(Vec2, Vec2)> {
        match self.ent(id)? {
            (Kind::Line, o) => Some(([x[o], x[o + 1]], [x[o + 2], x[o + 3]])),
            _ => None,
        }
    }

    fn circle(&self, id: &str, x: &[f64]) -> Option<(Vec2, f64)> {
        match self.ent(id)? {
            (Kind::Circle | Kind::Arc, o) => Some(([x[o], x[o + 1]], x[o + 2])),
            _ => None,
        }
    }

    /// 基準點：離局部原點最近的端點／圓心。回傳 (擁有它的圖元, 點參照)。
    fn anchor(&self) -> Option<(String, PointRef)> {
        let mut best: Option<(f64, String, PointRef)> = None;
        for (id, _, _) in &self.layout {
            let (kind, _) = self.ent(id)?;
            let pts: &[EndPoint] = match kind {
                Kind::Line => &[EndPoint::Start, EndPoint::End],
                Kind::Circle => &[EndPoint::Center],
                Kind::Arc => &[EndPoint::Center, EndPoint::Start, EndPoint::End],
            };
            for &p in pts {
                let r = PointRef { entity: id.clone(), point: p };
                let Some(v) = self.point(&r, &self.x) else { continue };
                let d = v[0].hypot(v[1]);
                if best.as_ref().map_or(true, |(bd, _, _)| d < *bd) {
                    best = Some((d, id.clone(), r));
                }
            }
        }
        best.map(|(_, id, r)| (id, r))
    }

    /// 一條約束的列：每個殘差分量一列（稀疏，(參數索引, 偏導)），附目前殘差值。
    /// 參照遺失或型別不合時回 `None`。
    fn constraint_rows(&self, c: &SketchConstraint) -> Option<Vec<(SparseRow, f64)>> {
        self.rows_touching(c, None)
    }

    /// 同 `constraint_rows`；`touch` 有給時，相切固定以這個端點為切點。
    fn rows_touching(&self, c: &SketchConstraint, touch: Option<&PointRef>) -> Option<Vec<(SparseRow, f64)>> {
        use SketchConstraint as C;
        let ents: Vec<String> = match c {
            C::Coincident { a, b, .. } | C::Distance { a, b, .. } => vec![a.entity.clone(), b.entity.clone()],
            C::Horizontal { line, .. } | C::Vertical { line, .. } => vec![line.clone()],
            C::Parallel { a, b, .. }
            | C::Perpendicular { a, b, .. }
            | C::Tangent { a, b, .. }
            | C::Equal { a, b, .. }
            | C::Angle { a, b, .. } => vec![a.clone(), b.clone()],
            C::PointOnLine { point, line, .. } => vec![point.entity.clone(), line.clone()],
            C::Radius { circle, .. } => vec![circle.clone()],
        };
        // 角度、相切的分支（銳角／鈍角、線的哪一側）在目前狀態決定一次，差分時固定。
        let mut branch = self.branch(c)?;
        if let Some(t) = touch {
            branch.touch = Some(t.clone());
        }
        let res0 = self.residual(c, &self.x, &branch)?;
        if res0.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let mut rows = Vec::with_capacity(res0.len());
        for k in 0..res0.len() {
            let row = self.jacobian_row(&ents, |m, x| m.residual(c, x, &branch), k)?;
            rows.push((row, res0[k]));
        }
        Some(rows)
    }

    /// 中央差分取第 `k` 個殘差分量對 `ents` 參數的偏導。
    fn jacobian_row<F>(&self, ents: &[impl AsRef<str>], f: F, k: usize) -> Option<SparseRow>
    where
        F: Fn(&Self, &[f64]) -> Option<Vec<f64>>,
    {
        let h = 1e-6 * self.scale;
        let mut cols: Vec<usize> = Vec::new();
        for id in ents {
            let (kind, o) = self.ent(id.as_ref())?;
            let n = match kind {
                Kind::Line => 4,
                Kind::Circle => 3,
                Kind::Arc => 5,
            };
            for j in o..o + n {
                if !cols.contains(&j) {
                    cols.push(j);
                }
            }
        }
        let mut x = self.x.clone();
        let mut row = SparseRow::default();
        for j in cols {
            let orig = x[j];
            x[j] = orig + h;
            let fp = f(self, &x)?[k];
            x[j] = orig - h;
            let fm = f(self, &x)?[k];
            x[j] = orig;
            let d = (fp - fm) / (2.0 * h);
            if !d.is_finite() {
                return None;
            }
            if d != 0.0 {
                row.push(j, d);
            }
        }
        Some(row)
    }

    /// 在目前狀態決定一次的分支（差分時固定）：
    /// - Angle：目前是逆時針還是順時針那一側。
    /// - Tangent：圓心在線的哪一側；若切點正好是某個端點（線端點或弧端點），
    ///   改用「半徑垂直於切線」的寫法，見 `Branch::touch`。
    fn branch(&self, c: &SketchConstraint) -> Option<Branch> {
        use SketchConstraint as C;
        let mut br = Branch { sign: 1.0, touch: None };
        match c {
            C::Angle { a, b, .. } => {
                let (p1, q1) = self.line(a, &self.x)?;
                let (p2, q2) = self.line(b, &self.x)?;
                if signed_angle(sub(q1, p1), sub(q2, p2)) < 0.0 {
                    br.sign = -1.0;
                }
            }
            C::Distance { a, b, axis, .. } if !axis.is_aligned() => {
                let k = if *axis == DimAxis::Horizontal { 0 } else { 1 };
                let (pa, pb) = (self.point(a, &self.x)?, self.point(b, &self.x)?);
                if pb[k] - pa[k] < 0.0 {
                    br.sign = -1.0;
                }
            }
            C::Tangent { a, b, .. } => {
                let tol = res_tol(self.scale);
                if let Some(((p, q), (cc, r))) = self.line_circle(a, b, &self.x) {
                    if cross(sub(q, p), sub(cc, p)) < 0.0 {
                        br.sign = -1.0;
                    }
                    let d = sub(q, p);
                    let l = len(d);
                    let on_line = |t: Vec2| l > 1e-12 && (cross(d, sub(t, p)) / l).abs() <= tol;
                    let on_circle = |t: Vec2| (len(sub(t, cc)) - r).abs() <= tol;
                    br.touch = self
                        .end_refs(a)
                        .into_iter()
                        .chain(self.end_refs(b))
                        .find(|t| self.point(t, &self.x).is_some_and(|v| on_line(v) && on_circle(v)));
                } else {
                    let (c1, r1) = self.circle(a, &self.x)?;
                    let (c2, r2) = self.circle(b, &self.x)?;
                    let on = |t: Vec2| (len(sub(t, c1)) - r1).abs() <= tol && (len(sub(t, c2)) - r2).abs() <= tol;
                    br.touch = self
                        .end_refs(a)
                        .into_iter()
                        .chain(self.end_refs(b))
                        .find(|t| self.point(t, &self.x).is_some_and(on));
                }
            }
            _ => {}
        }
        Some(br)
    }

    /// 線的兩端點、弧的兩端點；圓沒有端點。
    fn end_refs(&self, id: &str) -> Vec<PointRef> {
        match self.ent(id) {
            Some((Kind::Line | Kind::Arc, _)) => vec![
                PointRef { entity: id.to_string(), point: EndPoint::Start },
                PointRef { entity: id.to_string(), point: EndPoint::End },
            ],
            _ => vec![],
        }
    }

    fn line_circle(&self, a: &str, b: &str, x: &[f64]) -> Option<((Vec2, Vec2), (Vec2, f64))> {
        match (self.line(a, x), self.circle(b, x)) {
            (Some(l), Some(c)) => Some((l, c)),
            _ => match (self.line(b, x), self.circle(a, x)) {
                (Some(l), Some(c)) => Some((l, c)),
                _ => None,
            },
        }
    }

    /// 約束殘差（滿足時全為 0）。長度類單位是 mm，角度類單位是弧度。
    fn residual(&self, c: &SketchConstraint, x: &[f64], branch: &Branch) -> Option<Vec<f64>> {
        use SketchConstraint as C;
        Some(match c {
            C::Coincident { a, b, .. } => {
                let (pa, pb) = (self.point(a, x)?, self.point(b, x)?);
                vec![pa[0] - pb[0], pa[1] - pb[1]]
            }
            C::Horizontal { line, .. } => {
                let (a, b) = self.line(line, x)?;
                vec![b[1] - a[1]]
            }
            C::Vertical { line, .. } => {
                let (a, b) = self.line(line, x)?;
                vec![b[0] - a[0]]
            }
            C::Parallel { a, b, .. } => {
                let (d1, d2) = self.two_dirs(a, b, x)?;
                vec![cross(d1, d2) / (len(d1) * len(d2))]
            }
            C::Perpendicular { a, b, .. } => {
                let (d1, d2) = self.two_dirs(a, b, x)?;
                vec![dot(d1, d2) / (len(d1) * len(d2))]
            }
            C::Angle { a, b, value, .. } => {
                if !(0.0..=std::f64::consts::PI).contains(value) {
                    return None;
                }
                let (d1, d2) = self.two_dirs(a, b, x)?;
                // 0 或 180 度就是平行：用 sin 形式，避免 |θ| 在 0 附近不可微。
                if *value < 1e-9 || std::f64::consts::PI - *value < 1e-9 {
                    vec![cross(d1, d2) / (len(d1) * len(d2))]
                } else {
                    vec![branch.sign * signed_angle(d1, d2) - value]
                }
            }
            // 切點落在端點上時（線接弧、弧接弧最常見），「圓心到線距離 − r」在重合約束
            // 下是極值、一階導數為 0，秩會算少；改寫成「切點處半徑垂直於切線」
            // （線接圓）或「切點與兩圓心共線」（弧接弧），一階就看得出來。
            C::Tangent { a, b, .. } => {
                let touch = match &branch.touch {
                    Some(t) => Some(self.point(t, x)?),
                    None => None,
                };
                if let Some(((p, q), (cc, r))) = self.line_circle(a, b, x) {
                    let d = sub(q, p);
                    let l = len(d);
                    if l < 1e-12 {
                        return None;
                    }
                    match touch {
                        Some(t) => vec![dot(d, sub(t, cc)) / l],
                        None => vec![branch.sign * cross(d, sub(cc, p)) / l - r],
                    }
                } else {
                    let (c1, r1) = self.circle(a, x)?;
                    let (c2, r2) = self.circle(b, x)?;
                    let cd = sub(c2, c1);
                    match touch {
                        Some(t) if len(cd) > 1e-12 => vec![cross(cd, sub(t, c1)) / len(cd)],
                        _ => vec![len(cd) - (r1 + r2)],
                    }
                }
            }
            C::Equal { a, b, .. } => match (self.line(a, x), self.line(b, x)) {
                (Some((p1, q1)), Some((p2, q2))) => vec![len(sub(q1, p1)) - len(sub(q2, p2))],
                _ => {
                    let (_, r1) = self.circle(a, x)?;
                    let (_, r2) = self.circle(b, x)?;
                    vec![r1 - r2]
                }
            },
            C::PointOnLine { point, line, .. } => {
                let p = self.point(point, x)?;
                let (a, b) = self.line(line, x)?;
                let d = sub(b, a);
                let l = len(d);
                if l < 1e-12 {
                    return None;
                }
                vec![cross(d, sub(p, a)) / l]
            }
            C::Distance { a, b, value, axis, .. } => {
                if *value <= 0.0 {
                    return None;
                }
                let (pa, pb) = (self.point(a, x)?, self.point(b, x)?);
                match axis {
                    DimAxis::Aligned => vec![len(sub(pb, pa)) - value],
                    // 水平／垂直距：|Δ| 在 0 附近不可微，用目前的正負號（`branch`）攤平成線性。
                    DimAxis::Horizontal => vec![branch.sign * (pb[0] - pa[0]) - value],
                    DimAxis::Vertical => vec![branch.sign * (pb[1] - pa[1]) - value],
                }
            }
            C::Radius { circle, value, .. } => {
                if *value <= 0.0 {
                    return None;
                }
                let (_, r) = self.circle(circle, x)?;
                vec![r - value]
            }
        })
    }

    fn two_dirs(&self, a: &str, b: &str, x: &[f64]) -> Option<(Vec2, Vec2)> {
        let (p1, q1) = self.line(a, x)?;
        let (p2, q2) = self.line(b, x)?;
        let (d1, d2) = (sub(q1, p1), sub(q2, p2));
        if len(d1) < 1e-12 || len(d2) < 1e-12 {
            return None; // 零長線沒有方向，跟求解器一樣當成壞掉
        }
        Some((d1, d2))
    }
}

/// 約束在目前狀態的分支，見 `Model::branch`。
struct Branch {
    sign: f64,
    touch: Option<PointRef>,
}

// ---------------------------------------------------------------------------
// 稀疏列與逐列消去
// ---------------------------------------------------------------------------

/// 稀疏列：(參數索引, 值)，索引不重複、不排序。
#[derive(Clone, Debug, Default)]
struct SparseRow(Vec<(usize, f64)>);

impl SparseRow {
    fn push(&mut self, j: usize, v: f64) {
        self.0.push((j, v));
    }
    fn get(&self, j: usize) -> f64 {
        self.0.iter().find(|(k, _)| *k == j).map_or(0.0, |(_, v)| *v)
    }
    fn max_abs(&self) -> f64 {
        self.0.iter().fold(0.0, |m, (_, v)| m.max(v.abs()))
    }
    /// self -= f * other
    fn axpy(&mut self, f: f64, other: &SparseRow) {
        for &(j, v) in &other.0 {
            match self.0.iter_mut().find(|(k, _)| *k == j) {
                Some((_, s)) => *s -= f * v,
                None => self.0.push((j, -f * v)),
            }
        }
    }
    fn prune(&mut self, tol: f64) {
        self.0.retain(|(_, v)| v.abs() > tol);
    }
}

enum Insert {
    Independent,
    Redundant,
    Conflict,
}

/// 列梯形基底：每列有自己的主元欄，且在它之前加入的列的主元欄上為 0。
/// 每列另記它是由哪些約束（索引）組合出來的，用來回答「跟誰相依」。
struct Basis {
    rows: Vec<(usize, SparseRow, f64, Bits)>,
    nbits: usize,
}

/// 基準點列的來源標記（不是任何一條約束，不記進來源集合）。
const ANCHOR: usize = usize::MAX;

/// 約束索引的位元集合（來源追蹤用；聯集只是逐字 OR，200 條線也很快）。
#[derive(Clone)]
struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Self {
        Bits(vec![0; n.div_ceil(64)])
    }
    fn set(&mut self, i: usize) {
        if i != ANCHOR {
            self.0[i / 64] |= 1 << (i % 64);
        }
    }
    fn union(&mut self, o: &Bits) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            *a |= b;
        }
    }
    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(w, &v)| (0..64).filter(move |b| v >> b & 1 == 1).map(move |b| w * 64 + b))
    }
}

/// 消去後最大項小於原始最大項的這個倍數，就當作 0（數值差分誤差約 1e-10）。
const REL_TOL: f64 = 1e-8;

impl Basis {
    fn new(n_constraints: usize) -> Self {
        Basis { rows: Vec::new(), nbits: n_constraints }
    }

    /// 依加入順序把 `row` 對基底消去；回傳消到最後的列、殘差，
    /// 以及消去時用到的基底列的來源約束（聯集）。
    fn reduce(&self, mut row: SparseRow, mut res: f64) -> (SparseRow, f64, Bits) {
        let tiny = row.max_abs() * REL_TOL;
        let mut used = Bits::new(self.nbits);
        for (p, b, bres, src) in &self.rows {
            let v = row.get(*p);
            if v != 0.0 {
                let f = v / b.get(*p);
                row.axpy(f, b);
                res -= f * bres;
                if v.abs() > tiny {
                    used.union(src);
                }
            }
        }
        (row, res, used)
    }

    /// `source` 是這列來自哪條約束（索引，基準點用 `ANCHOR`）。
    /// 回傳判定，與消去時用到的來源（相依時就是它跟誰相依）。
    fn insert(&mut self, row: SparseRow, res: f64, scale: f64, source: usize) -> (Insert, Bits) {
        let orig = row.max_abs();
        if orig == 0.0 {
            // 偏導全為 0：這條約束在目前狀態對任何參數都沒影響。
            let ins = if res.abs() <= res_tol(scale) { Insert::Redundant } else { Insert::Conflict };
            return (ins, Bits::new(self.nbits));
        }
        let (mut r, rres, mut used) = self.reduce(row, res);
        r.prune(orig * REL_TOL);
        if r.0.is_empty() {
            let ins = if rres.abs() <= res_tol(scale) { Insert::Redundant } else { Insert::Conflict };
            return (ins, used);
        }
        let (p, _) = r.0.iter().copied().fold((0, 0.0_f64), |best, (j, v)| if v.abs() > best.1.abs() { (j, v) } else { best });
        used.set(source);
        self.rows.push((p, r, rres, used.clone()));
        (Insert::Independent, used)
    }

    /// 單位向量 e_j 是否落在基底的列空間裡（第 j 個參數被定死）。
    fn contains_unit(&self, j: usize) -> bool {
        let mut row = SparseRow::default();
        row.push(j, 1.0);
        let (mut r, _, _) = self.reduce(row, 0.0);
        r.prune(REL_TOL);
        r.0.is_empty()
    }
}

/// 殘差容差：比求解器的 1e-6 寬一點，消去會把幾條約束的殘差疊在一起。
fn res_tol(scale: f64) -> f64 {
    1e-5 * scale.max(1.0)
}

// --- 2D 小工具 ---

fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn len(a: Vec2) -> f64 {
    a[0].hypot(a[1])
}
fn polar(c: Vec2, r: f64, t: f64) -> Vec2 {
    [c[0] + r * t.cos(), c[1] + r * t.sin()]
}
/// 從 a 轉到 b 的有號角（-PI..PI）。
fn signed_angle(a: Vec2, b: Vec2) -> f64 {
    cross(a, b).atan2(dot(a, b))
}

// ---------------------------------------------------------------------------
// 測試
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, a: Vec2, b: Vec2) -> SketchEntity {
        SketchEntity::Line { id: id.into(), a, b }
    }
    fn circle(id: &str, c: Vec2, r: f64) -> SketchEntity {
        SketchEntity::Circle { id: id.into(), c, r }
    }
    fn pt(e: &str, p: EndPoint) -> PointRef {
        PointRef { entity: e.into(), point: p }
    }
    fn coin(id: &str, a: PointRef, b: PointRef) -> SketchConstraint {
        SketchConstraint::Coincident { id: id.into(), a, b, enabled: true }
    }
    fn horiz(id: &str, l: &str) -> SketchConstraint {
        SketchConstraint::Horizontal { id: id.into(), line: l.into(), enabled: true }
    }
    fn vert(id: &str, l: &str) -> SketchConstraint {
        SketchConstraint::Vertical { id: id.into(), line: l.into(), enabled: true }
    }
    fn dist(id: &str, a: PointRef, b: PointRef, v: f64) -> SketchConstraint {
        SketchConstraint::Distance { id: id.into(), a, b, value: v, enabled: true, reference: false, axis: DimAxis::Aligned }
    }
    fn radius(id: &str, c: &str, v: f64) -> SketchConstraint {
        SketchConstraint::Radius { id: id.into(), circle: c.into(), value: v, enabled: true, reference: false }
    }
    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// 120×100 矩形，從原點畫起：4 重合＋2 水平＋2 垂直（矩形工具自動產生的那組）。
    fn rect() -> (Vec<SketchEntity>, Vec<SketchConstraint>) {
        let ents = vec![
            line("e_1", [0.0, 0.0], [120.0, 0.0]),
            line("e_2", [120.0, 0.0], [120.0, 100.0]),
            line("e_3", [120.0, 100.0], [0.0, 100.0]),
            line("e_4", [0.0, 100.0], [0.0, 0.0]),
        ];
        let cons = vec![
            coin("c_1", pt("e_1", EndPoint::End), pt("e_2", EndPoint::Start)),
            coin("c_2", pt("e_2", EndPoint::End), pt("e_3", EndPoint::Start)),
            coin("c_3", pt("e_3", EndPoint::End), pt("e_4", EndPoint::Start)),
            coin("c_4", pt("e_4", EndPoint::End), pt("e_1", EndPoint::Start)),
            horiz("c_5", "e_1"),
            horiz("c_6", "e_3"),
            vert("c_7", "e_2"),
            vert("c_8", "e_4"),
        ];
        (ents, cons)
    }

    fn rect_dims() -> Vec<SketchConstraint> {
        vec![
            dist("d_w", pt("e_1", EndPoint::Start), pt("e_1", EndPoint::End), 120.0),
            dist("d_h", pt("e_2", EndPoint::Start), pt("e_2", EndPoint::End), 100.0),
        ]
    }

    #[test]
    fn empty_sketch() {
        let d = analyze(&[], &[]);
        assert_eq!(d.dof, 0);
        assert!(d.fixed.is_empty() && d.free.is_empty());
    }

    #[test]
    fn lone_line_and_circle() {
        // 一條線 4 參數 − 平移 2 = 2（長度、角度）；一個圓 3 − 2 = 1（半徑）。
        assert_eq!(analyze(&[line("e_1", [0.0, 0.0], [10.0, 0.0])], &[]).dof, 2);
        let c = [circle("e_1", [0.0, 0.0], 5.0)];
        assert_eq!(analyze(&c, &[]).dof, 1);
        let d = analyze(&c, &[radius("c_1", "e_1", 5.0)]);
        assert_eq!(d.dof, 0);
        assert!(d.is_fully_defined());
        assert_eq!(d.fixed, ids(&["e_1"]));
    }

    fn axis_dist(id: &str, a: PointRef, b: PointRef, v: f64, axis: DimAxis) -> SketchConstraint {
        SketchConstraint::Distance { id: id.into(), a, b, value: v, enabled: true, reference: false, axis }
    }

    #[test]
    fn reference_dimensions_do_not_drive() {
        let (ents, mut cons) = rect();
        cons.extend(rect_dims());
        // 第三個寬度尺寸當參考尺寸：不算衝突也不算多餘。
        let mut r = dist("d_ref", pt("e_3", EndPoint::Start), pt("e_3", EndPoint::End), 58.0);
        r.set_reference(true);
        cons.push(r);
        let d = analyze(&ents, &cons);
        assert_eq!(d.dof, 0);
        assert!(d.conflicting.is_empty() && d.redundant.is_empty(), "{d:?}");
    }

    #[test]
    fn overconstraint_names_its_partners() {
        // 設計稿 02：總寬 120 和左段 62 已經決定右段，再加右段 58 → 跟這兩條相依。
        let ents = vec![
            line("e_1", [0.0, 0.0], [62.0, 0.0]),
            line("e_2", [62.0, 0.0], [120.0, 0.0]),
        ];
        let mut cons = vec![
            coin("c_1", pt("e_1", EndPoint::End), pt("e_2", EndPoint::Start)),
            horiz("c_2", "e_1"),
            horiz("c_3", "e_2"),
            dist("d_total", pt("e_1", EndPoint::Start), pt("e_2", EndPoint::End), 120.0),
            dist("d_left", pt("e_1", EndPoint::Start), pt("e_1", EndPoint::End), 62.0),
        ];
        assert_eq!(analyze(&ents, &cons).dof, 0);
        let cand = dist("d_new", pt("e_2", EndPoint::Start), pt("e_2", EndPoint::End), 85.0);
        let partners = overconstraint(&ents, &cons, &cand).expect("會過度約束");
        assert!(partners.contains(&"d_total".to_string()) && partners.contains(&"d_left".to_string()), "{partners:?}");
        // 停用左段 62 之後就能加。
        cons[4].set_enabled(false);
        assert!(overconstraint(&ents, &cons, &cand).is_none());
    }

    #[test]
    fn overconstraint_ignores_free_candidate() {
        let (ents, cons) = rect();
        let cand = rect_dims()[0].clone();
        assert!(overconstraint(&ents, &cons, &cand).is_none());
    }

    #[test]
    fn horizontal_and_vertical_distances() {
        // 孔位用水平距 32、垂直距 50 定位（對左下角）。
        let (mut ents, mut cons) = rect();
        cons.extend(rect_dims());
        ents.push(circle("e_5", [30.0, 47.0], 8.0));
        cons.push(radius("r_1", "e_5", 8.0));
        let corner = pt("e_1", EndPoint::Start);
        let center = pt("e_5", EndPoint::Center);
        cons.push(axis_dist("h_1", corner.clone(), center.clone(), 32.0, DimAxis::Horizontal));
        cons.push(axis_dist("v_1", corner, center, 50.0, DimAxis::Vertical));
        let d = analyze(&ents, &cons);
        assert_eq!(d.dof, 0, "{d:?}");
        assert!(d.conflicting.is_empty() && d.redundant.is_empty(), "{d:?}");
        let mut ents = ents;
        let r = crate::sketch_constraints::solve(&mut ents, &cons);
        assert!(r.converged, "{r:?}");
        let SketchEntity::Circle { c, .. } = &ents[4] else { panic!() };
        assert!((c[0] - 32.0).abs() < 1e-6 && (c[1] - 50.0).abs() < 1e-6, "{c:?}");
    }

    #[test]
    fn rectangle_needs_two_dimensions() {
        let (ents, mut cons) = rect();
        let d = analyze(&ents, &cons);
        assert_eq!(d.dof, 2, "{d:?}"); // 寬、高
        assert!(d.conflicting.is_empty() && d.redundant.is_empty());
        // 基準角 (0,0) 的兩條邊還能伸縮，所以全部算可動。
        assert_eq!(d.free.len(), 4);

        cons.push(rect_dims()[0].clone());
        assert_eq!(analyze(&ents, &cons).dof, 1);
        cons.push(rect_dims()[1].clone());
        let d = analyze(&ents, &cons);
        assert_eq!(d.dof, 0, "{d:?}");
        assert!(d.is_fully_defined());
        assert_eq!(d.fixed.len(), 4);
    }

    #[test]
    fn rotation_counts_without_horizontal_or_vertical() {
        // 只有重合、垂直相交與尺寸、沒有水平／垂直：整個矩形還能繞基準角轉 → 缺 1。
        let (ents, cons) = rect();
        let mut cons: Vec<_> = cons.into_iter().filter(|c| matches!(c, SketchConstraint::Coincident { .. })).collect();
        for (i, (a, b)) in [("e_1", "e_2"), ("e_2", "e_3"), ("e_3", "e_4")].iter().enumerate() {
            cons.push(SketchConstraint::Perpendicular { id: format!("p_{i}"), a: (*a).into(), b: (*b).into(), enabled: true });
        }
        cons.extend(rect_dims());
        let d = analyze(&ents, &cons);
        assert_eq!(d.dof, 1, "{d:?}");
    }

    #[test]
    fn plate_with_located_hole() {
        // 設計稿 04：120×100 板，Ø16 孔距左 32、距下 50（這裡用圓心到兩條邊端點的水平／垂直距離表示）。
        let (mut ents, mut cons) = rect();
        cons.extend(rect_dims());
        ents.push(circle("e_5", [32.0, 50.0], 8.0));
        let d = analyze(&ents, &cons);
        assert_eq!(d.dof, 3, "{d:?}"); // 孔的 x、y、半徑
        assert_eq!(d.free, ids(&["e_5"]));
        assert_eq!(d.fixed.len(), 4);

        cons.push(radius("d_r", "e_5", 8.0));
        // 用兩條構造線把圓心定位：從原點到 (32,0) 的水平線、從 (32,0) 到圓心的垂直線。
        ents.push(line("k_1", [0.0, 0.0], [32.0, 0.0]));
        ents.push(line("k_2", [32.0, 0.0], [32.0, 50.0]));
        cons.push(coin("k_c1", pt("k_1", EndPoint::Start), pt("e_1", EndPoint::Start)));
        cons.push(horiz("k_h", "k_1"));
        cons.push(dist("k_d1", pt("k_1", EndPoint::Start), pt("k_1", EndPoint::End), 32.0));
        cons.push(coin("k_c2", pt("k_2", EndPoint::Start), pt("k_1", EndPoint::End)));
        cons.push(vert("k_v", "k_2"));
        cons.push(dist("k_d2", pt("k_2", EndPoint::Start), pt("k_2", EndPoint::End), 50.0));
        cons.push(coin("k_c3", pt("k_2", EndPoint::End), pt("e_5", EndPoint::Center)));
        let d = analyze(&ents, &cons);
        assert_eq!(d.dof, 0, "{d:?}");
        assert!(d.is_fully_defined());
        assert!(d.free.is_empty());
    }

    #[test]
    fn slot_with_tangent_arcs() {
        // 長圓槽：兩條水平線＋兩個半圓弧，端點重合、相切、等半徑、半徑與中心距尺寸。
        let r = 5.0;
        let pi = std::f64::consts::PI;
        let ents = vec![
            line("l_1", [0.0, -r], [40.0, -r]),
            SketchEntity::Arc { id: "a_1".into(), c: [40.0, 0.0], r, a0: -pi / 2.0, a1: pi / 2.0 },
            line("l_2", [40.0, r], [0.0, r]),
            SketchEntity::Arc { id: "a_2".into(), c: [0.0, 0.0], r, a0: pi / 2.0, a1: 3.0 * pi / 2.0 },
        ];
        let mut cons = vec![
            coin("c_1", pt("l_1", EndPoint::End), pt("a_1", EndPoint::Start)),
            coin("c_2", pt("a_1", EndPoint::End), pt("l_2", EndPoint::Start)),
            coin("c_3", pt("l_2", EndPoint::End), pt("a_2", EndPoint::Start)),
            coin("c_4", pt("a_2", EndPoint::End), pt("l_1", EndPoint::Start)),
            SketchConstraint::Tangent { id: "t_1".into(), a: "l_1".into(), b: "a_1".into(), enabled: true },
            SketchConstraint::Tangent { id: "t_2".into(), a: "l_2".into(), b: "a_1".into(), enabled: true },
            SketchConstraint::Tangent { id: "t_3".into(), a: "l_2".into(), b: "a_2".into(), enabled: true },
            SketchConstraint::Tangent { id: "t_4".into(), a: "l_1".into(), b: "a_2".into(), enabled: true },
            horiz("h_1", "l_1"),
            SketchConstraint::Equal { id: "q_1".into(), a: "a_1".into(), b: "a_2".into(), enabled: true },
        ];
        let before = analyze(&ents, &cons);
        assert_eq!(before.dof, 2, "{before:?}"); // 槽長、半徑
        assert!(before.conflicting.is_empty(), "{before:?}");
        cons.push(radius("d_r", "a_1", r));
        cons.push(dist("d_l", pt("a_1", EndPoint::Center), pt("a_2", EndPoint::Center), 40.0));
        let d = analyze(&ents, &cons);
        assert_eq!(d.dof, 0, "{d:?}");
        assert!(d.conflicting.is_empty(), "{d:?}");
    }

    #[test]
    fn tangent_away_from_endpoints() {
        // 線在中段切圓（切點不是任何端點）：相切照常算 1 個方程式。
        let ents = vec![line("e_1", [-10.0, 5.0], [10.0, 5.0]), circle("e_2", [0.0, 0.0], 5.0)];
        let t = SketchConstraint::Tangent { id: "t_1".into(), a: "e_1".into(), b: "e_2".into(), enabled: true };
        let d = analyze(&ents, &[t.clone()]);
        assert_eq!(d.dof, 4, "{d:?}"); // 7 參數 − 平移 2 − 相切 1
        assert!(d.redundant.is_empty() && d.conflicting.is_empty());
        let d = analyze(&ents, &[t.clone(), t.clone()]);
        assert_eq!(d.redundant.len(), 1);
    }

    #[test]
    fn conflicting_dimension_is_reported() {
        // 總長 120，再把同一條邊拆成 62＋58 的兩段量：62＋58 ≠ 120 → 第三個尺寸衝突。
        let ents = vec![line("e_1", [0.0, 0.0], [62.0, 0.0]), line("e_2", [62.0, 0.0], [120.0, 0.0])];
        let mut cons = vec![
            coin("c_1", pt("e_1", EndPoint::End), pt("e_2", EndPoint::Start)),
            horiz("h_1", "e_1"),
            horiz("h_2", "e_2"),
            dist("d_all", pt("e_1", EndPoint::Start), pt("e_2", EndPoint::End), 120.0),
            dist("d_a", pt("e_1", EndPoint::Start), pt("e_1", EndPoint::End), 62.0),
        ];
        let d = analyze(&ents, &cons);
        assert!(d.conflicting.is_empty(), "{d:?}");
        assert_eq!(d.dof, 0);
        cons.push(dist("d_b", pt("e_2", EndPoint::Start), pt("e_2", EndPoint::End), 50.0));
        let d = analyze(&ents, &cons);
        assert_eq!(d.conflicting, ids(&["d_b"]), "{d:?}");
        assert!(!d.is_fully_defined());
        // 數字剛好對得上（58）就是多餘，不是衝突。
        cons.pop();
        cons.push(dist("d_b", pt("e_2", EndPoint::Start), pt("e_2", EndPoint::End), 58.0));
        let d = analyze(&ents, &cons);
        assert!(d.conflicting.is_empty(), "{d:?}");
        assert_eq!(d.redundant, ids(&["d_b"]));
        assert!(d.is_fully_defined());
    }

    #[test]
    fn duplicate_horizontal_is_redundant() {
        let ents = [line("e_1", [0.0, 0.0], [10.0, 0.0])];
        let d = analyze(&ents, &[horiz("h_1", "e_1"), horiz("h_2", "e_1")]);
        assert_eq!(d.redundant, ids(&["h_2"]));
        assert_eq!(d.dof, 1);
    }

    #[test]
    fn disabled_constraints_do_not_count() {
        let (ents, mut cons) = rect();
        cons.extend(rect_dims());
        for c in cons.iter_mut().filter(|c| c.id().starts_with("d_")) {
            c.set_enabled(false);
        }
        assert_eq!(analyze(&ents, &cons).dof, 2);
        // 停用的衝突尺寸也不算衝突。
        let mut bad = dist("d_x", pt("e_1", EndPoint::Start), pt("e_1", EndPoint::End), 999.0);
        bad.set_enabled(false);
        cons.push(bad);
        assert!(analyze(&ents, &cons).conflicting.is_empty());
    }

    #[test]
    fn missing_reference_is_invalid() {
        let (ents, mut cons) = rect();
        cons.push(horiz("h_x", "e_gone"));
        let d = analyze(&ents, &cons);
        assert_eq!(d.invalid, ids(&["h_x"]));
        assert_eq!(d.dof, 2);
        assert!(!d.is_fully_defined());
    }

    #[test]
    fn ellipse_and_spline_are_ignored() {
        let ents = vec![
            circle("e_1", [0.0, 0.0], 5.0),
            SketchEntity::Ellipse { id: "e_2".into(), c: [20.0, 0.0], rx: 4.0, ry: 2.0, rot: 0.0 },
            SketchEntity::Spline { id: "e_3".into(), pts: vec![[0.0, 0.0], [5.0, 5.0]], closed: false },
        ];
        let d = analyze(&ents, &[radius("c_1", "e_1", 5.0)]);
        assert_eq!(d.dof, 0);
        assert_eq!(d.fixed, ids(&["e_1"]));
    }

    #[test]
    fn two_hundred_entities_is_fast() {
        // 最壞情況：200 條線首尾相連成一條鏈，全部水平／垂直交錯並標尺寸。
        let mut ents = Vec::new();
        let mut cons = Vec::new();
        let mut p = [0.0, 0.0];
        for i in 0..200 {
            let q = if i % 2 == 0 { [p[0] + 10.0, p[1]] } else { [p[0], p[1] + 10.0] };
            let id = format!("e_{i}");
            ents.push(line(&id, p, q));
            cons.push(if i % 2 == 0 { horiz(&format!("o_{i}"), &id) } else { vert(&format!("o_{i}"), &id) });
            cons.push(dist(&format!("d_{i}"), pt(&id, EndPoint::Start), pt(&id, EndPoint::End), 10.0));
            if i > 0 {
                cons.push(coin(&format!("c_{i}"), pt(&format!("e_{}", i - 1), EndPoint::End), pt(&id, EndPoint::Start)));
            }
            p = q;
        }
        let t = std::time::Instant::now();
        let d = analyze(&ents, &cons);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        eprintln!("analyze 200 lines: {ms:.2} ms");
        assert_eq!(d.dof, 0, "{d:?}");
        // debug 建置也要在可接受範圍；release 實測見 PR 說明。
        assert!(ms < 200.0, "分析 200 條線花了 {ms:.1} ms");
    }
}
