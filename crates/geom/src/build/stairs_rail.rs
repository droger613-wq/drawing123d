//! 樓梯扶手幾何：立柱、頂部扶手與中欄，依樓梯形式沿踏階與平台邊緣產生。

use super::stairs::{GAP, RailSide, StairShape, Stairs};
use super::{closed_lines, operand};
use crate::{Geom, Operand, PrimKind, ProfileRef};
use glam::{DMat4, DVec2, DVec4};

/// 立柱之間最大水平間距（mm）。
const MAX_SPAN: f64 = 900.0;

#[derive(Clone, Copy)]
struct Node {
    xy: DVec2,
    /// 立柱底面 Z（嵌進踏面或平台裡避免浮空或共面）。
    z_base: f64,
    /// 扶手參考面 Z（立柱頂部 = `z_surf + rail_h`）。
    z_surf: f64,
}

fn post_width(w: f64) -> f64 {
    (w * 0.12).clamp(16.0, 36.0)
}

fn edge_inset(w: f64) -> f64 {
    (w * 0.25).min(40.0)
}

fn end_inset(going: f64, inset: f64) -> f64 {
    inset.min(going * 0.4)
}

fn flight_node(xy: DVec2, z_start: f64, d: f64, treads: usize, going: f64, riser: f64, embed: f64) -> Node {
    let step = (d / going).floor().clamp(0.0, treads.saturating_sub(1) as f64);
    let tread_top = z_start + (step + 1.0) * riser;
    let z_surf = z_start + riser + (d / going).clamp(0.0, treads as f64) * riser;
    Node { xy, z_base: (tread_top - embed).max(0.0), z_surf }
}

fn push_segment_posts(out: &mut Vec<Node>, a: Node, b: Node, going: f64, z_start: f64, riser: f64, embed: f64, on_flight: bool) {
    let len = a.xy.distance(b.xy);
    let n = (len / MAX_SPAN).ceil().max(1.0) as usize;
    for k in 1..n {
        let t = k as f64 / n as f64;
        let xy = a.xy.lerp(b.xy, t);
        let node = if on_flight {
            let z_surf = a.z_surf + (b.z_surf - a.z_surf) * t;
            let d = ((z_surf - z_start - riser) / riser).max(0.0) * going;
            let tread_top = z_start + ((d / going).floor() + 1.0) * riser;
            Node { xy, z_base: (tread_top - embed).max(0.0), z_surf }
        } else {
            Node { xy, z_base: a.z_base, z_surf: a.z_surf }
        };
        out.push(node);
    }
    out.push(b);
}

fn side_polyline(s: &Stairs, side: f64) -> Vec<Node> {
    let (hw, inset, embed) = (s.w / 2.0, edge_inset(s.w), (s.t * 0.4).min(20.0));
    let riser = s.riser();
    let d_in = end_inset(s.going, inset);
    let mut nodes = Vec::new();
    match s.shape {
        StairShape::Straight => {
            let treads = s.steps - 1;
            let len = treads as f64 * s.going;
            let x = side * (hw - inset);
            let a = flight_node(DVec2::new(x, d_in), 0.0, d_in, treads, s.going, riser, embed);
            let b = flight_node(DVec2::new(x, len - d_in), 0.0, len - d_in, treads, s.going, riser, embed);
            nodes.push(a);
            push_segment_posts(&mut nodes, a, b, s.going, 0.0, riser, embed, true);
        }
        StairShape::Left | StairShape::Right => turn_polyline(s, side, hw, inset, embed, d_in, &mut nodes),
        StairShape::BackLeft | StairShape::BackRight => back_polyline(s, side, hw, inset, embed, d_in, &mut nodes),
    }
    nodes
}

fn turn_polyline(s: &Stairs, side: f64, hw: f64, inset: f64, embed: f64, d_in: f64, out: &mut Vec<Node>) {
    let (first, riser) = ((s.steps - 1) / 2, s.riser());
    let rest = s.steps - 2 - first;
    let (y_land, z_land) = (first as f64 * s.going, (first + 1) as f64 * riser);
    let len1 = rest as f64 * s.going;
    let s_sign = if s.shape == StairShape::Left { -1.0 } else { 1.0 };
    let x0 = side * (hw - inset);
    let land = |xy: DVec2| Node { xy, z_base: (z_land - embed).max(0.0), z_surf: z_land };

    let a0 = flight_node(DVec2::new(x0, d_in), 0.0, d_in, first, s.going, riser, embed);
    let b0 = flight_node(DVec2::new(x0, y_land - d_in), 0.0, y_land - d_in, first, s.going, riser, embed);
    out.push(a0);
    push_segment_posts(out, a0, b0, s.going, 0.0, riser, embed, true);

    let inner = side * s_sign > 0.0;
    let y_f1 = if inner { y_land + inset } else { y_land + s.w - inset };
    let c0 = land(DVec2::new(x0, y_f1));
    if inner {
        out.push(c0);
    } else {
        let c_in = land(DVec2::new(x0, y_land + inset));
        out.push(c_in);
        push_segment_posts(out, c_in, c0, s.going, z_land, riser, embed, false);
        let c1 = land(DVec2::new(s_sign * (hw - inset), y_f1));
        push_segment_posts(out, c0, c1, s.going, z_land, riser, embed, false);
    }

    let a1 = flight_node(DVec2::new(s_sign * (hw + d_in), y_f1), z_land, d_in, rest, s.going, riser, embed);
    let b1 = flight_node(DVec2::new(s_sign * (hw + len1 - d_in), y_f1), z_land, len1 - d_in, rest, s.going, riser, embed);
    out.push(a1);
    push_segment_posts(out, a1, b1, s.going, z_land, riser, embed, true);
}

