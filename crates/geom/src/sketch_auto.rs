//! 自動草圖約束：從圖形本身看出重合、水平／垂直、相切、同心、平行、等半徑與共線，
//! 加成一般約束，之後改尺寸時圖形才會跟著維持形狀。剖面重建、匯入的草圖都能用。
//!
//! 一種一種加：先去掉已經隱含或矛盾的，整批解一次，圖形移動超過容差就對半拆開重試，
//! 只留下真的符合圖形的。參考 SurfaceCraft 的 `chains::relate`（逐條嘗試、偏離就拒絕）。
//! 樣條與橢圓不參與求解，接在它們端點上的線不能移動，否則輪廓會裂開。

use crate::sketch::{
    add2, cross2, dist2, dot2, entities_bbox, entity_distance, entity_ends, entity_id, len2, mul2, norm2, polar2, sub2,
};
use crate::sketch_constraints::{scale_sketch, solve, EndPoint, PointRef, SketchConstraint};
use crate::sketch_diagnosis::{analyze, least_change_solve};
use crate::{SketchEntity, Vec2};
use std::collections::HashSet;

/// 預設容差（mm），與剖面擬合的預設相同。
pub const DEFAULT_AUTO_TOLERANCE: f64 = 0.05;
/// 圖元再多，求解會讓畫面停頓太久。
pub const MAX_AUTO_ENTITIES: usize = 150;

/// 圖形最多可以離開原位「容差 × 此倍數」。
const MOVE_FACTOR: f64 = 2.0;
/// 水平、垂直、平行、兩線垂直的角度容差（度）。
const ANGLE_DEG: f64 = 1.0;
/// 相切的角度容差（度）：擬合出的接點方向比線的方向不準。
const TANGENT_DEG: f64 = 3.0;
/// 兩半徑差在「容差 + 半徑 × 此比例」以內才試等半徑。
const EQUAL_RATIO: f64 = 0.02;
/// 接在樣條上的端點可以動多少（相對草圖大小），只容納捨入誤差。
const HELD_TOL: f64 = 1e-7;
/// 求解的總工作量上限（列數³ 的總和）。
const WORK_LIMIT: f64 = 2e9;

/// 自動約束的結果。
#[derive(Clone, Debug)]
pub struct AutoConstrained {
    /// 滿足新約束的圖元；數量、順序與編號不變。
    pub entities: Vec<SketchEntity>,
    /// 新加的約束（不含原有的）。
    pub added: Vec<SketchConstraint>,
}

/// 替草圖加上圖形看得出來的約束；`existing` 保留並一起滿足。
/// `tolerance`（mm）是端點要多近才算相接，也決定圖形最多能移動多少。
pub fn auto_constrain(
    entities: &[SketchEntity],
    existing: &[SketchConstraint],
    tolerance: f64,
) -> Result<AutoConstrained, String> {
    if !(tolerance > 0.0 && tolerance.is_finite()) {
        return Err("自動約束的容差必須大於 0".into());
    }
    let count = entities.iter().filter(|e| solvable(e)).count();
    if count == 0 {
        return Err("草圖沒有可以加約束的直線、圓弧或圓".into());
    }
    if count > MAX_AUTO_ENTITIES {
        return Err("草圖的圖元太多，無法自動約束".into());
    }
    // 換算到大小約 1、置中的座標再解：診斷的差分步長跟著座標大小走，太大時分不出多餘的約束
    let [x0, y0, x1, y1] = entities_bbox(entities).ok_or("草圖沒有可以加約束的直線、圓弧或圓")?;
    let size = (x1 - x0).max(y1 - y0).max(1e-6);
    let center = [(x0 + x1) * 0.5, (y0 + y1) * 0.5];
    let k = 1.0 / size;
    let (ents, cons) = scale_sketch(entities, existing, [k, k], mul2(center, -k))?;

    let mut b = Builder::new(ents, cons, tolerance * k);
    b.run();
    let added = b.finish();
    if added.is_empty() {
        return Err("找不到可以自動加上的約束".into());
    }
    let (mut out, _) = scale_sketch(&b.ents, &[], [size, size], center)?;
    for (o, e) in out.iter_mut().zip(entities) {
        if !solvable(e) {
            *o = e.clone();
        }
    }
    let all: Vec<_> = existing.iter().chain(&added).cloned().collect();
    if !solve(&mut out, &all).converged {
        return Err("自動約束解不開，草圖沒有改動".into());
    }
    Ok(AutoConstrained { entities: out, added })
}

