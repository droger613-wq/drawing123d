//! 沿時間找首次接觸（規劃 P1a）。
//!
//! 每對零件各自搜尋，互不影響，所以多執行緒與單執行緒結果相同：
//! 1. 以動作起訖切出區間，再把每段切到不超過 [`MAX_SEED`] 秒。
//! 2. 區間兩端的實際姿態以螺旋運動（固定軸旋轉＋沿軸平移）連接；中點的
//!    實際姿態若偏離螺旋路徑超過路徑容差就對半細分。等速平移、固定軸
//!    旋轉不需細分；緩動、彎曲路徑與多動作疊加會細分到誤差以內。
//! 3. 區間起點距離大於接觸容差時，用 Parry 非線性掃掠找可能接觸的時間，
//!    再以實際姿態二分到距離剛好進入接觸容差的時刻。
//! 4. 縮放改變或矩陣不是剛體的區間不檢查，記為未驗證。

use crate::shape::BodyShape;
use crate::{
    BodyMotion, BodyRef, CollideEvent, CollideOpts, CollideReport, CollideStats, Control,
    EventKind, LimitCode, Limitation, MethodInfo, Verdict,
};
use geom::anim::math::{self, M4};
use parry3d_f64::math::{Pose, Rotation, Vector as V};
use parry3d_f64::query::{self, NonlinearRigidMotion};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// 初始區間的最大長度（秒）。只影響搜尋起點，結果由細分與二分決定。
pub const MAX_SEED: f64 = 0.1;
/// 時間收斂精度（秒）。
const T_EPS: f64 = 1e-9;
/// 縮放比對的相對誤差。
const SCALE_EPS: f64 = 1e-6;

/// 一個參與搜尋的零件。
pub struct SweepBody {
    pub r#ref: BodyRef,
    /// `None` 表示沒有可用形狀（已在報告中列為限制）。
    pub shape: Option<Arc<BodyShape>>,
    /// 建立形狀時用的縮放。
    pub scale: [f64; 3],
}

/// 所有零件在時間 `t` 的世界矩陣（與 `bodies` 同序）。
pub type PoseFn<'a> = dyn Fn(f64) -> Vec<M4> + Sync + 'a;

/// 矩陣 → 剛體姿態、縮放與是否為正交（無剪切）。
pub fn rigid(m: &M4) -> (Pose, [f64; 3], bool) {
    let (p, q, s, ortho) = math::decompose(m);
    let rot = Rotation::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
    (Pose::from_parts(V::new(p[0], p[1], p[2]), rot), s, ortho)
}

fn same_scale(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= SCALE_EPS * a[i].abs().max(b[i].abs()).max(1.0))
}

/// 兩姿態間的螺旋運動（參數 τ∈[0,1]），兩端與實際姿態完全一致。
pub fn screw(p0: &Pose, p1: &Pose) -> NonlinearRigidMotion {
    let d = *p1 * p0.inverse();
    let (axis, ang) = d.rotation.to_axis_angle();
    let t = d.translation;
    if ang.abs() < 1e-12 || !ang.is_finite() {
        return NonlinearRigidMotion::new(*p0, V::ZERO, t, V::ZERO);
    }
    let a = axis.normalize();
    let along = a * t.dot(a);
    let perp = t - along;
    let c = 0.5 * (perp + a.cross(perp) / (ang / 2.0).tan());
    let local_c = p0.inverse() * c;
    NonlinearRigidMotion::new(*p0, local_c, along, a * ang)
}

/// 實際中點姿態與螺旋路徑的最小偏差（取外框角點最大位移）。
fn path_dev(sm: &NonlinearRigidMotion, pm: &Pose, corners: &[V; 8]) -> f64 {
    let mut best = f64::MAX;
    for k in 0..=16 {
        let q = sm.position_at_time(k as f64 / 16.0);
        let dev = corners
            .iter()
            .map(|c| ((q * *c) - (*pm * *c)).length())
            .fold(0.0, f64::max);
        best = best.min(dev);
    }
    best
}

#[derive(Clone, Copy)]
struct Bx {
    min: V,
    max: V,
}

