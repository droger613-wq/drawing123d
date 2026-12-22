//! 各種約束的投影：每次把一條約束推向成立。

use super::*;

/// 投一條約束，回傳這條約束投影前後的殘差（0 表示已滿足或不適用）。
/// 參照遺失 / 型別不合時把約束 id 記進 `failed`，回傳 0，不中斷其他約束。
/// 一條約束的投影分派：每種約束一個 project_* helper，殘差與
/// failed 記錄規則一致（參照遺失記 failed 回 0，不中斷其他約束）；
/// 釘住點（pin）的處理在各 helper 內，見 solve_pinned。
pub(super) fn project(
    ents: &mut [SketchEntity],
    c: &SketchConstraint,
    failed: &mut Vec<String>,
    pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    match c {
        SketchConstraint::Coincident { a, b, .. } => {
            project_coincident(ents, a, b, failed, c, pin)
        }
        SketchConstraint::Horizontal { line, .. } => {
            project_horizontal(ents, line, failed, c, pin)
        }
        SketchConstraint::Vertical { line, .. } => {
            project_vertical(ents, line, failed, c, pin)
        }
        SketchConstraint::Parallel { a, b, .. } => rotate_line_to(ents, a, b, 0.0, failed, c),
        SketchConstraint::Perpendicular { a, b, .. } => {
            rotate_line_to(ents, a, b, std::f64::consts::FRAC_PI_2, failed, c)
        }
        SketchConstraint::Tangent { a, b, .. } => project_tangent(ents, a, b, failed, c),
        SketchConstraint::Equal { a, b, .. } => project_equal(ents, a, b, failed, c),
        SketchConstraint::PointOnLine { point, line, .. } => {
            project_point_on_line(ents, point, line, failed, c, pin)
        }
        SketchConstraint::Distance { a, b, value, axis, .. } if !axis.is_aligned() => {
            project_distance_axis(ents, a, b, *value, *axis, failed, c, pin)
        }
        SketchConstraint::Distance { a, b, value, .. } => {
            project_distance(ents, a, b, *value, failed, c, pin)
        }
        SketchConstraint::Angle { a, b, value, .. } => {
            project_angle(ents, a, b, *value, failed, c)
        }
        SketchConstraint::Radius { circle, value, .. } => {
            project_radius(ents, circle, *value, failed, c)
        }
    }
}

pub(super) fn project_coincident(
    ents: &mut [SketchEntity], a: &PointRef, b: &PointRef,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let (Some(pa), Some(pb)) = (get_point(ents, a), get_point(ents, b)) else {
        return fail(failed);
    };
    let err = dist2(pa, pb);
    if err < TOL {
        return 0.0;
    }
    if let Some(pos) = pin_pos.filter(|_| is_pinned(a) || is_pinned(b)) {
        // 有一端被釘（拖端點）：兩點都直接到釘住位置，不取中點，
        // 被拖的角落才不會 lag 在目標後面。
        let ok_a = set_point_by_ref(ents, a, pos);
        let ok_b = set_point_by_ref(ents, b, pos);
        if !(ok_a && ok_b) {
            return fail(failed);
        }
        return err;
    }
    // 兩點拉到中點，各讓一半，避免一邊被釘死、另一邊亂跑。
    let mid = mul2(add2(pa, pb), 0.5);
    let ok_a = set_point_by_ref(ents, a, mid);
    let ok_b = set_point_by_ref(ents, b, mid);
    if !(ok_a && ok_b) {
        return fail(failed);
    }
    err
}

pub(super) fn project_horizontal(
    ents: &mut [SketchEntity], line: &str,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let Some(e) = find_mut(ents, line) else { return fail(failed) };
    let Some((a, b)) = line_of(e) else { return fail(failed) };
    let err = (b[1] - a[1]).abs();
    if err < TOL {
        return 0.0;
    }
    // 有一端被釘：整條線的 y 對齊釘住位置，不取平均（拖角落不 lag）。
    let start_ref = PointRef { entity: line.to_owned(), point: EndPoint::Start };
    let end_ref = PointRef { entity: line.to_owned(), point: EndPoint::End };
    let y = match pin_pos.filter(|_| is_pinned(&start_ref) || is_pinned(&end_ref)) {
        Some(pos) => pos[1],
        None => 0.5 * (a[1] + b[1]),
    };
    if let SketchEntity::Line { a, b, .. } = e {
        a[1] = y;
        b[1] = y;
    }
    err
}

