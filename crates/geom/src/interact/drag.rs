//! 由滑鼠射線反推自由度的值：讓抓住的點盡量落在射線上，超出範圍就停住。
//!
//! 平移與旋轉用同一種步幅（旋轉換算成弧長），所以兩者都開放時不會偏向其中一種。

use super::model::{AXES, InteractNode, is_rotation};
use super::pose::joint_axis;
use super::track_drag::drag_track;
use crate::Vec3;
use crate::anim::math::{self, M4};

const MAX_STEPS: usize = 40;
/// 阻尼：避免視線幾乎平行於軸時暴衝。
const DAMPING: f64 = 1e-3;
/// 在畫面上幾乎看不出移動的方向不採用。
const MIN_VISIBLE: f64 = 0.05;
const MAX_TURN_DEG: f64 = 20.0;
/// 卡在看不出方向的位置時，試著往兩邊轉這麼多度。
const PROBES_DEG: [f64; 4] = [4.0, -4.0, 15.0, -15.0];

/// 滑鼠射線；`dir` 是單位向量。
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub orig: Vec3,
    pub dir: Vec3,
}

impl Ray {
    /// 從 `p` 到射線最近點的向量，垂直於射線。
    pub(super) fn gap(&self, p: Vec3) -> Vec3 {
        let rel = math::sub(p, self.orig);
        let along = math::scale3(self.dir, math::dot(rel, self.dir));
        math::sub(along, rel)
    }
}

/// 按下時抓住的點，記在節點會動的座標系裡。
#[derive(Clone, Debug)]
pub struct Grab {
    pub node_id: String,
    local: Vec3,
}

impl Grab {
    /// `base` 是節點歸零時的座標系，`value` 是按下時的值，`point` 是點到的世界位置。
    pub fn new(node: &InteractNode, base: &M4, value: &[f64; AXES], point: Vec3) -> Option<Self> {
        let inv = math::inverse(&math::mul(base, &node.joint(value)))?;
        Some(Self { node_id: node.id.clone(), local: math::transform_point(&inv, point) })
    }

    /// 抓住的點在 `value` 時的世界位置。
    pub fn point(&self, node: &InteractNode, base: &M4, value: &[f64; AXES]) -> Vec3 {
        math::transform_point(&math::mul(base, &node.joint(value)), self.local)
    }
}

/// 自由度移動一個單位（mm 或弧長 mm）時抓取點的位移，以及換算回 mm／度的倍率。
struct Column {
    axis: usize,
    /// 垂直於視線的部分。
    dir: Vec3,
    unit: f64,
}

fn columns(node: &InteractNode, base: &M4, value: &[f64; AXES], p: Vec3, ray: &Ray) -> Vec<Column> {
    let mut out = Vec::new();
    for axis in (0..AXES).filter(|a| node.dofs[*a].is_open()) {
        let (origin, dir) = joint_axis(base, value, axis);
        let (motion, unit) = if is_rotation(axis) {
            let arc = math::cross(dir, math::sub(p, origin));
            let radius = math::len(arc);
            if radius < 1e-6 {
                continue;
            }
            (math::scale3(arc, 1.0 / radius), (1.0 / radius).to_degrees())
        } else {
            (dir, 1.0)
        };
        let seen = math::sub(motion, math::scale3(ray.dir, math::dot(motion, ray.dir)));
        if math::len(seen) >= MIN_VISIBLE {
            out.push(Column { axis, dir: seen, unit });
        }
    }
    out
}

/// 阻尼最小平方：求各欄的步幅，使位移接近 `e`。`e` 與各欄都垂直於視線，
/// 所以在視平面的兩個方向上解 2×2。
fn least_squares(cols: &[Column], e: Vec3, view: Vec3) -> Vec<f64> {
    let helper = if view[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let Some(u) = math::normalize(math::cross(helper, view)) else {
        return vec![0.0; cols.len()];
    };
    let w = math::cross(view, u);
    let (mut a, mut b, mut d) = (DAMPING, 0.0, DAMPING);
    for c in cols {
        let (x, y) = (math::dot(c.dir, u), math::dot(c.dir, w));
        a += x * x;
        b += x * y;
        d += y * y;
    }
    let det = a * d - b * b;
    let (ex, ey) = (math::dot(e, u), math::dot(e, w));
    let k = math::add(math::scale3(u, (d * ex - b * ey) / det), math::scale3(w, (a * ey - b * ex) / det));
    cols.iter().map(|c| math::dot(c.dir, k)).collect()
}

/// 一步的增量（mm／度）；已經頂到範圍邊界又要往外的自由度排除後重算。
fn step(node: &InteractNode, base: &M4, value: &[f64; AXES], p: Vec3, ray: &Ray) -> [f64; AXES] {
    let mut cols = columns(node, base, value, p, ray);
    let e = ray.gap(p);
    loop {
        let mut out = [0.0; AXES];
        for (c, s) in cols.iter().zip(least_squares(&cols, e, ray.dir)) {
            out[c.axis] = s * c.unit;
        }
        let before = cols.len();
        cols.retain(|c| {
            let v = value[c.axis];
            out[c.axis] == 0.0 || node.dofs[c.axis].clamp(v + out[c.axis]) != v
        });
        if cols.len() == before {
            let turn = out[3..].iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            let k = if turn > MAX_TURN_DEG { MAX_TURN_DEG / turn } else { 1.0 };
            return out.map(|v| v * k);
        }
    }
}

fn moved(node: &InteractNode, value: &[f64; AXES], delta: &[f64; AXES], k: f64) -> [f64; AXES] {
    std::array::from_fn(|i| if delta[i] == 0.0 { value[i] } else { node.dofs[i].clamp(value[i] + delta[i] * k) })
}

/// 把抓住的點拖向射線，回傳新的值。固定的自由度不變。
pub fn drag_to(node: &InteractNode, base: &M4, grab: &Grab, ray: &Ray, start: [f64; AXES]) -> [f64; AXES] {
    if let Some(track) = &node.track {
        return drag_track(node, track, base, grab, ray, start);
    }
    let error = |v: &[f64; AXES]| math::len(ray.gap(grab.point(node, base, v)));
    let mut value = start;
    let mut best = error(&value);
    for _ in 0..MAX_STEPS {
        let delta = step(node, base, &value, grab.point(node, base, &value), ray);
        let next = [1.0, 0.5, 0.25, 0.1, 0.03]
            .iter()
            .map(|k| moved(node, &value, &delta, *k))
            .map(|v| (error(&v), v))
            .find(|(err, _)| *err < best - 1e-9)
            .or_else(|| probe(node, &value, best, &error));
        let Some((err, v)) = next else { break };
        let gain = best - err;
        (best, value) = (err, v);
        if best < 1e-6 || gain < 1e-7 * (1.0 + best) {
            break;
        }
    }
    value
}

/// 抓取點剛好朝著視線動時算不出方向：往兩邊各轉一點看哪邊比較接近。
fn probe(
    node: &InteractNode,
    value: &[f64; AXES],
    best: f64,
    error: &impl Fn(&[f64; AXES]) -> f64,
) -> Option<(f64, [f64; AXES])> {
    (3..AXES)
        .filter(|a| node.dofs[*a].is_open())
        .flat_map(|a| PROBES_DEG.iter().map(move |d| (a, *d)))
        .map(|(a, d)| {
            let mut v = *value;
            v[a] = node.dofs[a].clamp(v[a] + d);
            (error(&v), v)
        })
        .filter(|(err, _)| *err < best * 0.999 - 1e-6)
        .min_by(|a, b| a.0.total_cmp(&b.0))
}