impl Bx {
    fn empty() -> Self {
        Self {
            min: V::splat(f64::INFINITY),
            max: V::splat(f64::NEG_INFINITY),
        }
    }
    fn add(&mut self, p: V) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }
    fn inflate(&mut self, r: f64) {
        self.min -= V::splat(r);
        self.max += V::splat(r);
    }
    fn gap(&self, o: &Bx) -> f64 {
        let d = (o.min - self.max).max(self.min - o.max).max(V::ZERO);
        d.length()
    }
}

/// 一組姿態下外框角點的世界外框，並以角點在 `a`→`b` 間的最大位移（弦長）
/// 放大：旋轉角在 180° 內時弧線偏離弦的距離不超過弦長，任何內部點的位移
/// 也不超過角點的最大值（位移是位置的凸函數）。
fn swept_box(corners: &[V; 8], poses: &[Pose], margin: f64) -> Bx {
    let mut b = Bx::empty();
    let mut chord: f64 = 0.0;
    for (k, p) in poses.iter().enumerate() {
        for c in corners {
            b.add(*p * *c);
            if k > 0 {
                chord = chord.max(((*p * *c) - (poses[k - 1] * *c)).length());
            }
        }
    }
    b.inflate(chord + margin);
    b
}

fn motion_of(p0: &Pose, p: &Pose) -> BodyMotion {
    BodyMotion {
        angle_deg: (p0.rotation.inverse() * p.rotation).to_axis_angle().1.abs().to_degrees(),
        travel_mm: (p.translation - p0.translation).length(),
    }
}

struct PairOut {
    events: Vec<CollideEvent>,
    limits: Vec<Limitation>,
    segments: usize,
    casts: usize,
}

struct Ctx<'a> {
    bodies: &'a [SweepBody],
    poses: &'a PoseFn<'a>,
    opts: &'a CollideOpts,
    ctl: &'a Control,
    t0: f64,
    p0: Vec<Pose>,
    /// 碰到就停：目前最早的接觸時間（f64 位元）。
    best: AtomicU64,
}

