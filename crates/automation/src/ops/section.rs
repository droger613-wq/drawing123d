//! `mesh_section`：在網格上切一刀（或等距切數刀），把剖面擬合成草圖。
//! 切割與擬合與介面的「剖面重建」共用 `meshfit`，草圖平面的朝向也相同。

use super::modeling::local_mesh;
use super::run_checked;
use crate::{ApiError, Code};
use glam::{DMat4, DVec3, Vec3};
use kernel_api::GeometryKernel;
use meshfit::{fit_chains, outer_chain, section_cut, DEFAULT_SECTION_TOLERANCE};
use session::{Command, Session};
use viewport::subpick::frame_from_face;

/// 多剖面時沒給起訖位置，從兩端各往內縮的比例。
const INSET: f64 = 0.05;
const MAX_COUNT: u32 = 100;

/// `mesh_section` 的參數。
pub struct Section<'a> {
    pub id: &'a str,
    pub plane: Option<&'a str>,
    pub normal: Option<[f64; 3]>,
    pub point: Option<[f64; 3]>,
    pub at: Option<f64>,
    pub to: Option<f64>,
    pub count: Option<u32>,
    pub tolerance: Option<f64>,
    pub spline: bool,
    /// 建立時順便加自動約束。
    pub constrain: bool,
}

fn schema(msg: &str, field: &str) -> ApiError {
    ApiError::new(Code::Schema, msg).with_field(field)
}

/// 切面：法向、沿法向的可切範圍與「位置」換成原點的方法。
struct Planes {
    axes: DMat4,
    center: DVec3,
    /// 軸向平面移動的世界軸；任意角度時沒有。
    axis: Option<usize>,
    normal: DVec3,
    point: DVec3,
    range: (f64, f64),
}

impl Planes {
    fn new(s: &Section, corners: &[DVec3]) -> Result<Self, ApiError> {
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for &p in corners {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let center = (lo + hi) * 0.5;
        let (normal, axis) = match (s.plane, s.normal) {
            (Some(_), Some(_)) => return Err(schema("plane 與 normal 只能給一個", "normal")),
            (_, Some(n)) => {
                let n = DVec3::from_array(n).try_normalize().ok_or_else(|| schema("normal 不能是零向量", "normal"))?;
                (n, None)
            }
            (None | Some("xy"), None) => (DVec3::Z, Some(2)),
            (Some("xz"), None) => (DVec3::NEG_Y, Some(1)),
            (Some("yz"), None) => (DVec3::X, Some(0)),
            (Some(_), None) => return Err(schema("plane 只能是 xy、xz、yz", "plane")),
        };
        if s.point.is_some() && axis.is_some() {
            return Err(schema("point 只搭配 normal 使用", "point"));
        }
        let point = s.point.map_or(center, DVec3::from_array);
        let range = match axis {
            Some(a) => (lo[a], hi[a]),
            // 任意角度的位置是從 point 往法向反方向（材料內部）的深度
            None => corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &p| {
                let d = normal.dot(point - p);
                (a.min(d), b.max(d))
            }),
        };
        let axes = DMat4::from_cols_array(&frame_from_face(Vec3::ZERO, normal.as_vec3()));
        Ok(Self { axes, center, axis, normal, point, range })
    }

    /// 位置 `at` 的草圖平面世界矩陣；原點在網格中心的投影。
    fn frame(&self, at: f64) -> DMat4 {
        let origin = match self.axis {
            Some(a) => {
                let mut o = self.center;
                o[a] = at;
                o
            }
            None => {
                let n = self.axes.z_axis.truncate();
                let target = self.point - self.normal * at;
                self.center - n * n.dot(self.center - target)
            }
        };
        let mut m = self.axes;
        m.w_axis = origin.extend(1.0);
        m
    }

    /// 要切的各個位置。
    fn positions(&self, s: &Section) -> Result<Vec<f64>, ApiError> {
        let (lo, hi) = self.range;
        let count = s.count.unwrap_or(1);
        if count == 0 || count > MAX_COUNT {
            return Err(schema("count 需在 1 到 100 之間", "count"));
        }
        if count == 1 {
            if s.to.is_some() {
                return Err(schema("to 要搭配 count 2 以上", "to"));
            }
            let middle = if self.axis.is_some() { (lo + hi) * 0.5 } else { 0.0 };
            return Ok(vec![s.at.unwrap_or(middle)]);
        }
        let inset = (hi - lo) * INSET;
        let (from, to) = (s.at.unwrap_or(lo + inset), s.to.unwrap_or(hi - inset));
        if (to - from).abs() < 1e-6 {
            return Err(schema("起點 at 與終點 to 要分開", "to"));
        }
        let steps = f64::from(count - 1);
        Ok((0..count).map(|i| from + (to - from) * f64::from(i) / steps).collect())
    }
}

pub fn mesh_section<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    s: &Section,
) -> Result<String, ApiError> {
    let tolerance = s.tolerance.unwrap_or(DEFAULT_SECTION_TOLERANCE);
    if !(tolerance > 0.0 && tolerance.is_finite()) {
        return Err(schema("tolerance 必須大於 0", "tolerance"));
    }
    let mesh = local_mesh(session, kernel, s.id)?;
    let world = session
        .doc
        .flatten(false)
        .into_iter()
        .find(|f| f.id == s.id)
        .map(|f| f.world)
        .ok_or_else(|| ApiError::new(Code::Op, format!("物件 {} 不是實體", s.id)))?;
    let corners: Vec<DVec3> = mesh
        .positions
        .chunks_exact(3)
        .map(|p| world.transform_point3(DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))))
        .collect();
    if corners.is_empty() {
        return Err(ApiError::new(Code::Op, "網格沒有可切的內容"));
    }
    let planes = Planes::new(s, &corners)?;
    let several = s.count.is_some_and(|c| c > 1);
    let mut sketches = Vec::new();
    let (mut max, mut failed, mut entities) = (0.0f64, 0, 0);
    for at in planes.positions(s)? {
        let frame = planes.frame(at);
        let chains = section_cut(&mesh, &(frame.inverse() * world).to_cols_array(), 0.0);
        // 放樣用的多剖面每刀只取外輪廓
        let used = if several { outer_chain(&chains).map_or(&[][..], std::slice::from_ref) } else { &chains[..] };
        let fit = fit_chains(used, tolerance, s.spline);
        if fit.entities.is_empty() {
            return Err(ApiError::new(Code::Op, format!("位置 {at} 切不出可用的剖面")));
        }
        max = max.max(fit.max);
        failed += fit.failed;
        entities += fit.entities.len();
        sketches.push((doc::mat_to_t(frame), fit.entities));
    }
    let count = sketches.len();
    let constrain = s.constrain.then_some(tolerance);
    run_checked(session, kernel, Command::AddSketches { sketches, constrain })?;
    let ids = session.selection.join("、");
    let mut msg = format!("已建立 {count} 張剖面草圖（{ids}），共 {entities} 個圖元，最大誤差 {max:.3} mm");
    if s.constrain {
        let constraints: usize =
            session.selection.iter().filter_map(|id| session.doc.sketch_constraints(id)).map(<[_]>::len).sum();
        msg.push_str(&format!("；自動約束 {constraints} 條"));
    }
    if failed > 0 {
        msg.push_str(&format!("；{failed} 條折線無法擬合"));
    }
    Ok(msg)
}
