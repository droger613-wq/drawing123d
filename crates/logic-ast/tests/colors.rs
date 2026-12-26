//! 顏色積木：新積木就能用，格式不對的顏色要指出來，只能放在收顏色的地方。

use logic_ast::{Block, InputKind, IssueKind, References, Shape, Workspace, check, fits, generate};

fn paint() -> Workspace {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let start = Block::create("d123_on_start", &mut id).unwrap();
    let mut b = Block::create("d123_paint", &mut id).unwrap();
    b.set_text("OBJ", "s");
    ws.stacks = vec![vec![start, b]];
    ws
}

fn issues(ws: &Workspace) -> Vec<IssueKind> {
    let refs = References { objects: ["s".to_owned()].into(), ..References::default() };
    check(ws, &refs).into_iter().map(|i| i.kind).collect()
}

#[test]
fn a_new_paint_block_has_a_color_ready() {
    let mut ws = paint();
    assert_eq!(issues(&ws), []);
    assert!(generate(&ws).contains("run.paint(\"s\", \"#ff0000\");"));
    let id = ws.stacks[0][1].input("COLOR")[0].id.clone();
    for bad in ["red", "#12345", "#1234567", "#gggggg"] {
        ws.find_mut(&id).unwrap().set_text("COLOUR", bad);
        assert_eq!(issues(&ws), [IssueKind::BadValue], "{bad}");
    }
}

#[test]
fn blending_starts_with_two_different_colors() {
    let b = Block::create("colour_blend", &mut || "x".into()).unwrap();
    assert_ne!(b.input("COLOUR1")[0].text("COLOUR"), b.input("COLOUR2")[0].text("COLOUR"));
    assert_eq!(b.input("RATIO")[0].number("NUM"), Some(0.5));
}

#[test]
fn colors_go_only_where_a_color_is_taken() {
    let color = Shape::Value(InputKind::Color);
    assert!(fits(color, InputKind::Color) && fits(color, InputKind::Any));
    assert!(!fits(color, InputKind::Number) && !fits(color, InputKind::Text) && !fits(color, InputKind::Boolean));
    assert!(fits(Shape::Value(InputKind::Any), InputKind::Color), "變數可以存顏色");
}
