//! sketch 的測試（自 sketch.rs 搬出）。

use super::*;

#[test]
fn sketch_rect_loops_and_contours() {
    let mut seq = 0u64;
    let mut mk_id = || new_entity_id(&mut seq);
    let rect = rect_entities([-10.0, -5.0], [10.0, 5.0], &mut mk_id);
    assert_eq!(rect.len(), 4);
    let mut ents = rect;
    ents.push(SketchEntity::Circle { id: mk_id(), c: [0.0, 0.0], r: 2.0 });
    let chains = profile_chains(&ents);
    assert_eq!(chains.len(), 2);
    let encoded = encode_loops(&ents);
    assert_eq!(encoded[0], 2.0);

    let outer = vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]];
    let hole = vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
    let groups = classify_contours(&[outer, hole]);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].holes.len(), 1);
    assert!(signed_area_2d(&groups[0].outer) > 0.0);
    assert!(signed_area_2d(&groups[0].holes[0]) < 0.0);
}

#[test]
fn sketch_trim_extend_fillet_and_offset() {
    let mut seq = 0u64;
    let mut mk_id = || new_entity_id(&mut seq);
    let l1 = SketchEntity::Line { id: mk_id(), a: [0.0, 0.0], b: [10.0, 0.0] };
    let l2 = SketchEntity::Line { id: mk_id(), a: [10.0, 0.0], b: [10.0, 10.0] };
    let filleted = fillet_corner(&[l1, l2], [10.0, 0.0], 2.0, 0.1, &mut mk_id).unwrap();
    assert_eq!(filleted.len(), 3);
    assert!(matches!(filleted[2], SketchEntity::Arc { .. }));

    let base_rect = rect_entities([0.0, 0.0], [10.0, 10.0], &mut mk_id);
    let off = offset_entity(&base_rect, entity_id(&base_rect[0]), 2.0, [5.0, 5.0], &mut mk_id).unwrap();
    assert_eq!(off.len(), 8);

    let la = SketchEntity::Line { id: mk_id(), a: [0.0, 5.0], b: [5.0, 5.0] };
    let la_id = entity_id(&la).to_owned();
    let lb = SketchEntity::Line { id: mk_id(), a: [10.0, 0.0], b: [10.0, 10.0] };
    let ext = extend_entity(&[la, lb], &la_id, [4.9, 5.0]).unwrap();
    if let SketchEntity::Line { b, .. } = &ext[0] {
        assert!((b[0] - 10.0).abs() < 1e-6);
    } else {
        panic!("expected line");
    }
}

#[test]
fn arc_from_three_points_and_tangent_chain() {
    let arc = arc_from_3([10.0, 0.0], [0.0, 10.0], [10.0 * 0.70710678, 10.0 * 0.70710678], "a1".into()).unwrap();
    if let SketchEntity::Arc { c, r, a0, a1, .. } = arc {
        assert!(dist2(c, [0.0, 0.0]) < 1e-5);
        assert!((r - 10.0).abs() < 1e-5);
        assert!((a1 - a0 - PI * 0.5).abs() < 1e-4);
    } else {
        panic!("expected arc");
    }
}

#[test]
fn drag_snap_point_prefers_nearest_endpoint_over_grid() {
    let line = |id: &str, a, b| SketchEntity::Line { id: id.into(), a, b };
    let ents = vec![
        line("dragged", [0.0, 0.0], [10.0, 0.0]),
        line("other", [20.0, 0.0], [20.0, 10.0]),
    ];
    // 拖 dragged 的端點往 other 的 a 端 [20, 0] 靠：吸到對方端點
    // （該點同時也是格點，點優先於格點）。
    let (p, kind) = snap_drag_point(&ents, "dragged", [19.6, 0.3], 1.0, 5.0);
    assert_eq!(kind, SketchSnapKind::End);
    assert_eq!(p, [20.0, 0.0]);
    // 往 other 的中點 [20, 5] 靠：吸到中點。
    let (p, kind) = snap_drag_point(&ents, "dragged", [20.3, 5.2], 1.0, 5.0);
    assert_eq!(kind, SketchSnapKind::Mid);
    assert_eq!(p, [20.0, 5.0]);
    // 往圓心靠：吸到圓心。
    let ents = vec![
        line("dragged", [0.0, 0.0], [10.0, 0.0]),
        SketchEntity::Circle { id: "c1".into(), c: [30.0, 0.0], r: 5.0 },
    ];
    let (p, kind) = snap_drag_point(&ents, "dragged", [30.4, 0.2], 1.0, 5.0);
    assert_eq!(kind, SketchSnapKind::Center);
    assert_eq!(p, [30.0, 0.0]);
}

#[test]
fn drag_snap_point_falls_back_to_grid_and_ignores_own_entity() {
    let line = |id: &str, a, b| SketchEntity::Line { id: id.into(), a, b };
    let ents = vec![line("dragged", [0.0, 0.0], [10.0, 0.0])];
    // 最近格點 [10, 0]，距離約 0.22 <= pt_tol * 0.75：吸到格點。
    // [10, 0] 同時是被拖線段自己的端點，但自己已排除，所以種類是 Grid 不是 End。
    let (p, kind) = snap_drag_point(&ents, "dragged", [9.8, 0.1], 1.0, 5.0);
    assert_eq!(kind, SketchSnapKind::Grid);
    assert_eq!(p, [10.0, 0.0]);
    // 離格點太遠（約 2.41 > 0.75）：不吸，自由座標。
    let (p, kind) = snap_drag_point(&ents, "dragged", [12.4, 0.2], 1.0, 5.0);
    assert_eq!(kind, SketchSnapKind::Free);
    assert_eq!(p, [12.4, 0.2]);
    // 拖端點往自己另一端靠、格點關掉：自己排除後無目標，自由座標
    // （不會把線段縮成一點）。
    let (p, kind) = snap_drag_point(&ents, "dragged", [9.6, 0.2], 1.0, 0.0);
    assert_eq!(kind, SketchSnapKind::Free);
    assert_eq!(p, [9.6, 0.2]);
}

#[test]
fn drag_snap_point_skips_origin_and_edge() {
    let line = |id: &str, a, b| SketchEntity::Line { id: id.into(), a, b };
    // 貼近原點、格點關掉：原點假 End 不吸附，自由座標。
    let ents = vec![line("dragged", [5.0, 5.0], [15.0, 5.0])];
    let (p, kind) = snap_drag_point(&ents, "dragged", [0.3, 0.2], 1.0, 0.0);
    assert_eq!(kind, SketchSnapKind::Free);
    assert_eq!(p, [0.3, 0.2]);
    // 貼在別條線的邊上、離端點／中點都遠：不吸附邊線，自由座標。
    let ents = vec![
        line("dragged", [0.0, 0.0], [1.0, 0.0]),
        line("other", [0.0, 20.0], [100.0, 20.0]),
    ];
    let (p, kind) = snap_drag_point(&ents, "dragged", [20.0, 20.4], 1.0, 0.0);
    assert_eq!(kind, SketchSnapKind::Free);
    assert_eq!(p, [20.0, 20.4]);
}
