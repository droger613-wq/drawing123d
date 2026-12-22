//! sketch 的測試（自 sketch.rs 搬出）。

use super::*;

#[test]
fn line_chain_follows_connected_lines() {
    let line = |id: &str, a, b| SketchEntity::Line { id: id.into(), a, b };
    let ents = vec![
        line("a", [0.0, 0.0], [10.0, 0.0]),
        line("b", [10.0, 10.0], [10.0, 0.0]),
        line("c", [0.0, 0.0], [-5.0, 0.0]),
        line("d", [50.0, 0.0], [60.0, 0.0]),
    ];
    assert_eq!(line_chain(&ents, "a").unwrap(), vec![[-5.0, 0.0], [0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]);
    assert_eq!(line_chain(&ents, "d").unwrap().len(), 2);
    assert!(line_chain(&ents, "x").is_none());
}
