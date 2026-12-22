//! sketch_constraints 的測試（自 sketch_constraints.rs 搬出）。

use super::*;

fn line(id: &str, a: Vec2, b: Vec2) -> SketchEntity {
    SketchEntity::Line { id: id.to_string(), a, b }
}

fn rect_with_coincidents() -> (Vec<SketchEntity>, Vec<SketchConstraint>) {
    // rect_entities（sketch.rs）產生的 4 條線，再補 4 個 Coincident。
    let ents = vec![
        line("e_1", [0.0, 0.0], [10.0, 0.0]),
        line("e_2", [10.0, 0.0], [10.0, 5.0]),
        line("e_3", [10.0, 5.0], [0.0, 5.0]),
        line("e_4", [0.0, 5.0], [0.0, 0.0]),
    ];
    let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
    let cons = vec![
        SketchConstraint::Coincident {
            enabled: true,
            id: "c_1".into(),
            a: pt("e_1", EndPoint::End),
            b: pt("e_2", EndPoint::Start),
        },
        SketchConstraint::Coincident {
            enabled: true,
            id: "c_2".into(),
            a: pt("e_2", EndPoint::End),
            b: pt("e_3", EndPoint::Start),
        },
        SketchConstraint::Coincident {
            enabled: true,
            id: "c_3".into(),
            a: pt("e_3", EndPoint::End),
            b: pt("e_4", EndPoint::Start),
        },
        SketchConstraint::Coincident {
            enabled: true,
            id: "c_4".into(),
            a: pt("e_4", EndPoint::End),
            b: pt("e_1", EndPoint::Start),
        },
        SketchConstraint::Horizontal { enabled: true, id: "c_5".into(), line: "e_1".into() },
        SketchConstraint::Horizontal { enabled: true, id: "c_6".into(), line: "e_3".into() },
        SketchConstraint::Vertical { enabled: true, id: "c_7".into(), line: "e_2".into() },
        SketchConstraint::Vertical { enabled: true, id: "c_8".into(), line: "e_4".into() },
    ];
    (ents, cons)
}

#[test]
fn rect_stays_closed_when_a_corner_moves() {
    // 案例 1：矩形加圓角孔的前半——先測矩形封閉。
    // 拖 e_1 的尾端，Coincident 要把 e_2 的起點一起帶走，矩形不斷開。
    let (mut ents, cons) = rect_with_coincidents();
    if let SketchEntity::Line { b, .. } = &mut ents[0] {
        *b = [12.0, 0.5];
    }
    let r = solve(&mut ents, &cons);
    assert!(r.converged, "max_error={}", r.max_error);
    assert!(r.failed.is_empty());
    // e_1 尾端 == e_2 起點（重合守住了）。
    let p1 = point_of(&ents[0], EndPoint::End).unwrap();
    let p2 = point_of(&ents[1], EndPoint::Start).unwrap();
    assert!(dist2(p1, p2) < 1e-6);
}

#[test]
fn rect_corner_drag_far_converges() {
    // 回歸測試：矩形閉環殘差每輪只減半，舊 MAX_ITER=20 時拖角到
    // (12,2) 第 20 輪殘差 2.7e-6 被誤判不收斂、rollback，拖曳凍結。
    // 拖到 (20,10)（斜拖 10x5mm）也要收斂、四角重合守住。
    let (mut ents, cons) = rect_with_coincidents();
    if let SketchEntity::Line { b, .. } = &mut ents[0] {
        *b = [20.0, 10.0];
    }
    let r = solve(&mut ents, &cons);
    assert!(r.converged, "max_error={} iterations={}", r.max_error, r.iterations);
    assert!(r.failed.is_empty());
    for (i, p) in [(0, EndPoint::End), (1, EndPoint::Start)] {
        let q = point_of(&ents[i], p).unwrap();
        assert!(dist2(q, [20.0, 10.0]) > 1.0, "沒 pin 時角落本來就會 lag，不該貼在目標上");
    }
    let p1 = point_of(&ents[0], EndPoint::End).unwrap();
    let p2 = point_of(&ents[1], EndPoint::Start).unwrap();
    assert!(dist2(p1, p2) < 1e-6, "四角重合沒守住");
}