fn solvable(e: &SketchEntity) -> bool {
    matches!(e, SketchEntity::Line { .. } | SketchEntity::Arc { .. } | SketchEntity::Circle { .. })
}

fn line_dir(e: &SketchEntity) -> Option<Vec2> {
    match e {
        SketchEntity::Line { a, b, .. } if dist2(*a, *b) > 1e-9 => Some(norm2(sub2(*b, *a))),
        _ => None,
    }
}

fn round(e: &SketchEntity) -> Option<(Vec2, f64)> {
    match e {
        SketchEntity::Arc { c, r, .. } | SketchEntity::Circle { c, r, .. } => Some((*c, *r)),
        _ => None,
    }
}

/// 可以參照的端點：直線與圓弧的起點、終點。
fn ends(e: &SketchEntity) -> Vec<(PointRef, Vec2)> {
    if !solvable(e) {
        return Vec::new();
    }
    let at = |point| PointRef { entity: entity_id(e).to_owned(), point };
    [at(EndPoint::Start), at(EndPoint::End)].into_iter().zip(entity_ends(e)).collect()
}

/// 用來量偏離的取樣點。
fn probes(e: &SketchEntity) -> Vec<Vec2> {
    match e {
        SketchEntity::Line { a, b, .. } => vec![*a, mul2(add2(*a, *b), 0.5), *b],
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            (0..5).map(|i| polar2(*c, *r, a0 + (a1 - a0) * f64::from(i) / 4.0)).collect()
        }
        SketchEntity::Circle { c, r, .. } => {
            (0..8).map(|i| polar2(*c, *r, std::f64::consts::TAU * f64::from(i) / 8.0)).collect()
        }
        _ => Vec::new(),
    }
}

/// `from` 的取樣點離 `to` 最遠多少。
fn farthest(from: &[SketchEntity], to: &[SketchEntity]) -> f64 {
    let nearest = |p: Vec2| to.iter().filter(|e| solvable(e)).map(|e| entity_distance(e, p)).fold(f64::INFINITY, f64::min);
    from.iter().flat_map(probes).map(nearest).fold(0.0, f64::max)
}

/// 圖元沒有被壓扁、翻面或張開太多。
fn same_shape(old: &SketchEntity, new: &SketchEntity) -> bool {
    let near = |a: f64, b: f64| b > a * 0.5 && b < a * 2.0;
    match (old, new) {
        (SketchEntity::Line { a, b, .. }, SketchEntity::Line { a: p, b: q, .. }) => near(dist2(*a, *b), dist2(*p, *q)),
        (SketchEntity::Arc { r, a0, a1, .. }, SketchEntity::Arc { r: s, a0: b0, a1: b1, .. }) => {
            near(*r, *s) && near(a1 - a0, b1 - b0)
        }
        (SketchEntity::Circle { r, .. }, SketchEntity::Circle { r: s, .. }) => near(*r, *s),
        _ => true,
    }
}

struct Builder {
    original: Vec<SketchEntity>,
    ents: Vec<SketchEntity>,
    cons: Vec<SketchConstraint>,
    /// `cons` 前面這幾條是原有的。
    existing: usize,
    tol: f64,
    /// 接在樣條或橢圓端點上、不能移動的點。
    held: Vec<(PointRef, Vec2)>,
    seq: usize,
    work: f64,
}

impl Builder {
    fn new(ents: Vec<SketchEntity>, cons: Vec<SketchConstraint>, tol: f64) -> Self {
        let fixed: Vec<Vec2> = ents.iter().filter(|e| !solvable(e)).flat_map(entity_ends).collect();
        let held = ents
            .iter()
            .flat_map(ends)
            .filter(|(_, p)| fixed.iter().any(|f| dist2(*f, *p) <= tol))
            .collect();
        Self { original: ents.clone(), ents, existing: cons.len(), cons, tol, held, seq: 0, work: 0.0 }
    }

    fn run(&mut self) {
        for stage in [
            Self::coincident,
            Self::axis,
            Self::tangent,
            Self::concentric,
            Self::parallel,
            Self::equal,
            Self::collinear,
        ] {
            let group = stage(self);
            self.add(group);
        }
    }

    /// 去掉圖形解準之後才看得出來的多餘約束，回傳新加的。
    fn finish(&mut self) -> Vec<SketchConstraint> {
        let bad = self.dependent(&self.cons);
        self.cons.split_off(self.existing).into_iter().filter(|c| !bad.contains(c.id())).collect()
    }

