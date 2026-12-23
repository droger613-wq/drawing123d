//! L5 純邏輯吸附系統（格點吸附、角度吸附、頂點／中點／邊線幾何吸附）。
use crate::Camera;
use geom::DisplayMesh;
use glam::{DMat4, Mat4, Vec3};

#[derive(Clone, Debug)]
pub struct SnapConfig {
    pub enabled: bool,
    pub grid_step_mm: f64,
    pub angle_step_deg: f64,
    pub geom_snap: bool,
}

impl Default for SnapConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            grid_step_mm: 1.0,
            // 同 123D Design：旋轉一次一度，要粗一點由右下角欄位調
            angle_step_deg: 1.0,
            geom_snap: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapTargetKind {
    Vertex,
    Midpoint,
    Edge,
}

#[derive(Clone, Debug)]
pub struct SnapHit {
    pub kind: SnapTargetKind,
    pub point: Vec3,
    pub screen_pos: [f32; 2],
    pub screen_dist: f32,
}

/// 將數值吸附到 `step` 的整數倍；`step <= 0` 代表不吸附。
pub fn snap_value(v: f64, step: f64) -> f64 {
    if !(step > 0.0) || !v.is_finite() {
        return v;
    }
    let r = (v / step).round() * step;
    (r * 1e6).round() / 1e6
}

pub fn snap_vec3(v: [f64; 3], step: f64) -> [f64; 3] {
    [snap_value(v[0], step), snap_value(v[1], step), snap_value(v[2], step)]
}

fn dist2_pt_seg_2d(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len2 = abx * abx + aby * aby;
    if len2 < 1e-6 {
        let dx = p[0] - a[0];
        let dy = p[1] - a[1];
        return (dx * dx + dy * dy, 0.0);
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len2).clamp(0.0, 1.0);
    let qx = a[0] + abx * t;
    let qy = a[1] + aby * t;
    let dx = p[0] - qx;
    let dy = p[1] - qy;
    (dx * dx + dy * dy, t)
}

/// 在畫面游標附近尋找幾何吸附點（優先序：頂點 > 中點 > 邊線）。
pub fn find_geom_snap(
    camera: &Camera,
    cursor_x: f32,
    cursor_y: f32,
    vp_w: f32,
    vp_h: f32,
    radius_px: f32,
    candidates: &[(DMat4, &DisplayMesh)],
) -> Option<SnapHit> {
    let r2 = radius_px * radius_px;
    let cursor = [cursor_x, cursor_y];
    let mut best_rank = 3u8;
    let mut best_dist2 = r2;
    let mut best: Option<SnapHit> = None;

    let mut consider = |kind: SnapTargetKind, pt: Vec3, sp: [f32; 2], d2: f32| {
        let rank = match kind {
            SnapTargetKind::Vertex => 0,
            SnapTargetKind::Midpoint => 1,
            SnapTargetKind::Edge => 2,
        };
        if d2 <= r2 && (rank < best_rank || (rank == best_rank && d2 < best_dist2)) {
            best_rank = rank;
            best_dist2 = d2;
            best = Some(SnapHit {
                kind,
                point: pt,
                screen_pos: sp,
                screen_dist: d2.sqrt(),
            });
        }
    };

    for (world, dm) in candidates {
        let m = Mat4::from_cols_array_2d(&world.to_cols_array_2d().map(|col| col.map(|x| x as f32)));
        for seg in dm.edges.chunks_exact(6) {
            let a = m.transform_point3(Vec3::new(seg[0], seg[1], seg[2]));
            let b = m.transform_point3(Vec3::new(seg[3], seg[4], seg[5]));
            let Some(sa) = camera.world_to_screen(a, vp_w, vp_h) else { continue; };
            let Some(sb) = camera.world_to_screen(b, vp_w, vp_h) else { continue; };

            let da2 = (sa[0] - cursor[0]).powi(2) + (sa[1] - cursor[1]).powi(2);
            consider(SnapTargetKind::Vertex, a, sa, da2);

            let db2 = (sb[0] - cursor[0]).powi(2) + (sb[1] - cursor[1]).powi(2);
            consider(SnapTargetKind::Vertex, b, sb, db2);

            let mid = (a + b) * 0.5;
            if let Some(sm) = camera.world_to_screen(mid, vp_w, vp_h) {
                let dm2 = (sm[0] - cursor[0]).powi(2) + (sm[1] - cursor[1]).powi(2);
                consider(SnapTargetKind::Midpoint, mid, sm, dm2);
            }

            let (de2, t) = dist2_pt_seg_2d(cursor, sa, sb);
            if de2 <= r2 && t > 0.02 && t < 0.98 {
                let pe = a.lerp(b, t);
                if let Some(se) = camera.world_to_screen(pe, vp_w, vp_h) {
                    consider(SnapTargetKind::Edge, pe, se, de2);
                }
            }
        }
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::WeldedMesh;

    #[test]
    fn default_rotation_steps_one_degree() {
        let step = SnapConfig::default().angle_step_deg;
        assert_eq!(snap_value(7.4, step), 7.0);
        assert_eq!(snap_value(-0.6, step), -1.0);
    }

    #[test]
    fn snap_value_and_vertex_pick() {
        assert_eq!(snap_value(12.34, 0.5), 12.5);
        assert_eq!(snap_value(12.34, 0.0), 12.34);

        let cam = Camera::default();
        let dm = geom::stl::mesh_display_data(
            &WeldedMesh {
                positions: vec![90.0, 90.0, 0.0, 110.0, 90.0, 0.0, 110.0, 110.0, 0.0, 90.0, 110.0, 0.0, 90.0, 90.0, 20.0, 110.0, 90.0, 20.0, 110.0, 110.0, 20.0, 90.0, 110.0, 20.0],
                indices: vec![0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7, 1, 2, 6, 1, 6, 5],
            },
            35.0,
        );
        let corner = Vec3::new(110.0, 90.0, 20.0);
        let sp = cam.world_to_screen(corner, 800.0, 600.0).unwrap();
        let hit = find_geom_snap(&cam, sp[0] + 1.0, sp[1], 800.0, 600.0, 12.0, &[(DMat4::IDENTITY, &dm)]).unwrap();
        assert_eq!(hit.kind, SnapTargetKind::Vertex);
        assert!((hit.point - corner).length() < 1e-3);
    }
}
