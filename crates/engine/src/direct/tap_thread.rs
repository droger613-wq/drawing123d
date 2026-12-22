//! 內螺紋牙溝刀具的判斷與分段。

use super::*;

/// 子樹裡有沒有內螺紋牙溝刀具（Thread prim profile=2）。
pub(super) fn geom_has_internal_thread(g: &Geom) -> bool {
    match g {
        Geom::Prim { kind, params } => {
            *kind == geom::PrimKind::Thread
                && matches!(params.get("profile"), Some(&2.0) | Some(&3.0))
        }
        Geom::Bool { groups, .. } => groups
            .iter()
            .flatten()
            .any(|o| geom_has_internal_thread(&o.geom)),
        Geom::FaceExtrude { base, .. }
        | Geom::Fillet { base, .. }
        | Geom::Chamfer { base, .. }
        | Geom::EdgeTweak { base, .. }
        | Geom::Shell { base, .. } => geom_has_internal_thread(base),
        _ => false,
    }
}

/// 子樹裡內螺紋牙溝刀具的最大圈數（h / pitch；沒有牙刀回 0）。
pub(super) fn geom_internal_thread_turns(g: &Geom) -> f64 {
    match g {
        Geom::Prim { kind, params }
            if *kind == geom::PrimKind::Thread
                && matches!(params.get("profile"), Some(&2.0) | Some(&3.0)) =>
        {
            let h = params.get("h").copied().unwrap_or(0.0);
            let pitch = params.get("pitch").copied().unwrap_or(0.0);
            if pitch > 0.0 && h > 0.0 {
                h / pitch
            } else {
                0.0
            }
        }
        Geom::Bool { groups, .. } => groups
            .iter()
            .flatten()
            .map(|o| geom_internal_thread_turns(&o.geom))
            .fold(0.0, f64::max),
        Geom::FaceExtrude { base, .. }
        | Geom::Fillet { base, .. }
        | Geom::Chamfer { base, .. }
        | Geom::EdgeTweak { base, .. }
        | Geom::Shell { base, .. } => geom_internal_thread_turns(base),
        _ => 0.0,
    }
}

/// 可分段的長牙刀資訊：頂層內螺紋 Thread prim 且圈數 > 40 時
/// 回傳（小徑半徑, 牙長），否則 None。
pub(super) fn long_thread_info(g: &Geom) -> Option<(f64, f64)> {
    let Geom::Prim { kind, params } = g else {
        return None;
    };
    if *kind != geom::PrimKind::Thread || !matches!(params.get("profile"), Some(&2.0) | Some(&3.0))
    {
        return None;
    }
    let pitch = params.get("pitch").copied().unwrap_or(0.0);
    let h = params.get("h").copied().unwrap_or(0.0);
    let minor_r = params.get("d").copied().unwrap_or(0.0) / 2.0
        - params.get("clearance").copied().unwrap_or(0.0);
    (pitch > 0.0 && h > 40.0 * pitch).then_some((minor_r, h))
}

/// 同軸底孔補切圓柱平移：與某支長牙刀同矩陣、半徑＝小徑半徑
/// 的圓柱，牙長內的部份已被牙刀芯部涵蓋，只保留牙刀末端之後
/// 的部份（起點沿局部 +Z 平移牙長、長度扣牙長），幾何等價但
/// 圓柱面不再與牙刀芯部孔壁全長重合。全在牙長內回 Some(None)
/// 表示整支略過；不是這種圓柱回 None 維持原樣。
pub(super) fn shifted_tap(
    g: &Geom,
    m: &[f64; 16],
    threads: &[([f64; 16], f64, f64)],
) -> Option<Option<(Geom, [f64; 16])>> {
    let Geom::Prim { kind, params } = g else {
        return None;
    };
    if *kind != geom::PrimKind::Cylinder {
        return None;
    }
    let r = params.get("r").copied()?;
    let h = params.get("h").copied()?;
    let &(_, _, thread_h) = threads.iter().find(|(tm, minor_r, _)| {
        (r - minor_r).abs() < 1e-6 && tm.iter().zip(m.iter()).all(|(a, b)| (a - b).abs() < 1e-9)
    })?;
    if h <= thread_h + 1e-9 {
        return Some(None);
    }
    let mut p = params.clone();
    p.insert("h".into(), h - thread_h);
    let mut sm = *m;
    sm[12] += thread_h * m[8];
    sm[13] += thread_h * m[9];
    sm[14] += thread_h * m[10];
    Some(Some((
        Geom::Prim {
            kind: *kind,
            params: p,
        },
        sm,
    )))
}

/// 長牙型刀具分段：頂層內螺紋 Thread prim 且圈數 > 40 時，切成
/// 每段 32 圈、恰好相接不重疊的段刀具。段界偏移是整數螺距，
/// 螺旋牙溝相位與原刀具完全連續、段端面截形相同；每段的掃
/// 掠／聯集／裁切都在已驗證的短牙範圍內。不重疊是刻意的：
/// 重疊段的螺旋面會與已切出的孔壁重合而損壞 OCCT 布林結果
/// （見 build_bool_geom）。回傳 (段幾何, 段矩陣＝原矩陣∘沿刀
/// 具局部 +Z 平移段偏移)。不符合分段條件回 None。
pub(super) fn thread_cutter_segments(g: &Geom, m: &[f64; 16]) -> Option<Vec<(Geom, [f64; 16])>> {
    let Geom::Prim { kind, params } = g else {
        return None;
    };
    if *kind != geom::PrimKind::Thread || !matches!(params.get("profile"), Some(&2.0) | Some(&3.0))
    {
        return None;
    }
    let pitch = params.get("pitch").copied().unwrap_or(0.0);
    let h = params.get("h").copied().unwrap_or(0.0);
    if pitch <= 0.0 || h <= 40.0 * pitch {
        return None;
    }
    let seg = 32.0 * pitch;
    let mut out = Vec::new();
    let mut offset = 0.0;
    while offset < h - 1e-9 {
        let len = seg.min(h - offset);
        let mut p = params.clone();
        p.insert("h".into(), len);
        let mut sm = *m;
        sm[12] += offset * m[8];
        sm[13] += offset * m[9];
        sm[14] += offset * m[10];
        out.push((
            Geom::Prim {
                kind: *kind,
                params: p,
            },
            sm,
        ));
        if offset + len >= h - 1e-9 {
            break;
        }
        offset += seg;
    }
    (out.len() > 1).then_some(out)
}