pub(super) fn project_vertical(
    ents: &mut [SketchEntity], line: &str,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let Some(e) = find_mut(ents, line) else { return fail(failed) };
    let Some((a, b)) = line_of(e) else { return fail(failed) };
    let err = (b[0] - a[0]).abs();
    if err < TOL {
        return 0.0;
    }
    // 有一端被釘：整條線的 x 對齊釘住位置，不取平均（拖角落不 lag）。
    let start_ref = PointRef { entity: line.to_owned(), point: EndPoint::Start };
    let end_ref = PointRef { entity: line.to_owned(), point: EndPoint::End };
    let x = match pin_pos.filter(|_| is_pinned(&start_ref) || is_pinned(&end_ref)) {
        Some(pos) => pos[0],
        None => 0.5 * (a[0] + b[0]),
    };
    if let SketchEntity::Line { a, b, .. } = e {
        a[0] = x;
        b[0] = x;
    }
    err
}

pub(super) fn project_tangent(
    ents: &mut [SketchEntity], a: &str, b: &str,
    failed: &mut Vec<String>, c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    // 直線切圓：把圓心移到「到直線距離 = r」的位置（沿法線推）。
    // 圓切圓：把第二圓圓心移到「兩圓心距 = r1 + r2」（外切）。
    // a / b 誰是線誰是圓都行，先正規化順序再算；Arc 也算 circle_of，
    // 所以弧切線反過來寫一樣要能解。
    let (Some(ea), Some(eb)) = (find(ents, a).cloned(), find(ents, b).cloned()) else {
        return fail(failed);
    };
    // (線, 圓, 圓的 id)：兩種順序都支援。
    let line_circle: Option<((Vec2, Vec2), (Vec2, f64), &str)> =
        match (line_of(&ea), circle_of(&eb)) {
            (Some(l), Some(c)) => Some((l, c, b)),
            _ => match (line_of(&eb), circle_of(&ea)) {
                (Some(l), Some(c)) => Some((l, c, a)),
                _ => None,
            },
        };
    if let Some(((p, q), (cc, r), circle_id)) = line_circle {
        if len2(sub2(q, p)) < 1e-12 {
            return fail(failed); // 零長線沒有法線方向，先擋掉
        }
        let n = line_normal(p, q);
        // 有號距離：`dist_point_to_line` 回傳 abs() 無號距離，直接拿它
        // 乘法線方向會在圓心位於法線反側時越推越近（一半機率錯）。
        let s = dot2(sub2(cc, p), n); // +n 側為正
        let err = (s.abs() - r).abs();
        if err < TOL {
            return 0.0;
        }
        // s == 0（圓心正好在線上）時 signum() 是 0，推不動、永遠不收斂，
        // 所以方向用 s >= 0 判，不要用 signum()。
        let dir = if s >= 0.0 { 1.0 } else { -1.0 };
        let delta = dir * (r - s.abs()); // 往正確那側推到 |s| = r
        let target = add2(cc, mul2(n, delta));
        move_center(ents, circle_id, target);
        return err;
    }
    match (circle_of(&ea), circle_of(&eb)) {
        (Some((c1, r1)), Some((c2, r2))) => {
            let d = dist2(c1, c2);
            let err = (d - (r1 + r2)).abs();
            if err < TOL || d < 1e-12 {
                return if d < 1e-12 { fail(failed) } else { 0.0 };
            }
            let dir = mul2(sub2(c2, c1), 1.0 / d);
            move_center(ents, b, add2(c1, mul2(dir, r1 + r2)));
            err
        }
        _ => fail(failed),
    }
}

pub(super) fn project_equal(
    ents: &mut [SketchEntity], a: &str, b: &str,
    failed: &mut Vec<String>, c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let (Some(ea), Some(eb)) = (find(ents, a).cloned(), find(ents, b).cloned()) else {
        return fail(failed);
    };
    match (line_of(&ea), line_of(&eb)) {
        (Some((p, q)), Some((_, _))) => {
            // 只動 b 線：a 是使用者剛畫好的錨點，b 跟著 a 的長度走（設計取捨，見檔頭）。
            let target = dist2(p, q);
            // a 線零長時 target = 0，b 會先被縮成一點才進 failed；先擋掉。
            if target < 1e-12 {
                return fail(failed);
            }
            scale_line_to(ents, b, target, failed, c)
        }
        _ => match (circle_of(&ea), circle_of(&eb)) {
            (Some((_, r1)), Some(_)) => {
                // 只動 b 圓：a 是錨點，b 的半徑跟著 a 走（設計取捨，見檔頭）。
                let Some(e) = find_mut(ents, b) else { return fail(failed) };
                let err = match e {
                    SketchEntity::Circle { r, .. } => (*r - r1).abs(),
                    SketchEntity::Arc { r, .. } => (*r - r1).abs(),
                    _ => return fail(failed),
                };
                match e {
                    SketchEntity::Circle { r, .. } => *r = r1,
                    SketchEntity::Arc { r, .. } => *r = r1,
                    _ => {}
                }
                err
            }
            _ => fail(failed),
        },
    }
}