impl Ctx<'_> {
    fn best(&self) -> f64 {
        f64::from_bits(self.best.load(Ordering::Relaxed))
    }

    fn offer(&self, t: f64) {
        let mut cur = self.best.load(Ordering::Relaxed);
        while t < f64::from_bits(cur) {
            match self
                .best
                .compare_exchange(cur, t.to_bits(), Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => break,
                Err(c) => cur = c,
            }
        }
    }

    fn pair_poses(&self, i: usize, j: usize, t: f64) -> ((Pose, [f64; 3], bool), (Pose, [f64; 3], bool)) {
        let all = (self.poses)(t);
        (rigid(&all[i]), rigid(&all[j]))
    }

    fn event(&self, kind: EventKind, i: usize, j: usize, t: f64, depth: Option<f64>) -> CollideEvent {
        let ((pa, ..), (pb, ..)) = self.pair_poses(i, j, t);
        let (sa, sb) = (
            self.bodies[i].shape.as_ref().expect("shape"),
            self.bodies[j].shape.as_ref().expect("shape"),
        );
        let pred = (self.opts.contact_tol * 2.0).max(1e-6);
        let c = query::contact(&pa, sa.shape.as_ref(), &pb, sb.shape.as_ref(), pred)
            .ok()
            .flatten();
        CollideEvent {
            kind,
            a: self.bodies[i].r#ref.clone(),
            b: self.bodies[j].r#ref.clone(),
            t,
            point: c.map(|c| {
                let m = (c.point1 + c.point2) * 0.5;
                [m.x, m.y, m.z]
            }),
            normal: c.map(|c| [c.normal1.x, c.normal1.y, c.normal1.z]),
            depth,
            a_motion: motion_of(&self.p0[i], &pa),
            b_motion: motion_of(&self.p0[j], &pb),
        }
    }

    /// 起始狀態：重疊、貼合或分離（`None`）。
    fn initial(&self, i: usize, j: usize, out: &mut PairOut) -> Option<EventKind> {
        let ((pa, ..), (pb, ..)) = self.pair_poses(i, j, self.t0);
        let (sa, sb) = (
            self.bodies[i].shape.as_ref()?,
            self.bodies[j].shape.as_ref()?,
        );
        let tol = self.opts.contact_tol;
        // 頂點深入另一件的深度（涵蓋完全包覆）
        let mut depth: f64 = 0.0;
        for (s, ps, o, po) in [(sa, &pa, sb, &pb), (sb, &pb, sa, &pa)] {
            for v in &s.samples {
                if let Some(d) = o.depth_inside(po, *ps * *v) {
                    depth = depth.max(d);
                }
            }
        }
        let dist = query::distance(&pa, sa.shape.as_ref(), &pb, sb.shape.as_ref())
            .ok()
            .map(|d| d.distance);
        let kind = if depth > tol {
            Some(EventKind::InitialOverlap)
        } else if dist.is_some_and(|d| d <= tol) {
            // 凸形可直接取穿透深度
            let c = query::contact(&pa, sa.shape.as_ref(), &pb, sb.shape.as_ref(), tol)
                .ok()
                .flatten();
            if sa.mode != crate::ShapeMode::Mesh
                && sb.mode != crate::ShapeMode::Mesh
                && c.is_some_and(|c| c.dist < -tol)
            {
                depth = -c.map(|c| c.dist).unwrap_or(0.0);
                Some(EventKind::InitialOverlap)
            } else {
                Some(EventKind::InitialTouch)
            }
        } else {
            None
        };
        if let Some(k) = kind {
            let d = (k == EventKind::InitialOverlap).then_some(depth);
            // 起始就有的狀態不算「碰到就停」要找的接觸
            out.events.push(self.event(k, i, j, self.t0, d));
        }
        kind
    }

    fn unverified(&self, out: &mut PairOut, b: usize, a: f64, z: f64, code: LimitCode) {
        out.limits.push(Limitation {
            code,
            body: Some(self.bodies[b].r#ref.clone()),
            t0: a,
            t1: z,
            detail: String::new(),
        });
    }

    fn pair(&self, i: usize, j: usize, seeds: &[(f64, f64)]) -> PairOut {
        let mut out = PairOut {
            events: Vec::new(),
            limits: Vec::new(),
            segments: 0,
            casts: 0,
        };
        let (Some(sa), Some(sb)) = (self.bodies[i].shape.clone(), self.bodies[j].shape.clone())
        else {
            return out;
        };
        let (ga, gb) = (sa.shape.as_ref(), sb.shape.as_ref());
        let tol = self.opts.contact_tol;
        let mut touching = self.initial(i, j, &mut out).is_some();
        let mut last_clear = self.t0;
        let dist = |pa: &Pose, pb: &Pose| query::distance(pa, ga, pb, gb).ok().map(|d| d.distance);
        let mut stack: Vec<(f64, f64)> = seeds.iter().rev().copied().collect();
        while let Some((a, b)) = stack.pop() {
            if self.ctl.cancelled() {
                break;
            }
            if self.opts.stop_at_first && a > self.best() {
                break;
            }
            let mid = 0.5 * (a + b);
            let ((pa0, sa0, oa0), (pb0, sb0, ob0)) = self.pair_poses(i, j, a);
            let ((pa1, sa1, oa1), (pb1, sb1, ob1)) = self.pair_poses(i, j, b);
            let ((pam, sam, oam), (pbm, sbm, obm)) = self.pair_poses(i, j, mid);
            // 剛體與縮放檢查
            let mut bad = false;
            for (k, scales, ortho) in [
                (i, [sa0, sa1, sam], [oa0, oa1, oam]),
                (j, [sb0, sb1, sbm], [ob0, ob1, obm]),
            ] {
                if ortho.iter().any(|o| !o) {
                    self.unverified(&mut out, k, a, b, LimitCode::NotRigid);
                    bad = true;
                } else if scales.iter().any(|s| !same_scale(*s, self.bodies[k].scale)) {
                    self.unverified(&mut out, k, a, b, LimitCode::ScaleChange);
                    bad = true;
                }
            }
            if bad {
                touching = false;
                last_clear = b;
                continue;
            }
            let ma = screw(&pa0, &pa1);
            let mb = screw(&pb0, &pb1);
            let dev = path_dev(&ma, &pam, &sa.corners).max(path_dev(&mb, &pbm, &sb.corners));
            if dev > self.opts.path_tol && b - a > 1e-6 {
                stack.push((mid, b));
                stack.push((a, mid));
                continue;
            }
            out.segments += 1;
            // 掃過範圍篩選
            let margin = self.opts.path_tol + tol;
            let ba = swept_box(&sa.corners, &[pa0, pam, pa1], margin);
            let bb = swept_box(&sb.corners, &[pb0, pbm, pb1], margin);
            if ba.gap(&bb) > tol {
                touching = false;
                last_clear = b;
                continue;
            }
            let Some(d0) = dist(&pa0, &pb0) else {
                self.unverified(&mut out, i, a, b, LimitCode::Unsupported);
                continue;
            };
            let touching_at = |t: f64| {
                let ((pa, ..), (pb, ..)) = self.pair_poses(i, j, t);
                dist(&pa, &pb).is_some_and(|d| d <= tol)
            };
            let refine = |mut lo: f64, mut hi: f64| {
                while hi - lo > T_EPS {
                    let m = 0.5 * (lo + hi);
                    if touching_at(m) {
                        hi = m
                    } else {
                        lo = m
                    }
                }
                hi
            };
            if d0 <= tol {
                if !touching {
                    // 前一段結束時尚未接觸：接觸發生在兩者之間
                    let t = refine(last_clear, a);
                    out.events.push(self.event(EventKind::Contact, i, j, t, None));
                    self.offer(t);
                    return out;
                }
                continue;
            }
            touching = false;
            last_clear = a;
            out.casts += 1;
            let still = |m: &NonlinearRigidMotion| m.linvel == V::ZERO && m.angvel == V::ZERO;
            if still(&ma) && still(&mb) {
                last_clear = b;
                continue;
            }
            let hit = query::cast_shapes_nonlinear(&ma, ga, &mb, gb, 0.0, 1.0, true);
            match hit {
                Err(_) => {
                    self.unverified(&mut out, i, a, b, LimitCode::Unsupported);
                    continue;
                }
                Ok(None) => {
                    // 終點距離也要確認（螺旋近似在容差內，仍以實際姿態為準）
                    if touching_at(b) {
                        let t = refine(a, b);
                        out.events.push(self.event(EventKind::Contact, i, j, t, None));
                        self.offer(t);
                        return out;
                    }
                    last_clear = b;
                }
                Ok(Some(h)) => {
                    let mut hi = a + (b - a) * (h.time_of_impact + 1e-9).min(1.0);
                    if !touching_at(hi) {
                        hi = b;
                    }
                    if touching_at(hi) {
                        let t = refine(a, hi);
                        out.events.push(self.event(EventKind::Contact, i, j, t, None));
                        self.offer(t);
                        return out;
                    }
                    // 近似路徑擦過、實際姿態未接觸：再細分確認
                    if b - a > 1e-6 && h.time_of_impact < 1.0 {
                        stack.push((mid, b));
                        stack.push((a, mid));
                        out.segments -= 1;
                        continue;
                    }
                    last_clear = b;
                }
            }
        }
        if self.ctl.cancelled() {
            out.limits.push(Limitation {
                code: LimitCode::Cancelled,
                body: None,
                t0: last_clear,
                t1: seeds.last().map(|s| s.1).unwrap_or(last_clear),
                detail: String::new(),
            });
        }
        out
    }
}