#[test]
fn rect_corner_drag_pinned_reaches_target() {
    // pin 被拖點：角落要真的到目標位置（不 lag），夥伴點跟著到，
    // 矩形維持水平/垂直（e_1 水平 y=10、e_2 垂直 x=20）。
    let (mut ents, cons) = rect_with_coincidents();
    if let SketchEntity::Line { b, .. } = &mut ents[0] {
        *b = [20.0, 10.0];
    }
    let pinned = PointRef { entity: "e_1".into(), point: EndPoint::End };
    let r = solve_pinned(&mut ents, &cons, Some(&pinned));
    assert!(r.converged, "max_error={} iterations={}", r.max_error, r.iterations);
    assert!(r.failed.is_empty());
    let corner = point_of(&ents[0], EndPoint::End).unwrap();
    assert!(dist2(corner, [20.0, 10.0]) < 1e-6, "被拖角落沒到目標：{corner:?}");
    let partner = point_of(&ents[1], EndPoint::Start).unwrap();
    assert!(dist2(partner, [20.0, 10.0]) < 1e-6, "Coincident 夥伴沒跟到：{partner:?}");
    let (a1, b1) = line_of(&ents[0]).unwrap();
    assert!((a1[1] - 10.0).abs() < 1e-5 && (b1[1] - 10.0).abs() < 1e-5, "e_1 不水平");
    let (a2, b2) = line_of(&ents[1]).unwrap();
    assert!((a2[0] - 20.0).abs() < 1e-5 && (b2[0] - 20.0).abs() < 1e-5, "e_2 不垂直");
}

#[test]
fn disabled_constraint_does_not_solve() {
    // 停用 Horizontal 後，把線歪掉求解不該被拉平；重新啟用就拉回水平。
    let mut ents = vec![line("e_1", [0.0, 0.0], [10.0, 2.0])];
    let mut cons = vec![SketchConstraint::Horizontal { enabled: true, id: "c_1".into(), line: "e_1".into() }];
    cons[0].set_enabled(false);
    assert!(!cons[0].is_enabled());
    let r = solve(&mut ents, &cons);
    assert!(r.converged);
    let (_, b) = line_of(&ents[0]).unwrap();
    assert!((b[1] - 2.0).abs() < 1e-9, "停用的約束不該動圖元");
    cons[0].set_enabled(true);
    let r = solve(&mut ents, &cons);
    assert!(r.converged);
    let (a, b) = line_of(&ents[0]).unwrap();
    assert!((a[1] - b[1]).abs() < 1e-6, "重新啟用後要拉回水平");
}