pub(super) fn project_point_on_line(
    ents: &mut [SketchEntity], point: &PointRef, line: &str,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let (Some(p), Some(e)) = (get_point(ents, point), find(ents, line).cloned()) else {
        return fail(failed);
    };
    let Some((a, b)) = line_of(&e) else { return fail(failed) };
    let q = closest_on_seg(p, a, b);
    let err = dist2(p, q);
    if err < TOL {
        return 0.0;
    }
    if is_pinned(point) {
        // 點被釘住不能拉回線上：回報殘差，讓求解不收斂、rollback，
        // 不要把被拖的點從使用者手上扯走。
        return err;
    }
    if !set_point_by_ref(ents, point, q) {
        return fail(failed);
    }
    err
}

pub(super) fn project_distance_axis(
    ents: &mut [SketchEntity], a: &PointRef, b: &PointRef, value: f64, axis: DimAxis,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    if value <= 0.0 {
        return fail(failed);
    }
    let (Some(pa), Some(pb)) = (get_point(ents, a), get_point(ents, b)) else {
        return fail(failed);
    };
    // 水平／垂直距：只沿那個軸移動，另一軸不動；方向沿用目前的正負號
    // （剛好重疊時往正方向推）。
    let k = if axis == DimAxis::Horizontal { 0 } else { 1 };
    let d = pb[k] - pa[k];
    let err = (d.abs() - value).abs();
    if err < TOL {
        return 0.0;
    }
    let sign = if d < 0.0 { -1.0 } else { 1.0 };
    let ok = if is_pinned(b) && !is_pinned(a) {
        let mut q = pa;
        q[k] = pb[k] - sign * value;
        set_point_by_ref(ents, a, q)
    } else {
        let mut q = pb;
        q[k] = pa[k] + sign * value;
        set_point_by_ref(ents, b, q)
    };
    if !ok {
        return fail(failed);
    }
    err
}

pub(super) fn project_distance(
    ents: &mut [SketchEntity], a: &PointRef, b: &PointRef, value: f64,
    failed: &mut Vec<String>, c: &SketchConstraint, pin: Option<&(Vec<PointRef>, Vec2)>,
) -> f64 {
    let is_pinned = |r: &PointRef| pin.is_some_and(|(held, _)| held.contains(r));
    let pin_pos = pin.map(|(_, pos)| *pos);
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    if value <= 0.0 {
        return fail(failed); // 距離 <= 0 沒有意義，直接擋掉，不要反向推 b 點
    }
    let (Some(pa), Some(pb)) = (get_point(ents, a), get_point(ents, b)) else {
        return fail(failed);
    };
    let d = dist2(pa, pb);
    let err = (d - value).abs();
    if err < TOL || d < 1e-12 {
        return if d < 1e-12 { fail(failed) } else { 0.0 };
    }
    // 只動 b 點：a 是使用者剛畫好的錨點，b 跟著尺寸走。
    // 例外：b 被釘（正在拖 b）時改動 a，不然被拖的點會被尺寸扯回去。
    let dir = mul2(sub2(pb, pa), 1.0 / d);
    let ok = if is_pinned(b) && !is_pinned(a) {
        set_point_by_ref(ents, a, sub2(pb, mul2(dir, value)))
    } else {
        set_point_by_ref(ents, b, add2(pa, mul2(dir, value)))
    };
    if !ok {
        return fail(failed);
    }
    err
}

pub(super) fn project_angle(
    ents: &mut [SketchEntity], a: &str, b: &str, value: f64,
    failed: &mut Vec<String>, c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    // 角度內部是弧度 0..PI；超出範圍永遠對不上，直接擋掉，不要白跑到迭代上限。
    if value < 0.0 || value > std::f64::consts::PI {
        return fail(failed);
    }
    rotate_line_to(ents, a, b, value, failed, c)
}

pub(super) fn project_radius(
    ents: &mut [SketchEntity], circle: &str, value: f64,
    failed: &mut Vec<String>, c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    if value <= 0.0 {
        return fail(failed); // 負半徑 / 零半徑直接擋掉，`UpdateDimension` 那邊也要擋一次
    }
    let Some(e) = find_mut(ents, circle) else { return fail(failed) };
    let err = match e {
        SketchEntity::Circle { r, .. } => (*r - value).abs(),
        SketchEntity::Arc { r, .. } => (*r - value).abs(),
        _ => return fail(failed),
    };
    if err < TOL {
        return 0.0;
    }
    match e {
        SketchEntity::Circle { r, .. } => *r = value,
        SketchEntity::Arc { r, .. } => *r = value,
        _ => {}
    }
    err
}

pub(super) fn get_point(ents: &[SketchEntity], r: &PointRef) -> Option<Vec2> {
    find(ents, &r.entity).and_then(|e| point_of(e, r.point))
}