    fn dependent(&self, cons: &[SketchConstraint]) -> HashSet<String> {
        let d = analyze(&self.ents, cons);
        d.conflicting.into_iter().chain(d.redundant).chain(d.invalid).collect()
    }

    fn add(&mut self, group: Vec<SketchConstraint>) {
        if group.is_empty() {
            return;
        }
        let mut all = self.cons.clone();
        all.extend(group.iter().cloned());
        let bad = self.dependent(&all);
        let mut group: Vec<_> = group.into_iter().filter(|c| !bad.contains(c.id())).collect();
        if group.is_empty() || self.work > WORK_LIMIT {
            return;
        }
        if let Some(ents) = self.trial(&group) {
            self.ents = ents;
            self.cons.append(&mut group);
        } else if group.len() > 1 {
            let tail = group.split_off(group.len() / 2);
            self.add(group);
            self.add(tail);
        }
    }

    /// 加上 `group` 解一次；解不開或圖形變太多時是 `None`。
    fn trial(&mut self, group: &[SketchConstraint]) -> Option<Vec<SketchEntity>> {
        let cons: Vec<_> = self.cons.iter().chain(group).cloned().collect();
        self.work += (cons.len() as f64 * 1.5).powi(3);
        let out = least_change_solve(&self.ents, &cons)?;
        let moved: Vec<(PointRef, Vec2)> = out.iter().flat_map(ends).collect();
        let holds = self.held.iter().all(|(r, p)| moved.iter().any(|(m, q)| m == r && dist2(*p, *q) <= HELD_TOL));
        let limit = MOVE_FACTOR * self.tol;
        let fits = holds
            && self.original.iter().zip(&out).all(|(a, b)| same_shape(a, b))
            && farthest(&self.original, &out) <= limit
            && farthest(&out, &self.original) <= limit;
        fits.then_some(out)
    }

    fn next_id(&mut self) -> String {
        loop {
            self.seq += 1;
            let id = format!("c_auto_{}", self.seq);
            if self.cons.iter().all(|c| c.id() != id) {
                return id;
            }
        }
    }

    fn entity(&self, id: &str) -> Option<&SketchEntity> {
        self.ents.iter().find(|e| entity_id(e) == id)
    }

    /// 全部直線的（編號、方向、中點）。
    fn lines(&self) -> Vec<(String, Vec2, Vec2)> {
        let line = |e: &SketchEntity| Some((entity_id(e).to_owned(), line_dir(e)?, probes(e)[1]));
        self.ents.iter().filter_map(line).collect()
    }

    /// 全部圓與圓弧的（編號、圓心、半徑）。
    fn rounds(&self) -> Vec<(String, Vec2, f64)> {
        self.ents.iter().filter_map(|e| round(e).map(|(c, r)| (entity_id(e).to_owned(), c, r))).collect()
    }

    /// 相接的端點。
    fn coincident(&mut self) -> Vec<SketchConstraint> {
        let pts: Vec<_> = self.ents.iter().flat_map(ends).collect();
        let mut used = vec![false; pts.len()];
        let mut out = Vec::new();
        for i in 0..pts.len() {
            if used[i] {
                continue;
            }
            for j in i + 1..pts.len() {
                if !used[j] && pts[i].0.entity != pts[j].0.entity && dist2(pts[i].1, pts[j].1) <= self.tol {
                    used[j] = true;
                    out.push(self.join(pts[i].0.clone(), pts[j].0.clone()));
                }
            }
        }
        out
    }

    fn join(&mut self, a: PointRef, b: PointRef) -> SketchConstraint {
        SketchConstraint::Coincident { id: self.next_id(), a, b, enabled: true }
    }

    /// 水平與垂直的線。
    fn axis(&mut self) -> Vec<SketchConstraint> {
        let limit = ANGLE_DEG.to_radians().sin();
        let mut out = Vec::new();
        for (line, d, _) in self.lines() {
            if d[1].abs() <= limit {
                out.push(SketchConstraint::Horizontal { id: self.next_id(), line, enabled: true });
            } else if d[0].abs() <= limit {
                out.push(SketchConstraint::Vertical { id: self.next_id(), line, enabled: true });
            }
        }
        out
    }

