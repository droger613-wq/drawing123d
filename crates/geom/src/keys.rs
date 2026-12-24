//! 穩定快取鍵與雜湊（與 V16 相容）。

use crate::{sketch, BoolOp, Geom, SketchEntity};

fn round9(v: f64) -> f64 {
    (v * 1e9).round() / 1e9
}

fn fmt_num(v: f64) -> String {
    let r = round9(v);
    if r == 0.0 {
        "0".to_owned()
    } else {
        format!("{r}")
    }
}

/// 與 V16 geomKey.ts 相容的穩定快取鍵（相同幾何會共用網格與 GPU 幾何緩衝）。
pub fn geom_key(g: &Geom) -> String {
    let base = plain_key(g);
    let native = matches!(
        g,
        Geom::FaceExtrude {
            native_ids: true,
            ..
        } | Geom::Fillet {
            native_ids: true,
            ..
        } | Geom::Chamfer {
            native_ids: true,
            ..
        } | Geom::EdgeTweak {
            native_ids: true,
            ..
        } | Geom::Shell {
            native_ids: true,
            ..
        }
    );
    if native { format!("{base}#n") } else { base }
}

fn plain_key(g: &Geom) -> String {
    match g {
        Geom::Prim { kind, params } => {
            let kstr = serde_json::to_value(kind)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let parts: Vec<String> = params
                .iter()
                .map(|(k, v)| format!("{k}={}", fmt_num(*v)))
                .collect();
            format!("{kstr}({})", parts.join(","))
        }
        Geom::Bool { op, groups } => {
            let op_s = match op {
                BoolOp::Union => "union",
                BoolOp::Cut => "cut",
                BoolOp::Common => "common",
            };
            let gs: Vec<String> = groups
                .iter()
                .map(|grp| {
                    grp.iter()
                        .map(|o| {
                            let ms: Vec<String> = o.m.iter().map(|x| fmt_num(*x)).collect();
                            format!("{}@{}", geom_key(&o.geom), ms.join(" "))
                        })
                        .collect::<Vec<_>>()
                        .join(";")
                })
                .collect();
            format!("{op_s}[{}]", gs.join("|"))
        }
        Geom::Imported { hash, part, .. } => match part {
            Some(p) => format!("step({hash}#p{p})"),
            None => format!("step({hash})"),
        },
        Geom::Mesh { hash, .. } => format!("mesh({hash})"),
        Geom::TextExtrude {
            hash, dist, embed, ..
        } => {
            format!(
                "textExtrude({hash};{};{})",
                fmt_num(*dist),
                fmt_num(embed.unwrap_or(0.0))
            )
        }
        Geom::Nurbs { hash, capped, .. } => format!("nurbs({hash};{capped})"),
        Geom::FaceExtrude {
            base,
            face,
            dist,
            draft,
            outward,
            ..
        } => {
            format!(
                "pushpull({};{};{};{}{})",
                geom_key(base),
                face,
                fmt_num(*dist),
                fmt_num(*draft),
                if *outward { ";o" } else { "" }
            )
        }
        Geom::Fillet { base, edges, r, .. } => {
            let es: Vec<String> = edges.iter().map(ToString::to_string).collect();
            format!(
                "fillet({};{};{})",
                geom_key(base),
                es.join(","),
                fmt_num(*r)
            )
        }
        Geom::Chamfer { base, edges, d, .. } => {
            let es: Vec<String> = edges.iter().map(ToString::to_string).collect();
            format!(
                "chamfer({};{};{})",
                geom_key(base),
                es.join(","),
                fmt_num(*d)
            )
        }
        Geom::EdgeTweak {
            base,
            edges,
            points,
            delta,
            ..
        } => {
            let es: Vec<String> = edges.iter().map(ToString::to_string).collect();
            let pts = if points.is_empty() {
                String::new()
            } else {
                let ps: Vec<String> = points
                    .iter()
                    .map(|p| p.iter().map(|x| fmt_num(*x)).collect::<Vec<_>>().join(","))
                    .collect();
                format!(";p={}", ps.join("|"))
            };
            let ds: Vec<String> = delta.iter().map(|x| fmt_num(*x)).collect();
            format!(
                "edgeTweak({};{}{pts};{})",
                geom_key(base),
                es.join(","),
                ds.join(",")
            )
        }
        Geom::Shell {
            base,
            faces,
            t,
            dir,
            ..
        } => {
            let fs: Vec<String> = faces.iter().map(ToString::to_string).collect();
            format!(
                "shell({};{};{};{})",
                geom_key(base),
                fs.join(","),
                fmt_num(*t),
                dir.as_deref().unwrap_or("in")
            )
        }
        Geom::Extrude {
            profile,
            dist,
            draft,
        } => {
            format!(
                "extrude({};{},{};{};{})",
                sketch_entities_sig(&profile.entities),
                fmt_num(profile.point[0]),
                fmt_num(profile.point[1]),
                fmt_num(*dist),
                fmt_num(*draft)
            )
        }
        Geom::Revolve {
            profile,
            axis,
            angle,
        } => {
            format!(
                "revolve({};{},{};{};{};{})",
                sketch_entities_sig(&profile.entities),
                fmt_num(profile.point[0]),
                fmt_num(profile.point[1]),
                axis.p
                    .iter()
                    .map(|v| fmt_num(*v))
                    .collect::<Vec<_>>()
                    .join(","),
                axis.d
                    .iter()
                    .map(|v| fmt_num(*v))
                    .collect::<Vec<_>>()
                    .join(","),
                fmt_num(*angle)
            )
        }
    }
}

/// 依草圖圖元幾何建立穩定快取鍵（忽略圖元 `id`）。
pub fn sketch_entities_sig(entities: &[SketchEntity]) -> String {
    entities
        .iter()
        .map(|e| sketch::entity_stable_sig(e, &fmt_num))
        .collect::<Vec<_>>()
        .join("|")
}

/// FNV-1a 雜湊（與 V16 hashText 一致）。
pub fn hash_bytes(bytes: &[u8]) -> String {
    let mut h1: u32 = 0x811c_9dc5;
    let mut h2: u32 = 0x0100_0193;
    for &b in bytes {
        h1 = (h1 ^ b as u32).wrapping_mul(1677_7619);
        h2 = (h2 ^ b as u32).wrapping_mul(2246_822519);
    }
    format!("{h1:08x}{h2:08x}{:x}", bytes.len())
}

pub fn hash_text(s: &str) -> String {
    hash_bytes(s.as_bytes())
}
