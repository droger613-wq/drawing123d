use super::*;
use geom::anim::AnimTarget;
use geom::interact::{InteractNode, Preset};
use geom::{Geom, PrimKind, Transform};

fn doc_with_doors(n: usize) -> doc::Doc {
    let mut doc = doc::Doc::default();
    for i in 0..n {
        let g = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        let id = doc.add_solid(g, Transform::default(), "門", None);
        let mut node = InteractNode::new(format!("node_{i}"), AnimTarget::node(&id));
        node.dofs = Preset::Hinge.dofs();
        doc.set_interact_node(node).unwrap();
    }
    doc
}

fn add(ws: &mut Workspace, kind: &str, hints: &Hints, selected: Option<&str>) -> String {
    let b = make(ws, kind, hints).unwrap();
    let id = b.id.clone();
    let at = tap_place(ws, selected, &b, (0.0, 0.0));
    ws.place(vec![b], &at).unwrap();
    id
}

#[test]
fn tapping_builds_a_script_with_things_filled_in() {
    let doc = doc_with_doors(2);
    let look = Lookup::new(&doc, &doc.anim_scene_nodes(), "場景 1");
    let door = doc.nodes[1].id().to_owned();
    let hints = Hints { look: &look, target: Some(&door), function: "函式", variable: "變數" };
    let mut ws = Workspace::default();
    let event = add(&mut ws, "d123_on_click", &hints, None);
    let turn = add(&mut ws, "d123_node_to", &hints, Some(&event));
    let check = add(&mut ws, "controls_ifelse", &hints, Some(&turn));
    let cond = add(&mut ws, "logic_compare", &hints, Some(&check));
    let inner = add(&mut ws, "d123_wait", &hints, Some(&check));
    add(&mut ws, "math_change", &hints, Some(&inner));
    assert_eq!(ws.stacks.len(), 1);
    assert_eq!(ws.find(&event).unwrap().text("OBJ"), door);
    let b = ws.find(&turn).unwrap();
    assert_eq!((b.text("NODE"), b.text("AXIS")), ("node_1", "rz"));
    assert_eq!(ws.find(&check).unwrap().input("IF0")[0].id, cond);
    assert_eq!(ws.find(&check).unwrap().input("DO0").len(), 2);
    assert_eq!(ws.variables.len(), 1);
    assert_eq!(logic_ast::check(&ws, &look.refs), []);
    // 預設值不能單獨拿，要拿外面那塊
    let shadow = ws.find(&inner).unwrap().input("SECS")[0].id.clone();
    assert_eq!((owner(&ws, &shadow), owner(&ws, &cond)), (inner, cond));
    assert!(uses(ws.find(&turn).unwrap(), &door, &look));
}

#[test]
fn nothing_is_guessed_when_there_are_several() {
    let doc = doc_with_doors(2);
    let look = Lookup::new(&doc, &doc.anim_scene_nodes(), "場景 1");
    let hints = Hints { look: &look, target: None, function: "函式", variable: "變數" };
    let mut ws = Workspace::default();
    let id = add(&mut ws, "d123_node_to", &hints, None);
    assert_eq!(ws.find(&id).unwrap().text("NODE"), "");
}

#[test]
fn typed_numbers_are_checked() {
    let mut b = Block::create("math_number", &mut || "n".into()).unwrap();
    assert!(set_typed(&mut b, "NUM", " 1.5 "));
    assert!(set_typed(&mut b, "NUM", "９０"));
    assert!(!set_typed(&mut b, "NUM", "abc") && !set_typed(&mut b, "NUM", ""));
    assert_eq!(b.number("NUM"), Some(90.0));
}

#[test]
fn paste_brings_missing_variables_and_new_numbers() {
    let doc = doc_with_doors(0);
    let look = Lookup::new(&doc, &doc.anim_scene_nodes(), "場景 1");
    let hints = Hints { look: &look, target: None, function: "函式", variable: "變數" };
    let mut ws = Workspace::default();
    let id = add(&mut ws, "variables_set", &hints, None);
    let copy = clip(&ws, &id).unwrap();
    let mut other = Workspace::default();
    let first = paste(&mut other, &copy, None, (0.0, 0.0)).unwrap();
    let second = paste(&mut other, &copy, Some(&first), (0.0, 0.0)).unwrap();
    assert_ne!(first, second);
    assert_eq!((other.stacks.len(), other.stacks[0].len(), other.variables.len()), (1, 2, 1));
}

#[test]
fn every_block_has_words_with_all_its_parts() {
    let i18n = i18n::I18n::new("zh-TW");
    for d in logic_ast::catalog().iter().filter(|d| !d.kind.starts_with("procedures_")) {
        let name = d.name.to_lowercase();
        for part in ["name", "help", "msg"] {
            let key = format!("panel.blocks.{part}.{name}");
            assert_ne!(i18n.t(&key), key);
        }
        let key = format!("panel.blocks.msg.{name}");
        let text = i18n.t(&key);
        // 只有一個選項的欄位不用顯示
        let fields = d.fields.iter().filter(|f| !matches!(&f.kind, FieldKind::Choice(o) if o.len() == 1));
        for part in fields.map(|f| &f.name).chain(d.inputs.iter().map(|i| &i.name)) {
            assert!(text.contains(&format!("{{{part}}}")), "{name} 少了 {part}");
        }
    }
}