/// 時間 `[t0, t1]` 的初始區間：動作起訖切點加上 [`MAX_SEED`] 上限。
pub fn seed_segments(t0: f64, t1: f64, breaks: &[f64]) -> Vec<(f64, f64)> {
    let mut cuts: Vec<f64> = breaks
        .iter()
        .copied()
        .filter(|t| t.is_finite() && *t > t0 && *t < t1)
        .collect();
    cuts.push(t0);
    cuts.push(t1);
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < T_EPS);
    let mut out = Vec::new();
    for w in cuts.windows(2) {
        let n = ((w[1] - w[0]) / MAX_SEED).ceil().max(1.0) as usize;
        for k in 0..n {
            let a = w[0] + (w[1] - w[0]) * k as f64 / n as f64;
            let b = w[0] + (w[1] - w[0]) * (k + 1) as f64 / n as f64;
            out.push((a, b));
        }
    }
    out
}

/// 執行搜尋。`limits` 為呼叫端已知的限制（例如三角化失敗），會併入報告。
pub fn sweep(
    bodies: &[SweepBody],
    poses: &PoseFn<'_>,
    t0: f64,
    t1: f64,
    breaks: &[f64],
    opts: &CollideOpts,
    ctl: &Control,
    mut limits: Vec<Limitation>,
) -> CollideReport {
    let start = web_now();
    let seeds = if t1 > t0 {
        seed_segments(t0, t1, breaks)
    } else {
        Vec::new()
    };
    // 取樣時間：各初始區間端點與中點
    let mut times = vec![t0];
    for (a, b) in &seeds {
        times.push(0.5 * (a + b));
        times.push(*b);
    }
    let samples: Vec<Vec<M4>> = times.iter().map(|t| poses(*t)).collect();
    let n = bodies.len();
    let p0: Vec<Pose> = samples[0].iter().map(|m| rigid(m).0).collect();
    let moving: Vec<bool> = (0..n)
        .map(|k| samples.iter().any(|s| math::max_abs_diff(&s[k], &samples[0][k]) > 1e-9))
        .collect();
    let boxes: Vec<Option<Bx>> = (0..n)
        .map(|k| {
            let s = bodies[k].shape.as_ref()?;
            let ps: Vec<Pose> = samples.iter().map(|m| rigid(&m[k]).0).collect();
            Some(swept_box(&s.corners, &ps, opts.path_tol + opts.contact_tol))
        })
        .collect();
    // 零件本身在各初始區間的縮放與剛體檢查（與配對無關，遠離其他零件也要標示）
    for (k, b) in bodies.iter().enumerate() {
        if b.shape.is_none() {
            continue;
        }
        for (s, (a, z)) in seeds.iter().enumerate() {
            let check = [&samples[2 * s][k], &samples[2 * s + 1][k], &samples[2 * s + 2][k]];
            let mut code = None;
            for m in check {
                let (_, sc, ortho) = rigid(m);
                if !ortho {
                    code = Some(LimitCode::NotRigid);
                    break;
                }
                if !same_scale(sc, b.scale) {
                    code = Some(LimitCode::ScaleChange);
                }
            }
            if let Some(code) = code {
                limits.push(Limitation {
                    code,
                    body: Some(b.r#ref.clone()),
                    t0: *a,
                    t1: *z,
                    detail: String::new(),
                });
            }
        }
    }
    let ignored = |a: &str, b: &str| {
        opts.ignore
            .iter()
            .any(|(x, y)| (x == a && y == b) || (x == b && y == a))
    };
    let mut stats = CollideStats {
        bodies: n,
        moving: moving.iter().filter(|m| **m).count(),
        triangles: bodies
            .iter()
            .filter_map(|b| b.shape.as_ref().map(|s| s.triangles))
            .sum(),
        ..Default::default()
    };
    let mut pairs = Vec::new();
    for i in 0..n {
        for j in i + 1..n {
            if ignored(&bodies[i].r#ref.id, &bodies[j].r#ref.id) {
                stats.pairs_ignored += 1;
                continue;
            }
            let (Some(bi), Some(bj)) = (boxes[i], boxes[j]) else {
                continue;
            };
            if !moving[i] && !moving[j] {
                stats.pairs_static += 1;
                continue;
            }
            // 全程相對靜止（例如一起移動的抽屜與把手）
            let rel = |s: &Vec<M4>| math::inverse(&s[i]).map(|inv| math::mul(&inv, &s[j]));
            let r0 = rel(&samples[0]);
            let rigid_pair = r0.is_some_and(|r0| {
                samples
                    .iter()
                    .all(|s| rel(s).is_some_and(|r| math::max_abs_diff(&r, &r0) < 1e-9))
            });
            if rigid_pair {
                stats.pairs_static += 1;
                continue;
            }
            if bi.gap(&bj) > opts.contact_tol {
                stats.pairs_far += 1;
                continue;
            }
            pairs.push((i, j));
        }
    }
    stats.pairs = pairs.len();
    ctl.total.store(pairs.len(), Ordering::Relaxed);
    ctl.done.store(0, Ordering::Relaxed);
    let ctx = Ctx {
        bodies,
        poses,
        opts,
        ctl,
        t0,
        p0,
        best: AtomicU64::new(f64::INFINITY.to_bits()),
    };
    let outs = run_pairs(&ctx, &pairs, &seeds);
    let mut events = Vec::new();
    for o in outs {
        events.extend(o.events);
        limits.extend(o.limits);
        stats.segments += o.segments;
        stats.casts += o.casts;
    }
    events.sort_by(|a, b| {
        a.t.total_cmp(&b.t)
            .then_with(|| a.a.id.cmp(&b.a.id))
            .then_with(|| a.b.id.cmp(&b.b.id))
    });
    if opts.stop_at_first
        && let Some(first) = events
            .iter()
            .filter(|e| e.kind == EventKind::Contact)
            .map(|e| e.t)
            .min_by(f64::total_cmp)
    {
        events.retain(|e| e.kind != EventKind::Contact || e.t <= first + 1e-9);
    }
    let limits = merge_limits(limits);
    let cancelled = ctl.cancelled();
    // 起始貼合（鉸鏈、靠牆）是允許的配合，不算碰撞；起始重疊與播放中的接觸才算
    let verdict = if events.iter().any(|e| e.kind != EventKind::InitialTouch) {
        Verdict::Contact
    } else if limits.is_empty() && !cancelled {
        Verdict::NoContact
    } else {
        Verdict::Unverified
    };
    stats.elapsed_ms = web_now() - start;
    CollideReport {
        clip_id: None,
        t0,
        t1,
        verdict,
        events,
        limitations: limits,
        method: MethodInfo::new(opts),
        stats,
        cancelled,
    }
}

fn run_pairs(ctx: &Ctx<'_>, pairs: &[(usize, usize)], seeds: &[(f64, f64)]) -> Vec<PairOut> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut local = Vec::new();
        loop {
            let k = next.fetch_add(1, Ordering::Relaxed);
            if k >= pairs.len() {
                break;
            }
            let (i, j) = pairs[k];
            local.push((k, ctx.pair(i, j, seeds)));
            ctx.ctl.done.fetch_add(1, Ordering::Relaxed);
        }
        local
    };
    let threads = thread_count().min(pairs.len()).max(1);
    let mut all: Vec<(usize, PairOut)> = if threads <= 1 {
        work()
    } else {
        std::thread::scope(|s| {
            let hs: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
            hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        })
    };
    all.sort_by_key(|(k, _)| *k);
    all.into_iter().map(|(_, o)| o).collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn thread_count() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

#[cfg(target_arch = "wasm32")]
fn thread_count() -> usize {
    1
}

/// 同一零件、同一原因的相鄰區間合併。
fn merge_limits(mut v: Vec<Limitation>) -> Vec<Limitation> {
    let key = |l: &Limitation| {
        (
            l.body.as_ref().map(|b| b.id.clone()).unwrap_or_default(),
            l.code as u8,
        )
    };
    v.sort_by(|a, b| key(a).cmp(&key(b)).then(a.t0.total_cmp(&b.t0)));
    let mut out: Vec<Limitation> = Vec::new();
    for l in v {
        if let Some(last) = out.last_mut()
            && key(last) == key(&l)
            && l.t0 <= last.t1 + 1e-9
        {
            last.t1 = last.t1.max(l.t1);
            continue;
        }
        out.push(l);
    }
    out
}

fn web_now() -> f64 {
    use std::sync::OnceLock;
    static T0: OnceLock<web_time::Instant> = OnceLock::new();
    T0.get_or_init(web_time::Instant::now).elapsed().as_secs_f64() * 1e3
}