    /// 在接點上相切的線與圓弧、圓弧與圓弧。
    fn tangent(&mut self) -> Vec<SketchConstraint> {
        let mut pairs = Vec::new();
        for c in &self.cons {
            let SketchConstraint::Coincident { a, b, .. } = c else { continue };
            let (Some(ea), Some(eb)) = (self.entity(&a.entity), self.entity(&b.entity)) else { continue };
            let Some((_, at)) = ends(ea).into_iter().find(|(r, _)| r == a) else { continue };
            if touches(ea, eb, at) {
                pairs.push((a.entity.clone(), b.entity.clone()));
            }
        }
        pairs.into_iter().map(|(a, b)| SketchConstraint::Tangent { id: self.next_id(), a, b, enabled: true }).collect()
    }

    /// 圓心重疊的圓與圓弧。
    fn concentric(&mut self) -> Vec<SketchConstraint> {
        let rounds = self.rounds();
        let at = |id: &String| PointRef { entity: id.clone(), point: EndPoint::Center };
        let mut out = Vec::new();
        for (j, (b, c, _)) in rounds.iter().enumerate() {
            if let Some((a, ..)) = rounds[..j].iter().find(|(_, p, _)| dist2(*p, *c) <= self.tol) {
                out.push(self.join(at(a), at(b)));
            }
        }
        out
    }

    /// 斜線之間的平行與垂直；已經是水平或垂直的線不用再加。
    fn parallel(&mut self) -> Vec<SketchConstraint> {
        let limit = ANGLE_DEG.to_radians().sin();
        let on_axis: HashSet<String> = self
            .cons
            .iter()
            .filter_map(|c| match c {
                SketchConstraint::Horizontal { line, .. } | SketchConstraint::Vertical { line, .. } => Some(line.clone()),
                _ => None,
            })
            .collect();
        let mut leaders: Vec<(String, Vec2)> = Vec::new();
        let mut out = Vec::new();
        for (b, d, _) in self.lines().into_iter().filter(|(id, ..)| !on_axis.contains(id)) {
            if let Some((a, _)) = leaders.iter().find(|(_, l)| cross2(*l, d).abs() <= limit) {
                out.push(SketchConstraint::Parallel { id: self.next_id(), a: a.clone(), b, enabled: true });
            } else if let Some((a, _)) = leaders.iter().find(|(_, l)| dot2(*l, d).abs() <= limit) {
                out.push(SketchConstraint::Perpendicular { id: self.next_id(), a: a.clone(), b, enabled: true });
            } else {
                leaders.push((b, d));
            }
        }
        out
    }

    /// 半徑相等的圓與圓弧。
    fn equal(&mut self) -> Vec<SketchConstraint> {
        let rounds = self.rounds();
        let mut out = Vec::new();
        for (j, (b, _, r)) in rounds.iter().enumerate() {
            let same = |s: f64| (s - r).abs() <= self.tol + EQUAL_RATIO * r.min(s);
            if let Some((a, ..)) = rounds[..j].iter().find(|(_, _, s)| same(*s)) {
                out.push(SketchConstraint::Equal { id: self.next_id(), a: a.clone(), b: b.clone(), enabled: true });
            }
        }
        out
    }

    /// 在同一條直線上的線段。方向在前面已經對齊，這裡只要再讓一點落在線上。
    fn collinear(&mut self) -> Vec<SketchConstraint> {
        let lines = self.lines();
        let mut out = Vec::new();
        for (j, (b, d, m)) in lines.iter().enumerate() {
            let same = |l: &Vec2, p: &Vec2| cross2(*l, *d).abs() <= 1e-6 && cross2(*l, sub2(*m, *p)).abs() <= self.tol;
            if let Some((a, ..)) = lines[..j].iter().find(|(_, l, p)| same(l, p)) {
                let point = PointRef { entity: b.clone(), point: EndPoint::Start };
                out.push(SketchConstraint::PointOnLine { id: self.next_id(), point, line: a.clone(), enabled: true });
            }
        }
        out
    }
}

/// 兩個圖元在接點 `at` 是否相切。圓弧接圓弧只看外切：求解器不支援內切。
fn touches(a: &SketchEntity, b: &SketchEntity, at: Vec2) -> bool {
    let limit = TANGENT_DEG.to_radians();
    let radial = |c: Vec2| norm2(sub2(at, c));
    match (line_dir(a), line_dir(b), round(a), round(b)) {
        (Some(d), None, _, Some((c, r))) | (None, Some(d), Some((c, r)), _) => r > 1e-9 && dot2(d, radial(c)).abs() <= limit.sin(),
        (None, None, Some((c1, _)), Some((c2, _))) => {
            len2(sub2(at, c1)) > 1e-9 && len2(sub2(at, c2)) > 1e-9 && dot2(radial(c1), radial(c2)) <= -limit.cos()
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
