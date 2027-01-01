use super::*;

fn rect(prefix: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<SketchEntity> {
    closed_lines(prefix, &[[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

#[test]
fn slab_area_handles_rect_hole_and_split_cells() {
    let simple = Slab { entities: rect("a", 0.0, 0.0, 4000.0, 3000.0), point: [2000.0, 1500.0], t: 150.0, top: false };
    assert!((simple.area() - 12_000_000.0).abs() < 1e-6);
    assert!((simple.volume() - 12_000_000.0 * 150.0).abs() < 1e-3);

    let mut with_hole = rect("o", 0.0, 0.0, 4000.0, 3000.0);
    with_hole.extend(rect("h", 1000.0, 1000.0, 2000.0, 2000.0));
    let holed = Slab { entities: with_hole, point: [500.0, 500.0], t: 200.0, top: true };
    assert!((holed.area() - 11_000_000.0).abs() < 1e-6);
    assert!((holed.volume() - 11_000_000.0 * 200.0).abs() < 1e-3);

    let mut divided = rect("d", 0.0, 0.0, 4000.0, 3000.0);
    divided.push(SketchEntity::Line { id: "mid".into(), a: [2000.0, 0.0], b: [2000.0, 3000.0] });
    let half = Slab { entities: divided, point: [1000.0, 1500.0], t: 100.0, top: false };
    assert!((half.area() - 6_000_000.0).abs() < 1e-6);

    let empty = Slab { entities: Vec::new(), point: [0.0, 0.0], t: 150.0, top: false };
    assert_eq!((empty.area(), empty.volume()), (0.0, 0.0));

    let neg_t = Slab { entities: rect("n", 0.0, 0.0, 1000.0, 1000.0), point: [500.0, 500.0], t: 0.0, top: false };
    assert_eq!(neg_t.volume(), 0.0);
}
