//! 沿路徑或面移動：接觸點只能留在一條線或一片面上。
//!
//! 幾何存成來源物件剛體座標系（位置與方向，不含縮放）裡的點列或三角形。
//! 路徑的值是 `value[0]`＝離起點的長度；面的值是 `value[0..3]`＝接觸點座標。
//! [`Track::joint`] 把值換成接觸點的座標系，其他計算和一般節點相同。

use super::model::AXES;
use super::surface::Surface;
use crate::Vec3;
use crate::anim::math::{self, IDENTITY, M4};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

/// 相鄰兩段夾角小於此值視為平滑曲線，切線連續轉過去；否則是尖角。
const SMOOTH_DEG: f64 = 20.0;
/// 兩端相距小於此值視為封閉（mm）。
pub const CLOSE_TOL: f64 = 1e-2;
/// 面的三角形上限：再多檔案會太大，拖拉也會變慢。
pub const MAX_TRIANGLES: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrackGeometry {
    Path {
        /// 封閉時首尾是同一點。
        points: Vec<Vec3>,
        /// 每一點的參考上方向；整條共用一個方向時只有一筆。
        up: Vec<Vec3>,
        closed: bool,
    },
    Surface {
        points: Vec<Vec3>,
        tris: Vec<[u32; 3]>,
        /// 圓錐這類繞軸的面的軸向，物件跟著轉時以它為準。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        axis: Option<Vec3>,
        /// 建立時接觸點的法向；沒有軸向時，物件從這個方向傾斜過去。
        up: Vec3,
    },
}

/// 由幾何算出的查詢資料，複製出去的節點共用同一份。
#[derive(Debug)]
enum Ready {
    Path(Path),
    Surface(Surface),
}

#[derive(Clone, Debug, Default)]
struct Cache(Arc<OnceLock<Ready>>);

impl PartialEq for Cache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    geometry: Arc<TrackGeometry>,
    /// 物件是否跟著路徑或表面轉向；否則保持原來的方向。
    pub follow: bool,
    #[serde(skip)]
    cache: Cache,
}

impl Track {
    pub fn new(geometry: TrackGeometry, follow: bool) -> Result<Self, String> {
        let out = Self { geometry: Arc::new(geometry), follow, cache: Cache::default() };
        out.validate()?;
        Ok(out)
    }

    pub fn geometry(&self) -> &TrackGeometry {
        &self.geometry
    }

    pub fn validate(&self) -> Result<(), String> {
        let finite = |v: &[Vec3]| v.iter().flatten().all(|x| x.is_finite());
        let ok = match &*self.geometry {
            TrackGeometry::Path { points, up, .. } => {
                finite(points) && finite(up) && (up.len() == 1 || up.len() == points.len())
            }
            TrackGeometry::Surface { points, tris, axis, up } => {
                let n = points.len() as u32;
                finite(points)
                    && finite(&[*up, axis.unwrap_or_default()])
                    && tris.iter().flatten().all(|i| *i < n)
                    && tris.len() <= MAX_TRIANGLES
            }
        };
        let empty = || match self.ready() {
            Ready::Path(p) => p.length() < 1e-6,
            Ready::Surface(s) => s.is_empty(),
        };
        if !ok || empty() {
            return Err("路徑或面的資料不正確".into());
        }
        Ok(())
    }

    fn ready(&self) -> &Ready {
        self.cache.0.get_or_init(|| match &*self.geometry {
            TrackGeometry::Path { points, up, closed } => Ready::Path(Path::new(points, up, *closed)),
            TrackGeometry::Surface { points, tris, .. } => Ready::Surface(Surface::new(points, tris)),
        })
    }

    /// 路徑長度（mm）與是否封閉；面回 `None`。
    pub fn path_length(&self) -> Option<(f64, bool)> {
        match self.ready() {
            Ready::Path(p) => Some((p.length(), p.closed)),
            Ready::Surface(_) => None,
        }
    }

    pub(super) fn surface(&self) -> Option<&Surface> {
        match self.ready() {
            Ready::Surface(s) => Some(s),
            Ready::Path(_) => None,
        }
    }

    /// 離 `p` 最近的接觸點對應的值。
    pub fn value_near(&self, p: Vec3) -> [f64; AXES] {
        let mut out = [0.0; AXES];
        match self.ready() {
            Ready::Path(path) => out[0] = path.nearest(p),
            Ready::Surface(s) => out[..3].copy_from_slice(&s.nearest(p, None).map_or(p, |h| h.point)),
        }
        out
    }

    /// 接觸點的座標系。路徑的 X 沿著切線；面的 Z 是法向。不跟著轉時只有位置。
    pub fn joint(&self, v: &[f64; AXES]) -> M4 {
        let (at, frame) = match (self.ready(), &*self.geometry) {
            (Ready::Path(p), _) => {
                let (at, x, z) = p.at(v[0]);
                (at, axes(x, math::cross(z, x), z))
            }
            (Ready::Surface(s), TrackGeometry::Surface { axis, up, .. }) => {
                let p = [v[0], v[1], v[2]];
                match s.nearest(p, None) {
                    Some(h) => (h.point, surface_frame(h.normal, *axis, *up)),
                    None => (p, IDENTITY),
                }
            }
            _ => ([0.0; 3], IDENTITY),
        };
        let mut out = if self.follow { frame } else { IDENTITY };
        out[12..15].copy_from_slice(&at);
        out
    }
}