pub(super) fn set_point_by_ref(ents: &mut [SketchEntity], r: &PointRef, v: Vec2) -> bool {
    match find_mut(ents, &r.entity) {
        Some(e) => set_point(e, r.point, v),
        None => false,
    }
}

pub(super) fn move_center(ents: &mut [SketchEntity], id: &str, v: Vec2) {
    if let Some(e) = find_mut(ents, id) {
        match e {
            SketchEntity::Circle { c, .. } => *c = v,
            SketchEntity::Arc { c, .. } => *c = v,
            _ => {}
        }
    }
}

/// 把 b 線繞自己的中點轉到「與 a 線夾 `delta` 角」。平行 delta=0，
/// 垂直 delta=PI/2，Angle 約束直接帶使用者輸入的角度。
/// 繞中點轉、長度不變，是刻意選的簡化：Angle 不處理兩線交點，
/// 夠用、好預測；要交點旋轉以後再換。
pub(super) fn rotate_line_to(
    ents: &mut [SketchEntity],
    a: &str,
    b: &str,
    delta: f64,
    failed: &mut Vec<String>,
    c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let (Some(ea), Some(eb)) = (find(ents, a).cloned(), find(ents, b).cloned()) else {
        return fail(failed);
    };
    let (Some((p1, q1)), Some((p2, q2))) = (line_of(&ea), line_of(&eb)) else {
        return fail(failed);
    };
    // 零長保護：repo 的 `norm2([0,0])` 回傳 `[1.0, 0.0]` 而不是 NaN，
    // 零長線在這裡會被靜悄悄當成朝東的線：平行誤判成已收斂、垂直永遠解不收斂。
    // 所以先擋掉，不要依賴 `norm2` 的 fallback。
    let v1 = sub2(q1, p1);
    let v2 = sub2(q2, p2);
    if len2(v1) < 1e-12 || len2(v2) < 1e-12 {
        return fail(failed);
    }
    let d1 = norm2(v1);
    let d2 = norm2(v2);
    // 目前夾角（0..PI），與目標 delta 比。
    let cos = dot2(d1, d2).clamp(-1.0, 1.0);
    let cur = cos.acos();
    let err = (cur - delta).abs();
    if err < TOL {
        return 0.0;
    }
    let target_ang = (q1[1] - p1[1]).atan2(q1[0] - p1[0]) + delta;
    let mid = mul2(add2(p2, q2), 0.5);
    let half = mul2(sub2(q2, p2), 0.5);
    let len = len2(half);
    let dir = [target_ang.cos(), target_ang.sin()];
    let Some(e) = find_mut(ents, b) else { return fail(failed) };
    if let SketchEntity::Line { a, b, .. } = e {
        *a = sub2(mid, mul2(dir, len));
        *b = add2(mid, mul2(dir, len));
    }
    err
}

/// b 線以中點為準縮放到 `target` 長。
/// 只動 b 線：a 是使用者剛畫好的錨點，b 跟著 a 的長度走（設計取捨，不是 bug，
/// 見檔頭說明）；缺點是 a 錯了全部由 b 吸收。
pub(super) fn scale_line_to(
    ents: &mut [SketchEntity],
    b: &str,
    target: f64,
    failed: &mut Vec<String>,
    c: &SketchConstraint,
) -> f64 {
    let fail = |failed: &mut Vec<String>| {
        let id = c.id().to_string();
        if !failed.contains(&id) {
            failed.push(id);
        }
        0.0
    };
    let Some(e) = find(ents, b).cloned() else { return fail(failed) };
    let Some((p, q)) = line_of(&e) else { return fail(failed) };
    let cur = dist2(p, q);
    let err = (cur - target).abs();
    if err < TOL || cur < 1e-12 {
        return if cur < 1e-12 { fail(failed) } else { 0.0 };
    }
    let mid = mul2(add2(p, q), 0.5);
    let half = mul2(sub2(q, p), target / (2.0 * cur));
    let Some(e) = find_mut(ents, b) else { return fail(failed) };
    if let SketchEntity::Line { a, b, .. } = e {
        *a = sub2(mid, half);
        *b = add2(mid, half);
    }
    err
}

pub(super) fn line_normal(p: Vec2, q: Vec2) -> Vec2 {
    // 注意：呼叫端要先擋零長線。`norm2([0,0])` 回傳 `[1.0, 0.0]`，
    // 零長線在這裡會拿到一個假的法線方向，不會炸、只會靜悄悄算錯。
    let d = norm2(sub2(q, p));
    [-d[1], d[0]]
}

pub(super) fn closest_on_seg(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = sub2(b, a);
    let l2 = dot2(ab, ab);
    if l2 < 1e-18 {
        return a;
    }
    let t = (dot2(sub2(p, a), ab) / l2).clamp(0.0, 1.0);
    add2(a, mul2(ab, t))
}