#[test]
fn constraint_enabled_serde_compat() {
    // 舊 .d123 沒有 enabled 欄位 → 預設啟用；停用的寫得出去、讀得回來；
    // 啟用的不寫 enabled，檔案形狀跟以前一樣。
    let old: SketchConstraint =
        serde_json::from_str(r#"{"type":"horizontal","id":"c_1","line":"e_1"}"#).unwrap();
    assert!(old.is_enabled());
    let mut disabled = old.clone();
    disabled.set_enabled(false);
    let json = serde_json::to_string(&disabled).unwrap();
    assert!(json.contains(r#""enabled":false"#), "{json}");
    let back: SketchConstraint = serde_json::from_str(&json).unwrap();
    assert!(!back.is_enabled());
    let json_on = serde_json::to_string(&old).unwrap();
    assert!(!json_on.contains("enabled"), "{json_on}");
}

#[test]
fn reference_and_axis_serde_compat() {
    // 舊檔的距離沒有 reference／axis → 驅動、對齊；預設值不寫出去。
    let old: SketchConstraint = serde_json::from_str(
        r#"{"type":"distance","id":"d_1","a":{"entity":"e_1","point":"start"},"b":{"entity":"e_1","point":"end"},"value":10.0}"#,
    )
    .unwrap();
    assert!(old.is_driving() && !old.is_reference());
    let SketchConstraint::Distance { axis, .. } = &old else { panic!() };
    assert_eq!(*axis, DimAxis::Aligned);
    let json = serde_json::to_string(&old).unwrap();
    assert!(!json.contains("reference") && !json.contains("axis"), "{json}");

    let mut r = old.clone();
    assert!(r.set_reference(true));
    if let SketchConstraint::Distance { axis, .. } = &mut r {
        *axis = DimAxis::Vertical;
    }
    let json = serde_json::to_string(&r).unwrap();
    assert!(json.contains(r#""reference":true"#) && json.contains(r#""axis":"vertical""#), "{json}");
    let back: SketchConstraint = serde_json::from_str(&json).unwrap();
    assert_eq!(back, r);
    assert!(back.is_reference() && !back.is_driving());
}

#[test]
fn two_dimensions_sharing_an_endpoint_fall_back() {
    // 總寬 120 與右段 40 都拉右端點：投影法會來回拉扯，後備解法要解得出來。
    let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
    let mut ents = vec![line("e_1", [0.0, 0.0], [62.0, 0.0]), line("e_2", [62.0, 0.0], [120.0, 0.0])];
    let d = |id: &str, a, b, v| SketchConstraint::Distance {
        id: id.into(),
        a,
        b,
        value: v,
        enabled: true,
        reference: false,
        axis: DimAxis::Aligned,
    };
    let cons = vec![
        SketchConstraint::Coincident { enabled: true, id: "c_1".into(), a: pt("e_1", EndPoint::End), b: pt("e_2", EndPoint::Start) },
        SketchConstraint::Horizontal { enabled: true, id: "c_2".into(), line: "e_1".into() },
        SketchConstraint::Horizontal { enabled: true, id: "c_3".into(), line: "e_2".into() },
        d("d_total", pt("e_1", EndPoint::Start), pt("e_2", EndPoint::End), 120.0),
        d("d_right", pt("e_2", EndPoint::Start), pt("e_2", EndPoint::End), 40.0),
    ];
    let r = solve(&mut ents, &cons);
    assert!(r.converged, "{r:?}");
    assert!((measure(&ents, &cons[3]).unwrap() - 120.0).abs() < 1e-6);
    assert!((measure(&ents, &cons[4]).unwrap() - 40.0).abs() < 1e-6);
}

#[test]
fn reference_dimension_does_not_move_geometry() {
    let mut ents = vec![line("e_1", [0.0, 0.0], [10.0, 0.0])];
    let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
    let cons = vec![SketchConstraint::Distance {
        id: "d_1".into(),
        a: pt("e_1", EndPoint::Start),
        b: pt("e_1", EndPoint::End),
        value: 25.0,
        enabled: true,
        reference: true,
        axis: DimAxis::Aligned,
    }];
    let r = solve(&mut ents, &cons);
    assert!(r.failed.is_empty(), "{r:?}");
    let SketchEntity::Line { b, .. } = &ents[0] else { panic!() };
    assert_eq!(*b, [10.0, 0.0]);
    assert!((measure(&ents, &cons[0]).unwrap() - 10.0).abs() < 1e-12);
}

#[test]
fn slot_two_arcs_and_two_lines() {
    // 案例 2：長圓槽——兩條平行線 + 兩端半圓弧，弧與線相切、等半徑。
    let mut ents = vec![
        line("e_1", [0.0, 5.0], [20.0, 5.0]),
        line("e_2", [0.0, -5.0], [20.0, -5.0]),
        SketchEntity::Arc { id: "e_3".into(), c: [0.0, 0.0], r: 5.0, a0: std::f64::consts::FRAC_PI_2, a1: 3.0 * std::f64::consts::FRAC_PI_2 },
        SketchEntity::Arc { id: "e_4".into(), c: [20.0, 0.0], r: 5.0, a0: -std::f64::consts::FRAC_PI_2, a1: std::f64::consts::FRAC_PI_2 },
    ];
    let cons = vec![
        SketchConstraint::Parallel { enabled: true, id: "c_1".into(), a: "e_1".into(), b: "e_2".into() },
        SketchConstraint::Equal { enabled: true, id: "c_2".into(), a: "e_3".into(), b: "e_4".into() },
        SketchConstraint::Radius { enabled: true, id: "c_3".into(), circle: "e_3".into(), value: 5.0, reference: false },
        SketchConstraint::Distance {
            enabled: true,
            id: "c_4".into(),
            a: PointRef { entity: "e_1".into(), point: EndPoint::Start },
            b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
            value: 10.0,
            reference: false,
            axis: DimAxis::Aligned,
        },
    ];
    // 先擾動：測試前兩線本來就平行、等半徑 5、距離 10，全部已滿足，
    // `solve` 什麼都不做也會過，solver 壞了也測不出來。先把 e_2 歪掉、
    // e_4 半徑改掉，再看求解器能不能拉回來。擾動量要小（dy 誤差 0.2）：
    // Parallel / Distance 來回拉的誤差每輪只縮一半，擾動小一點
    // 收斂輪數才穩定（迭代上限已放寬到 100，見 MAX_ITER）。
    if let SketchEntity::Line { b, .. } = &mut ents[1] {
        *b = [20.0, -4.8];
    }
    if let SketchEntity::Arc { r, .. } = &mut ents[3] {
        *r = 4.8;
    }
    let r = solve(&mut ents, &cons);
    assert!(r.converged, "max_error={}", r.max_error);
    // 還要驗終態：兩線平行、兩弧等半徑 5、兩線距離 10，缺一不可。
    let (p1, q1) = line_of(&ents[0]).unwrap();
    let (p2, q2) = line_of(&ents[1]).unwrap();
    let d1 = norm2(sub2(q1, p1));
    let d2 = norm2(sub2(q2, p2));
    assert!(dot2(d1, d2).abs() > 1.0 - 1e-6, "兩線不平行");
    let (_, r3) = circle_of(&ents[2]).unwrap();
    let (_, r4) = circle_of(&ents[3]).unwrap();
    assert!((r3 - 5.0).abs() < 1e-6 && (r4 - 5.0).abs() < 1e-6, "兩弧半徑不等於 5");
    assert!((dist2(p1, p2) - 10.0).abs() < 1e-6, "兩線距離不等於 10");
}

#[test]
fn bolt_circle_equal_radii() {
    // 案例 3：等分圓孔——4 個圓等半徑，改一個半徑其他跟著變。
    let mut ents: Vec<SketchEntity> = (0..4)
        .map(|i| SketchEntity::Circle {
            id: format!("e_{}", i + 1),
            c: [10.0 * (i as f64), 0.0],
            r: 3.0,
        })
        .collect();
    let cons = vec![
        SketchConstraint::Equal { enabled: true, id: "c_1".into(), a: "e_1".into(), b: "e_2".into() },
        SketchConstraint::Equal { enabled: true, id: "c_2".into(), a: "e_1".into(), b: "e_3".into() },
        SketchConstraint::Equal { enabled: true, id: "c_3".into(), a: "e_1".into(), b: "e_4".into() },
        SketchConstraint::Radius { enabled: true, id: "c_4".into(), circle: "e_1".into(), value: 4.0, reference: false },
    ];
    let r = solve(&mut ents, &cons);
    assert!(r.converged);
    for e in &ents {
        if let SketchEntity::Circle { r, .. } = e {
            assert!((*r - 4.0).abs() < 1e-6);
        }
    }
}

#[test]
fn radius_dimension_change_drives_equal_circles() {
    // Stage 5：改 Radius 值（模擬 `UpdateDimension`）後 solve 收斂到新半徑，
    // Equal 的另一顆圓跟著變。
    let mut ents = vec![
        SketchEntity::Circle { id: "e_1".into(), c: [0.0, 0.0], r: 3.0 },
        SketchEntity::Circle { id: "e_2".into(), c: [20.0, 0.0], r: 3.0 },
    ];
    let mut cons = vec![
        SketchConstraint::Equal { enabled: true, id: "c_1".into(), a: "e_1".into(), b: "e_2".into() },
        SketchConstraint::Radius { enabled: true, id: "c_2".into(), circle: "e_1".into(), value: 4.0, reference: false },
    ];
    let r = solve(&mut ents, &cons);
    assert!(r.converged);
    for e in &ents {
        if let SketchEntity::Circle { r, .. } = e {
            assert!((*r - 4.0).abs() < 1e-6);
        }
    }
    // 使用者把尺寸從 4 改成 6：兩顆圓都要跟到 6。
    if let SketchConstraint::Radius { value, .. } = &mut cons[1] {
        *value = 6.0;
    }
    let r = solve(&mut ents, &cons);
    assert!(r.converged, "max_error={}", r.max_error);
    assert!(r.failed.is_empty());
    for e in &ents {
        if let SketchEntity::Circle { r, .. } = e {
            assert!((*r - 6.0).abs() < 1e-6, "半徑沒跟到 6：{r}");
        }
    }
}

#[test]
fn angle_dimension_change_rotates_line() {
    // Stage 5：改 Angle 值（弧度，UI 顯示度）後方向正確、長度不變。
    let deg30 = 30f64.to_radians();
    let mut ents = vec![
        line("e_1", [0.0, 0.0], [10.0, 0.0]),
        line("e_2", [0.0, 0.0], [10.0 * deg30.cos(), 10.0 * deg30.sin()]),
    ];
    let mut cons = vec![SketchConstraint::Angle {
        enabled: true,
        id: "c_1".into(),
        a: "e_1".into(),
        b: "e_2".into(),
        value: deg30,
        reference: false,
    }];
    let r = solve(&mut ents, &cons);
    assert!(r.converged);
    // 角度從 30° 改成 90°：e_2 轉到與 e_1 垂直，長度仍是 10。
    if let SketchConstraint::Angle { value, .. } = &mut cons[0] {
        *value = std::f64::consts::FRAC_PI_2;
    }
    let r = solve(&mut ents, &cons);
    assert!(r.converged, "max_error={}", r.max_error);
    assert!(r.failed.is_empty());
    let (p1, q1) = line_of(&ents[0]).unwrap();
    let (p2, q2) = line_of(&ents[1]).unwrap();
    let d1 = norm2(sub2(q1, p1));
    let d2 = norm2(sub2(q2, p2));
    assert!(dot2(d1, d2).abs() < 1e-6, "兩線夾角不是 90°：dot={}", dot2(d1, d2));
    assert!((dist2(p2, q2) - 10.0).abs() < 1e-6, "e_2 長度變了");
}

#[test]
fn distance_dimension_change_moves_b_only() {
    // Stage 5：改 Distance 值後 b 點跟著走、a 點不動（§5(i) 只動 b 的取捨）。
    let mut ents = vec![line("e_1", [0.0, 0.0], [10.0, 0.0]), line("e_2", [20.0, 0.0], [30.0, 0.0])];
    let mut cons = vec![SketchConstraint::Distance {
        enabled: true,
        id: "c_1".into(),
        a: PointRef { entity: "e_1".into(), point: EndPoint::End },
        b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
        value: 10.0,
        reference: false,
        axis: DimAxis::Aligned,
    }];
    let r = solve(&mut ents, &cons);
    assert!(r.converged);
    if let SketchConstraint::Distance { value, .. } = &mut cons[0] {
        *value = 15.0;
    }
    let r = solve(&mut ents, &cons);
    assert!(r.converged, "max_error={}", r.max_error);
    let p1 = point_of(&ents[0], EndPoint::End).unwrap();
    let p2 = point_of(&ents[1], EndPoint::Start).unwrap();
    assert!((p1[0] - 10.0).abs() < 1e-6, "a 點不該動：{p1:?}");
    assert!((dist2(p1, p2) - 15.0).abs() < 1e-6, "b 點沒拉到 15：{p2:?}");
}

#[test]
fn dimension_bad_value_fails_softly() {
    // Stage 5：Radius／Distance ≤ 0、Angle 超出 0..PI 時進 failed、不收斂、
    // 圖元整個 rollback（求解器端防呆，`UpdateDimension` 那邊還會再擋一次）。
    let bad = vec![
        (vec![SketchEntity::Circle { id: "e_1".into(), c: [0.0, 0.0], r: 3.0 }],
         vec![SketchConstraint::Radius { enabled: true, id: "c_1".into(), circle: "e_1".into(), value: 0.0, reference: false }]),
        (vec![line("e_1", [0.0, 0.0], [10.0, 0.0]), line("e_2", [20.0, 0.0], [30.0, 0.0])],
         vec![SketchConstraint::Distance {
            enabled: true,
            id: "c_1".into(),
            a: PointRef { entity: "e_1".into(), point: EndPoint::End },
            b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
            value: -5.0,
            reference: false,
            axis: DimAxis::Aligned,
        }]),
        (vec![line("e_1", [0.0, 0.0], [10.0, 0.0]), line("e_2", [0.0, 0.0], [0.0, 10.0])],
         vec![SketchConstraint::Angle { enabled: true, id: "c_1".into(), a: "e_1".into(), b: "e_2".into(), value: 4.0, reference: false }]),
    ];
    for (mut ents, cons) in bad {
        let before = ents.clone();
        let r = solve(&mut ents, &cons);
        assert!(r.failed.contains(&"c_1".to_string()), "壞尺寸沒進 failed：{r:?}");
        assert!(!r.converged);
        assert_eq!(ents, before, "壞尺寸求解後圖元被改了");
    }
}

#[test]
fn fully_constrained_needs_every_entity_referenced() {
    // 矩形補上寬、高兩個尺寸 → 已約束；沒約束、或只有一條 → 未完全約束。
    // （v0.24 起改成真的自由度計算：只有重合＋水平／垂直的矩形還缺寬、高 2 個自由度。）
    let (ents, mut cons) = rect_with_coincidents();
    assert!(!is_fully_constrained(&ents, &cons), "沒標尺寸的矩形不該算已約束");
    let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
    cons.push(SketchConstraint::Distance {
        enabled: true,
        id: "d_w".into(),
        a: pt("e_1", EndPoint::Start),
        b: pt("e_1", EndPoint::End),
        value: 10.0,
        reference: false,
        axis: DimAxis::Aligned,
    });
    cons.push(SketchConstraint::Distance {
        enabled: true,
        id: "d_h".into(),
        a: pt("e_2", EndPoint::Start),
        b: pt("e_2", EndPoint::End),
        value: 5.0,
        reference: false,
        axis: DimAxis::Aligned,
    });
    assert!(is_fully_constrained(&ents, &cons));
    assert!(!is_fully_constrained(&ents, &[]));
    assert!(!is_fully_constrained(&ents, &cons[..1]));
}

#[test]
fn missing_reference_fails_softly() {
    // 參照遺失（圖元被刪）時：該條約束進 failed，其他約束照常試解，
    // 整體不收斂就整個 rollback，不靜悄悄算錯、不把半成品寫檔。
    let (mut ents, cons) = rect_with_coincidents();
    let mut expected = ents.clone();
    expected.retain(|e| entity_id(e) != "e_2");
    ents.retain(|e| entity_id(e) != "e_2");
    let r = solve(&mut ents, &cons);
    assert!(r.failed.contains(&"c_1".to_string()));
    assert!(!r.converged);
    assert_eq!(ents, expected);
}
#[test]
fn scale_sketch_uniform_scales_entities_and_dimensions() {
    // 矩形＋圓：等比 2 倍、位移 (5,-3)，尺寸約束值跟著 2 倍，
    // 角度不變，縮放後求解仍收斂（形狀比例不變）。
    let (mut ents, mut cons) = rect_with_coincidents();
    ents.push(SketchEntity::Circle { id: "e_9".into(), c: [5.0, 2.5], r: 2.0 });
    let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
    cons.push(SketchConstraint::Distance {
        enabled: true,
        id: "c_d".into(),
        a: pt("e_1", EndPoint::Start),
        b: pt("e_1", EndPoint::End),
        value: 10.0,
        reference: false,
        axis: DimAxis::Aligned,
    });
    cons.push(SketchConstraint::Radius { enabled: true, id: "c_r".into(), circle: "e_9".into(), value: 2.0, reference: false });
    cons.push(SketchConstraint::Angle { enabled: true, id: "c_a".into(), a: "e_1".into(), b: "e_2".into(), value: std::f64::consts::FRAC_PI_2, reference: false });
    let (out, cons2) = scale_sketch(&ents, &cons, [2.0, 2.0], [5.0, -3.0]).unwrap();
    assert_eq!(line_of(&out[0]).unwrap(), ([5.0, -3.0], [25.0, -3.0]));
    assert!(matches!(&out[4], SketchEntity::Circle { c, r, .. } if *c == [15.0, 2.0] && *r == 4.0));
    let values: Vec<f64> = cons2
        .iter()
        .filter_map(|c| match c {
            SketchConstraint::Distance { value, .. }
            | SketchConstraint::Radius { value, .. }
            | SketchConstraint::Angle { value, .. } => Some(*value),
            _ => None,
        })
        .collect();
    assert_eq!(values[0], 20.0);
    assert_eq!(values[1], 4.0);
    assert!((values[2] - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    let mut solved = out.clone();
    assert!(solve(&mut solved, &cons2).converged);
}

#[test]
fn scale_sketch_nonuniform_circle_becomes_ellipse_and_dims_recompute() {
    // 非等比 (2, 0.5)：圓變橢圓、水平距離尺寸 ×2、垂直距離 ×0.5、
    // 水平⊥垂直仍成立不擋；圓弧與半徑約束擋下並說明。
    let ents = vec![
        line("e_1", [0.0, 0.0], [10.0, 0.0]),
        line("e_2", [10.0, 0.0], [10.0, 5.0]),
        SketchEntity::Circle { id: "e_3".into(), c: [5.0, 2.5], r: 2.0 },
    ];
    let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
    let cons = vec![
        SketchConstraint::Perpendicular { enabled: true, id: "c_p".into(), a: "e_1".into(), b: "e_2".into() },
        SketchConstraint::Distance {
            enabled: true,
            id: "c_dx".into(),
            a: pt("e_1", EndPoint::Start),
            b: pt("e_1", EndPoint::End),
            value: 10.0,
            reference: false,
            axis: DimAxis::Aligned,
        },
        SketchConstraint::Distance {
            enabled: true,
            id: "c_dy".into(),
            a: pt("e_2", EndPoint::Start),
            b: pt("e_2", EndPoint::End),
            value: 5.0,
            reference: false,
            axis: DimAxis::Aligned,
        },
    ];
    let (out, cons2) = scale_sketch(&ents, &cons, [2.0, 0.5], [0.0, 0.0]).unwrap();
    assert!(matches!(&out[2], SketchEntity::Ellipse { c, rx, ry, rot, .. }
        if *c == [10.0, 1.25] && *rx == 4.0 && *ry == 1.0 && *rot == 0.0));
    let dists: Vec<f64> = cons2
        .iter()
        .filter_map(|c| match c {
            SketchConstraint::Distance { value, .. } => Some(*value),
            _ => None,
        })
        .collect();
    assert_eq!(dists, vec![20.0, 2.5]);

    let arc = vec![SketchEntity::Arc { id: "e_1".into(), c: [0.0, 0.0], r: 5.0, a0: 0.0, a1: 1.0 }];
    let err = scale_sketch(&arc, &[], [2.0, 1.0], [0.0, 0.0]).unwrap_err();
    assert!(err.contains("橢圓弧"), "{err}");
    // 等比縮放圓弧正常
    let (out, _) = scale_sketch(&arc, &[], [2.0, 2.0], [1.0, 1.0]).unwrap();
    assert!(matches!(&out[0], SketchEntity::Arc { c, r, .. } if *c == [1.0, 1.0] && *r == 10.0));

    let radius = vec![SketchConstraint::Radius { enabled: true, id: "c_r".into(), circle: "e_3".into(), value: 2.0, reference: false }];
    let err = scale_sketch(&ents, &radius, [2.0, 1.0], [0.0, 0.0]).unwrap_err();
    assert!(err.contains("半徑約束"), "{err}");
    // 停用的半徑約束不擋，定義原樣保留
    let mut off = radius.clone();
    off[0].set_enabled(false);
    assert!(scale_sketch(&ents, &off, [2.0, 1.0], [0.0, 0.0]).is_ok());
    // 斜線垂直在非等比下會破壞，擋下
    let diag = vec![line("e_1", [0.0, 0.0], [10.0, 10.0]), line("e_2", [0.0, 10.0], [10.0, 0.0])];
    let perp = vec![SketchConstraint::Perpendicular { enabled: true, id: "c_p".into(), a: "e_1".into(), b: "e_2".into() }];
    assert!(scale_sketch(&diag, &perp, [2.0, 1.0], [0.0, 0.0]).is_err());
    assert!(scale_sketch(&diag, &perp, [2.0, 2.0], [0.0, 0.0]).is_ok());
    assert!(scale_sketch(&ents, &[], [0.0, 1.0], [0.0, 0.0]).is_err());
}

#[test]
fn stretch_line_moves_moving_end_and_partner_follows() {
    // 矩形底邊拉長到 16：起點固定、終點沿邊移動，重合的右邊起點跟著走。
    let (mut ents, mut cons) = rect_with_coincidents();
    stretch_line(&mut ents, &mut cons, "e_1", 16.0, EndPoint::End).unwrap();
    let (a, b) = line_of(&ents[0]).unwrap();
    assert!(dist2(a, [0.0, 0.0]) < 1e-6, "固定端不該動：{a:?}");
    assert!(dist2(b, [16.0, 0.0]) < 1e-6, "移動端應到 (16,0)：{b:?}");
    let partner = point_of(&ents[1], EndPoint::Start).unwrap();
    assert!(dist2(partner, b) < 1e-6, "Coincident 夥伴沒跟到：{partner:?}");
    // 往起點方向拉伸：終點固定、起點沿邊移動到 -4。
    stretch_line(&mut ents, &mut cons, "e_1", 20.0, EndPoint::Start).unwrap();
    let (a, b) = line_of(&ents[0]).unwrap();
    assert!(dist2(b, [16.0, 0.0]) < 1e-6, "固定端不該動：{b:?}");
    assert!(dist2(a, [-4.0, 0.0]) < 1e-6, "移動端應到 (-4,0)：{a:?}");
}

#[test]
fn stretch_line_syncs_distance_constraint() {
    // 邊上有啟用的 Distance 尺寸約束：拉伸同步改約束值，不打架。
    let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
    let mut ents = vec![line("e_1", [0.0, 0.0], [10.0, 0.0])];
    let mut cons = vec![
        SketchConstraint::Horizontal { enabled: true, id: "c_h".into(), line: "e_1".into() },
        SketchConstraint::Distance {
            enabled: true,
            id: "c_d".into(),
            a: pt("e_1", EndPoint::End),
            b: pt("e_1", EndPoint::Start),
            value: 10.0,
            reference: false,
            axis: DimAxis::Aligned,
        },
    ];
    stretch_line(&mut ents, &mut cons, "e_1", 14.0, EndPoint::End).unwrap();
    let (a, b) = line_of(&ents[0]).unwrap();
    assert!((dist2(a, b) - 14.0).abs() < 1e-6);
    assert!(matches!(&cons[1], SketchConstraint::Distance { value, .. } if *value == 14.0));
    // 停用的尺寸約束不跟著改值（定義保留），拉伸照常。
    cons[1].set_enabled(false);
    stretch_line(&mut ents, &mut cons, "e_1", 8.0, EndPoint::End).unwrap();
    assert!(matches!(&cons[1], SketchConstraint::Distance { value, .. } if *value == 14.0));
    // 無效邊長／找不到線段：錯誤且不動圖元。
    let before = ents.clone();
    assert!(stretch_line(&mut ents, &mut cons, "e_1", 0.0, EndPoint::End).is_err());
    assert!(stretch_line(&mut ents, &mut cons, "nope", 5.0, EndPoint::End).is_err());
    assert_eq!(ents, before);
}

#[test]
fn move_point_solved_drags_endpoint_with_partner() {
    let pt = |e: &str, p: EndPoint| PointRef { entity: e.to_string(), point: p };
    let (mut ents, cons) = rect_with_coincidents();
    let p = pt("e_1", EndPoint::End);
    move_point_solved(&mut ents, &cons, &p, [20.0, 10.0]).unwrap();
    let corner = point_of(&ents[0], EndPoint::End).unwrap();
    assert!(dist2(corner, [20.0, 10.0]) < 1e-6, "{corner:?}");
    let partner = point_of(&ents[1], EndPoint::Start).unwrap();
    assert!(dist2(partner, [20.0, 10.0]) < 1e-6, "{partner:?}");
    assert!(move_point_solved(&mut ents, &cons, &pt("nope", EndPoint::End), [0.0, 0.0]).is_err());
}

#[test]
fn scale_sketch_rotated_ellipse_axes() {
    // 旋轉 90° 的橢圓 rx=10（沿 Y）、ry=5（沿 X），X 放大 2 倍後
    // 變成 rx=10 沿 X、ry=10 沿 Y 的圓形橢圓（半軸皆 10）。
    let ents = vec![SketchEntity::Ellipse {
        id: "e_1".into(),
        c: [0.0, 0.0],
        rx: 10.0,
        ry: 5.0,
        rot: std::f64::consts::FRAC_PI_2,
    }];
    let (out, _) = scale_sketch(&ents, &[], [2.0, 1.0], [0.0, 0.0]).unwrap();
    let SketchEntity::Ellipse { rx, ry, .. } = out[0] else { panic!("expected ellipse") };
    assert!((rx - 10.0).abs() < 1e-9 && (ry - 10.0).abs() < 1e-9, "rx={rx} ry={ry}");
}
