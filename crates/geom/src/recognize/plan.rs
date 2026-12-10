//! 辨識規格 → 幾何核心的重建資料（格式見 `cadrum/src/d123.cpp` 的 `d123_rebuild`，做法同 V16 `meshPlan.ts`）。

use super::{detect_extrude, detect_helical, detect_revolve, DriveKind, ExtrudeSpec, FittedLoop, HeadKind, HelicalSpec, ProfileSeg, RevolveSpec};
use crate::{Vec2, Vec3, WeldedMesh};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebuildKind {
    Revolve,
    Helical,
    Extrude,
}

impl RebuildKind {
    /// 嘗試順序（同 V16）。
    pub const ALL: [Self; 3] = [Self::Revolve, Self::Helical, Self::Extrude];

    /// `d123_rebuild` 的類型代碼。
    pub fn id(self) -> u32 {
        match self {
            Self::Revolve => 0,
            Self::Helical => 1,
            Self::Extrude => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Revolve => "旋轉體",
            Self::Helical => "螺旋扣件",
            Self::Extrude => "平面輪廓擠出件",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RebuildPlan {
    pub kind: RebuildKind,
    /// 局部 → 原網格座標（4x4 column-major）。
    pub matrix: [f64; 16],
    pub data: Vec<f64>,
}

/// 偵測指定種類；偵測到就回傳重建資料。`mesh` 應先補過小洞。
pub fn plan_rebuild(mesh: &WeldedMesh, kind: RebuildKind) -> Option<RebuildPlan> {
    let (frame, data) = match kind {
        RebuildKind::Revolve => detect_revolve(mesh).map(|s| (s.frame, revolve_data(&s)))?,
        RebuildKind::Helical => detect_helical(mesh).and_then(|s| helical_data(&s).map(|d| (s.frame, d)))?,
        RebuildKind::Extrude => detect_extrude(mesh).map(|s| (s.frame, extrude_data(&s)))?,
    };
    data.iter().all(|v| v.is_finite()).then(|| RebuildPlan { kind, matrix: frame.to_world_matrix(), data })
}

fn dist3(a: Vec3, b: Vec3) -> f64 {
    super::len3(super::sub3(b, a))
}

fn line(a: Vec3, b: Vec3) -> Vec<f64> {
    [&[0.0][..], &a, &b].concat()
}

fn arc(a: Vec3, mid: Vec3, b: Vec3) -> Vec<f64> {
    [&[1.0][..], &a, &mid, &b].concat()
}

fn wire(edges: Vec<Vec<f64>>) -> Vec<f64> {
    let mut out = vec![edges.len() as f64];
    out.extend(edges.into_iter().flatten());
    out
}

fn loop_wire(lp: &FittedLoop, map: impl Fn(Vec2) -> Vec3, normal: Vec3) -> Vec<f64> {
    match lp {
        FittedLoop::Circle { center, r, .. } => wire(vec![[&[2.0][..], &map(*center), &normal, &[*r]].concat()]),
        FittedLoop::Chain { segs, .. } => wire(
            segs.iter()
                .filter_map(|s| match *s {
                    ProfileSeg::Line { a, b } => (dist3(map(a), map(b)) > 1e-7).then(|| line(map(a), map(b))),
                    ProfileSeg::Arc { a, mid, b } => Some(arc(map(a), map(mid), map(b))),
                })
                .collect(),
        ),
    }
}

fn revolve_data(s: &RevolveSpec) -> Vec<f64> {
    let mut data = loop_wire(&s.meridian, |[x, z]| [x, 0.0, z], [0.0, -1.0, 0.0]);
    match s.slot {
        None => data.push(0.0),
        Some(slot) => data.extend([1.0, slot.width, s.total_len - slot.depth, slot.depth + 1.0, s.total_len.max(10.0) * 2.5, slot.angle_deg]),
    }
    data
}

fn extrude_data(s: &ExtrudeSpec) -> Vec<f64> {
    let mut data = loop_wire(&s.outer, |[x, y]| [x, y, 0.0], [0.0, 0.0, 1.0]);
    data.push(s.height);
    data.push(s.holes.len() as f64);
    for h in &s.holes {
        data.extend(loop_wire(h, |[x, y]| [x, y, -0.1], [0.0, 0.0, 1.0]));
    }
    data
}

/// 頭部／光桿／尖尾的子午線。
fn helical_profile(s: &HelicalSpec, head_bottom: f64) -> Vec<f64> {
    let len = s.total_len;
    let at = |r: f64, z: f64| [r, 0.0, z];
    let mut edges: Vec<Vec<f64>> = Vec::new();
    let add = |edges: &mut Vec<Vec<f64>>, a: Vec3, b: Vec3| {
        if dist3(a, b) > 1e-6 {
            edges.push(line(a, b));
        }
    };
    let mut cur = 0.0;
    if s.pointed_tip {
        add(&mut edges, at(0.0, 0.0), at(s.r_first_ring, s.z_first_ring));
        edges.push(arc(at(s.r_first_ring, s.z_first_ring), at(s.mid_tip_r, s.mid_tip_z), at(s.minor_radius, s.tip_full_z)));
        cur = s.tip_full_z;
    } else {
        add(&mut edges, at(0.0, 0.0), at(s.minor_radius, 0.0));
    }
    match s.head_kind {
        HeadKind::None => {
            add(&mut edges, at(s.minor_radius, cur), at(s.minor_radius, len));
            add(&mut edges, at(s.minor_radius, len), at(0.0, len));
            add(&mut edges, at(0.0, len), at(0.0, 0.0));
        }
        HeadKind::Hex => {
            let top = len.min(head_bottom + (s.head_height * 0.25).min(0.4));
            add(&mut edges, at(s.minor_radius, cur), at(s.minor_radius, top));
            add(&mut edges, at(s.minor_radius, top), at(0.0, top));
            add(&mut edges, at(0.0, top), at(0.0, 0.0));
        }
        HeadKind::Cylinder | HeadKind::Countersunk => {
            if (s.shank_radius - s.minor_radius).abs() < 0.05 {
                add(&mut edges, at(s.minor_radius, cur), at(s.shank_radius, head_bottom));
            } else {
                let transition = (s.thread_end_z + s.pitch * 0.4).min(head_bottom);
                add(&mut edges, at(s.minor_radius, cur), at(s.minor_radius, transition));
                add(&mut edges, at(s.minor_radius, transition), at(s.shank_radius, transition));
                if head_bottom - transition > 1e-4 {
                    add(&mut edges, at(s.shank_radius, transition), at(s.shank_radius, head_bottom));
                }
            }
            if s.head_kind == HeadKind::Cylinder {
                add(&mut edges, at(s.shank_radius, head_bottom), at(s.head_radius, head_bottom));
                if s.head_domed {
                    let shoulder = len - s.head_rim_h.max(s.head_height * 0.35);
                    add(&mut edges, at(s.head_radius, head_bottom), at(s.head_radius, shoulder));
                    edges.push(arc(at(s.head_radius, shoulder), at(s.head_radius * 0.68, len - 0.15 * (len - shoulder)), at(0.0, len)));
                } else {
                    add(&mut edges, at(s.head_radius, head_bottom), at(s.head_radius, len));
                    add(&mut edges, at(s.head_radius, len), at(0.0, len));
                }
            } else {
                add(&mut edges, at(s.shank_radius, head_bottom), at(s.head_radius, len - s.head_rim_h));
                add(&mut edges, at(s.head_radius, len - s.head_rim_h), at(s.head_radius, len));
                add(&mut edges, at(s.head_radius, len), at(0.0, len));
            }
            add(&mut edges, at(0.0, len), at(0.0, 0.0));
        }
    }
    wire(edges)
}

/// 牙深不足以建立實體螺紋時回傳 `None`。
fn helical_data(s: &HelicalSpec) -> Option<Vec<f64>> {
    let len = s.total_len;
    let head_bottom = len - s.head_height;
    let mut data = helical_profile(s, head_bottom);

    if s.head_kind == HeadKind::Hex {
        data.extend([1.0, s.hex_circum_r, head_bottom, s.head_height, s.hex_angle_rad]);
    } else {
        data.push(0.0);
    }
    if s.drive_kind == DriveKind::Slot && s.slot_width > 0.05 && s.slot_depth > 0.05 {
        let span = s.head_radius.max(s.major_radius) * 2.4;
        data.extend([1.0, s.slot_width, len - s.slot_depth, s.slot_depth + 1.0, span * 0.5, s.slot_angle_deg]);
    } else if matches!(s.drive_kind, DriveKind::HexSocket | DriveKind::RoundSocket) && s.socket_radius > 0.1 && s.slot_depth > 0.05 {
        let code = if s.drive_kind == DriveKind::HexSocket { 2.0 } else { 3.0 };
        data.extend([code, s.socket_radius, len - s.slot_depth, s.slot_depth + 1.0]);
    } else {
        data.push(0.0);
    }

    // 變半徑螺旋線與牙型
    let tooth = s.major_radius - s.minor_radius;
    let mut depth = tooth + (0.03 * tooth).clamp(0.06, 0.12);
    let r_start = if s.pointed_tip {
        (s.minor_radius * 0.90).min((depth + 0.04).max(s.r_first_ring + 0.55))
    } else {
        (s.minor_radius - (0.10 * s.minor_radius).max(0.35)).max(0.15)
    };
    let r_end = (s.minor_radius - (0.10 * s.minor_radius).max(0.40)).max(0.15);
    depth = depth.min(r_start - 0.04).min(r_end - 0.04);
    if depth.is_nan() || depth <= 0.05 {
        return None;
    }
    let crest_at = |z: f64| {
        if z < s.lead_in_end_z {
            let u = ((z - s.thread_start_z) / (s.lead_in_end_z - s.thread_start_z).max(1e-6)).clamp(0.0, 1.0);
            r_start + (s.major_radius - r_start) * (1.0 - (1.0 - u).powf(1.75))
        } else if z > s.lead_out_start_z {
            let u = ((z - s.lead_out_start_z) / (s.thread_end_z - s.lead_out_start_z).max(1e-6)).clamp(0.0, 1.0);
            s.major_radius - (s.major_radius - r_end) * u.powf(1.45)
        } else {
            s.major_radius
        }
    };
    const POINTS: usize = 360;
    let sign = if s.lefthand { -1.0 } else { 1.0 };
    data.extend([depth, 0.5 * tooth, s.crest_half_w, s.root_half_w, s.mid_half_w, s.pitch, POINTS as f64]);
    for i in 0..POINTS {
        let z = s.thread_start_z + (s.thread_end_z - s.thread_start_z) * i as f64 / (POINTS - 1) as f64;
        let th = sign * TAU * (z - s.phase_z0) / s.pitch;
        let r = crest_at(z);
        data.extend([r * th.cos(), r * th.sin(), z]);
    }
    if !s.pointed_tip && (s.thread_start_z < s.root_half_w + 0.1 || s.thread_end_z + s.root_half_w > head_bottom) {
        data.extend([1.0, s.head_radius.max(s.major_radius).max(len) * 1.5, len]);
    } else {
        data.push(0.0);
    }
    Some(data)
}