fn back_polyline(s: &Stairs, side: f64, hw: f64, inset: f64, embed: f64, d_in: f64, out: &mut Vec<Node>) {
    let (first, riser) = ((s.steps - 1) / 2, s.riser());
    let rest = s.steps - 2 - first;
    let (y_land, z_land) = (first as f64 * s.going, (first + 1) as f64 * riser);
    let len1 = rest as f64 * s.going;
    let across = s.w + GAP;
    let s_sign = if s.shape == StairShape::BackLeft { -1.0 } else { 1.0 };
    let x0 = side * (hw - inset);
    let land = |xy: DVec2| Node { xy, z_base: (z_land - embed).max(0.0), z_surf: z_land };

    let a0 = flight_node(DVec2::new(x0, d_in), 0.0, d_in, first, s.going, riser, embed);
    let b0 = flight_node(DVec2::new(x0, y_land - d_in), 0.0, y_land - d_in, first, s.going, riser, embed);
    out.push(a0);
    push_segment_posts(out, a0, b0, s.going, 0.0, riser, embed, true);

    let inner = side * s_sign > 0.0;
    let (y_turn, x1) = if inner {
        (y_land + inset, s_sign * (across - hw + inset))
    } else {
        (y_land + s.w - inset, s_sign * (across + hw - inset))
    };
    let c0 = land(DVec2::new(x0, y_turn));
    let c1 = land(DVec2::new(x1, y_turn));
    if inner {
        out.push(c0);
        push_segment_posts(out, c0, c1, s.going, z_land, riser, embed, false);
    } else {
        let c_in = land(DVec2::new(x0, y_land + inset));
        let c_out = land(DVec2::new(x1, y_land + inset));
        out.push(c_in);
        push_segment_posts(out, c_in, c0, s.going, z_land, riser, embed, false);
        push_segment_posts(out, c0, c1, s.going, z_land, riser, embed, false);
        push_segment_posts(out, c1, c_out, s.going, z_land, riser, embed, false);
    }

    let a1 = flight_node(DVec2::new(x1, y_land - d_in), z_land, d_in, rest, s.going, riser, embed);
    let b1 = flight_node(DVec2::new(x1, y_land - len1 + d_in), z_land, len1 - d_in, rest, s.going, riser, embed);
    out.push(a1);
    push_segment_posts(out, a1, b1, s.going, z_land, riser, embed, true);
}

fn bar_operand(a: Node, b: Node, z_off_top: f64, width: f64, height: f64) -> Option<Operand> {
    let v = b.xy - a.xy;
    let len = v.length();
    if len <= 1.0 || height <= 1.0 || width <= 1.0 {
        return None;
    }
    let u = v / len;
    let side = DVec2::new(u.y, -u.x);
    let (za1, zb1) = (a.z_surf + z_off_top, b.z_surf + z_off_top);
    let pts = [[0.0, za1 - height], [len, zb1 - height], [len, zb1], [0.0, za1]];
    let point = [len * 0.5, (za1 + zb1) * 0.5 - height * 0.5];
    let profile = ProfileRef { entities: closed_lines("hr", &pts), point };
    let origin = (a.xy - side * (width * 0.5)).extend(0.0);
    let m = DMat4::from_cols(u.extend(0.0).extend(0.0), DVec4::Z, side.extend(0.0).extend(0.0), origin.extend(1.0));
    Some(operand(Geom::Extrude { profile, dist: width, draft: 0.0 }, m))
}

pub(super) fn railing_parts(s: &Stairs) -> Vec<Operand> {
    let sides: &[f64] = match s.rail {
        RailSide::None => return Vec::new(),
        RailSide::Left => &[-1.0],
        RailSide::Right => &[1.0],
        RailSide::Both => &[-1.0, 1.0],
    };
    let pw = post_width(s.w);
    let bar_w = (pw - 4.0).max(10.0);
    let bar_h = pw.clamp(16.0, 40.0);
    let mid_w = (pw * 0.5).clamp(10.0, 20.0);
    let mut parts = Vec::new();
    for &side in sides {
        let nodes = side_polyline(s, side);
        for n in &nodes {
            let h = (n.z_surf + s.rail_h - n.z_base).max(10.0);
            let params = [("w", pw), ("d", pw), ("h", h)].map(|(k, v)| (k.to_owned(), v)).into();
            parts.push(operand(Geom::Prim { kind: PrimKind::Box, params }, DMat4::from_translation(n.xy.extend(n.z_base))));
        }
        for pair in nodes.windows(2) {
            if let Some(top) = bar_operand(pair[0], pair[1], s.rail_h - 2.0, bar_w, bar_h) {
                parts.push(top);
            }
            if s.rail_h >= 400.0
                && let Some(mid) = bar_operand(pair[0], pair[1], s.rail_h * 0.5 + mid_w * 0.5, mid_w, mid_w)
            {
                parts.push(mid);
            }
        }
    }
    parts
}