fn axes(x: Vec3, y: Vec3, z: Vec3) -> M4 {
    let mut m = IDENTITY;
    for (c, v) in [x, y, z].iter().enumerate() {
        m[c * 4..c * 4 + 3].copy_from_slice(v);
    }
    m
}

/// 只由法向決定的座標系：有軸向時繞著軸走，否則由 `up` 以最短的方式轉過去。
fn surface_frame(n: Vec3, axis: Option<Vec3>, up: Vec3) -> M4 {
    if let Some(x) = axis.and_then(|a| math::normalize(math::cross(a, n))) {
        return axes(x, math::cross(n, x), n);
    }
    let up = math::normalize(up).unwrap_or([0.0, 0.0, 1.0]);
    let w = 1.0 + math::dot(up, n);
    if w < 1e-9 {
        let side = any_perpendicular(up);
        return math::quat_to_mat([side[0], side[1], side[2], 0.0]);
    }
    let c = math::cross(up, n);
    math::quat_to_mat(math::quat_normalize([c[0], c[1], c[2], w]))
}

pub(super) fn any_perpendicular(d: Vec3) -> Vec3 {
    let helper = if d[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    math::normalize(math::cross(helper, d)).unwrap_or([1.0, 0.0, 0.0])
}

/// 依長度取樣的折線；平滑處的切線連續。
#[derive(Debug)]
struct Path {
    points: Vec<Vec3>,
    up: Vec<Vec3>,
    /// 各點離起點的長度。
    at: Vec<f64>,
    /// 每段頭尾的切線。
    tangents: Vec<[Vec3; 2]>,
    closed: bool,
}

impl Path {
    fn new(points: &[Vec3], up: &[Vec3], closed: bool) -> Self {
        let mut at = vec![0.0; points.len().min(1)];
        let mut dirs = Vec::new();
        for w in points.windows(2) {
            let d = math::sub(w[1], w[0]);
            at.push(at[at.len() - 1] + math::len(d));
            dirs.push(math::normalize(d).unwrap_or([1.0, 0.0, 0.0]));
        }
        let n = dirs.len();
        let bend = |a: usize, b: usize| {
            let smooth = math::dot(dirs[a], dirs[b]) > SMOOTH_DEG.to_radians().cos();
            math::normalize(math::add(dirs[a], dirs[b])).filter(|_| smooth)
        };
        let tangents = (0..n)
            .map(|i| {
                let before = if i > 0 { Some(i - 1) } else { closed.then(|| n - 1) };
                let after = if i + 1 < n { Some(i + 1) } else { closed.then_some(0) };
                [before, after].map(|j| j.and_then(|j| bend(i, j)).unwrap_or(dirs[i]))
            })
            .collect();
        Self { points: points.to_vec(), up: up.to_vec(), at, tangents, closed }
    }

    fn length(&self) -> f64 {
        self.at.last().copied().unwrap_or(0.0)
    }

    /// 離起點 `s` 處的（位置, 切線, 上方向）；封閉路徑可以一直繞。
    fn at(&self, s: f64) -> (Vec3, Vec3, Vec3) {
        let total = self.length();
        if self.tangents.is_empty() || total <= 0.0 {
            return (self.points.first().copied().unwrap_or_default(), [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        }
        let s = if self.closed { s.rem_euclid(total) } else { s.clamp(0.0, total) };
        let i = self.at.partition_point(|a| *a <= s).clamp(1, self.tangents.len()) - 1;
        let span = self.at[i + 1] - self.at[i];
        let u = if span > 0.0 { (s - self.at[i]) / span } else { 0.0 };
        let [t0, t1] = self.tangents[i];
        let x = math::normalize(math::lerp3(t0, t1, u)).unwrap_or(t0);
        let up = if self.up.len() == 1 { self.up[0] } else { math::lerp3(self.up[i], self.up[i + 1], u) };
        let z = math::sub(up, math::scale3(x, math::dot(up, x)));
        let z = math::normalize(z).unwrap_or_else(|| any_perpendicular(x));
        (math::lerp3(self.points[i], self.points[i + 1], u), x, z)
    }

    fn nearest(&self, p: Vec3) -> f64 {
        let mut best = (f64::INFINITY, 0.0);
        for (i, w) in self.points.windows(2).enumerate() {
            let d = math::sub(w[1], w[0]);
            let k = math::dot(d, d);
            let u = if k > 0.0 { (math::dot(math::sub(p, w[0]), d) / k).clamp(0.0, 1.0) } else { 0.0 };
            let gap = math::dist(p, math::lerp3(w[0], w[1], u));
            if gap < best.0 - 1e-9 {
                best = (gap, self.at[i] + (self.at[i + 1] - self.at[i]) * u);
            }
        }
        best.1
    }
}
