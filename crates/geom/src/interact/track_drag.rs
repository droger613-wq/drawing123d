//! 沿路徑或面拖拉：讓抓住的點盡量靠近滑鼠射線，從目前位置連續走過去，
//! 不會跳到路徑或面的另一處。

use super::drag::{Grab, Ray};
use super::model::{AXES, InteractNode};
use super::surface::{Hit, Surface};
use super::track::Track;
use crate::Vec3;
use crate::anim::math::{self, M4};

/// 每次往兩邊看路徑全長的幾分之一。
const REACH: f64 = 1.0 / 8.0;
const SCAN: i32 = 16;
const PATH_STEPS: usize = 12;
const SURFACE_STEPS: usize = 40;
/// 在面上一步最多走外框的幾分之一。
const STRIDE: f64 = 1.0 / 20.0;
const GOLDEN: f64 = 0.618_033_988_749_894_8;

pub(super) fn drag_track(
    node: &InteractNode,
    track: &Track,
    base: &M4,
    grab: &Grab,
    ray: &Ray,
    start: [f64; AXES],
) -> [f64; AXES] {
    let error = |v: &[f64; AXES]| math::len(ray.gap(grab.point(node, base, v)));
    match track.path_length() {
        Some((length, _)) => {
            let at = |s: f64| {
                let mut v = start;
                v[0] = node.dofs[0].clamp(s);
                v
            };
            at(along_path(length, start[0], &|s| error(&at(s)), &|s| at(s)[0]))
        }
        None => over_surface(node, track, base, grab, ray, start, &error),
    }
}

fn along_path(length: f64, start: f64, error: &impl Fn(f64) -> f64, clamp: &impl Fn(f64) -> f64) -> f64 {
    let step = length * REACH / f64::from(SCAN);
    let (mut s, mut best) = (start, error(start));
    for _ in 0..PATH_STEPS {
        let (mut near, mut low) = (s, best);
        for k in (-SCAN..=SCAN).filter(|k| *k != 0) {
            let c = clamp(s + step * f64::from(k));
            let e = error(c);
            if e < low - 1e-9 {
                (near, low) = (c, e);
            }
        }
        let c = golden(clamp(near - step), clamp(near + step), error);
        let e = error(c);
        if e < low {
            (near, low) = (c, e);
        }
        let gain = best - low;
        if gain <= 0.0 {
            break;
        }
        (s, best) = (near, low);
        if gain < 1e-7 * (1.0 + best) {
            break;
        }
    }
    s
}

/// 黃金分割找 `lo`～`hi` 之間的最低點。
fn golden(mut lo: f64, mut hi: f64, error: &impl Fn(f64) -> f64) -> f64 {
    let (mut a, mut b) = (hi - (hi - lo) * GOLDEN, lo + (hi - lo) * GOLDEN);
    let (mut ea, mut eb) = (error(a), error(b));
    for _ in 0..40 {
        if ea < eb {
            (hi, b, eb) = (b, a, ea);
            a = hi - (hi - lo) * GOLDEN;
            ea = error(a);
        } else {
            (lo, a, ea) = (a, b, eb);
            b = lo + (hi - lo) * GOLDEN;
            eb = error(b);
        }
    }
    (lo + hi) * 0.5
}

fn over_surface(
    node: &InteractNode,
    track: &Track,
    base: &M4,
    grab: &Grab,
    ray: &Ray,
    start: [f64; AXES],
    error: &impl Fn(&[f64; AXES]) -> f64,
) -> [f64; AXES] {
    let (Some(surface), Some(back)) = (track.surface(), math::inverse(base)) else { return start };
    let (mut value, mut best) = (start, error(&start));
    for _ in 0..SURFACE_STEPS {
        let Some(hit) = surface.nearest([value[0], value[1], value[2]], None) else { break };
        let gap = math::transform_vector(&back, ray.gap(grab.point(node, base, &value)));
        let slide = math::sub(gap, math::scale3(hit.normal, math::dot(gap, hit.normal)));
        let far = math::len(slide);
        if far < 1e-9 {
            break;
        }
        let reach = surface.size * STRIDE;
        let slide = math::scale3(slide, (reach / far).min(1.0));
        let next = [1.0, 0.5, 0.25, 0.1].iter().find_map(|k| {
            candidates(surface, &hit, math::scale3(slide, *k), gap, reach * k)
                .into_iter()
                .flatten()
                .map(|q| [q[0], q[1], q[2], 0.0, 0.0, 0.0])
                .map(|v| (error(&v), v))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .filter(|(e, _)| *e < best - 1e-9)
        });
        let Some((e, v)) = next else { break };
        let gain = best - e;
        (best, value) = (e, v);
        if best < 1e-6 || gain < 1e-6 * (1.0 + best) {
            break;
        }
    }
    value
}

/// 從 `hit` 走 `step` 可能到的位置：貼著面走、轉過邊角到相鄰的面、被邊界擋住時沿著邊界走。
fn candidates(surface: &Surface, hit: &Hit, step: Vec3, gap: Vec3, reach: f64) -> [Option<Vec3>; 3] {
    let to = |p| surface.nearest(p, Some(hit.normal)).map(|q| q.point);
    let far = math::len(step);
    let ahead = math::add(hit.point, step);
    let flat = to(ahead);
    // 往下壓一點才轉得過邊角
    let over = to(math::sub(ahead, math::scale3(hit.normal, far * 0.5)));
    let border = flat
        .map(|q| math::sub(q, hit.point))
        .filter(|moved| math::len(*moved) < far * 0.5)
        .and_then(math::normalize)
        .and_then(|d| to(math::add(hit.point, math::scale3(d, math::dot(gap, d).min(reach)))));
    [flat, over, border]
}
