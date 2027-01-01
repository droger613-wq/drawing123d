use super::*;

fn x(from: Vec2) -> InferLine {
    InferLine { from, dir: [1.0, 0.0], kind: InferKind::Axis(0) }
}

fn y(from: Vec2) -> InferLine {
    InferLine { from, dir: [0.0, 1.0], kind: InferKind::Axis(1) }
}

#[test]
fn 靠近軸向就貼上去而且長度靠向格點() {
    let lines = [x([0.0, 0.0]), y([0.0, 0.0])];
    let hit = infer(&lines, [49.2, 1.5], 2.0, 10.0).unwrap();
    assert_eq!(hit.p, [50.0, 0.0]);
    assert_eq!(hit.lines, vec![lines[0]]);
    // 離格點太遠就照游標位置
    assert_eq!(infer(&lines, [44.0, -1.5], 2.0, 10.0).unwrap().p, [44.0, 0.0]);
    assert!(infer(&lines, [30.0, 30.0], 2.0, 10.0).is_none());
}

#[test]
fn 兩點對齊的交點優先() {
    // 前一點的水平線和另一點的垂直線：畫矩形第三個角最常用
    let lines = [x([0.0, 20.0]), y([0.0, 20.0]), x([35.0, 0.0]), y([35.0, 0.0])];
    let hit = infer(&lines, [34.0, 21.0], 2.0, 10.0).unwrap();
    assert_eq!(hit.p, [35.0, 20.0]);
    assert_eq!(hit.lines.len(), 2);
}

#[test]
fn 沿線碰到邊就停在邊上() {
    let edge = SketchEntity::Line { id: "e".into(), a: [50.0, -10.0], b: [60.0, 10.0] };
    let p = x([0.0, 0.0]).crossing(&edge, [54.0, 0.5], 2.0).unwrap();
    assert!(dist2(p, [55.0, 0.0]) < 1e-9, "{p:?}");
    assert!(x([0.0, 0.0]).crossing(&edge, [40.0, 0.5], 2.0).is_none());
}
