//! 文字與清單：換選項時格子與另外記下的資料要一致，形狀不同的分成兩種積木。

use logic_ast::{Block, InputKind, IssueKind, Place, References, Shape, Workspace, check, def, generate};
use serde_json::json;

const FREE: Place = Place::Free { x: 0.0, y: 0.0 };

fn with(name: &str) -> (Workspace, String) {
    let mut ws = Workspace::default();
    let b = Block::create(name, &mut ws.fresh_ids()).unwrap();
    let id = b.id.clone();
    ws.place(vec![b], &FREE).unwrap();
    (ws, id)
}

fn choose(ws: &mut Workspace, id: &str, field: &str, value: &str) {
    ws.find_mut(id).unwrap().set_text(field, value);
    ws.fit_inputs(id);
}

#[test]
fn a_block_that_changes_shape_counts_as_two() {
    let (ws, id) = with("lists_remove");
    let b = ws.find(&id).unwrap();
    assert_eq!((b.kind.as_str(), b.text("MODE"), b.shape()), ("lists_getIndex", "REMOVE", Some(Shape::Statement)));
    assert_eq!(b.extra["extraState"], json!({ "isStatement": true }));
    assert_eq!(b.label(), "lists_remove");
    let (ws, id) = with("lists_getIndex");
    let b = ws.find(&id).unwrap();
    assert_eq!((b.text("MODE"), b.shape()), ("GET", Some(Shape::Value(InputKind::Any))));
    assert!(!b.extra.contains_key("extraState"));
    let shape = |name: &str| Block::create(name, &mut || "x".into()).unwrap().shape().unwrap();
    assert_eq!(shape("lists_split"), Shape::Value(InputKind::List));
    assert_eq!(shape("lists_join"), Shape::Value(InputKind::Text));
    assert_eq!(shape("lists_modes"), Shape::Value(InputKind::List));
    assert_eq!(shape("text_prompt_number"), Shape::Value(InputKind::Number));
    assert!(def("text_print").is_some_and(|d| !d.listed) && def("text_append").is_some_and(|d| d.listed));
}

#[test]
fn the_number_shows_only_when_counting() {
    let (mut ws, id) = with("text_getSubstring");
    let inputs = |ws: &Workspace| ws.find(&id).unwrap().inputs.iter().map(|i| i.0.clone()).collect::<Vec<_>>();
    assert_eq!(inputs(&ws), ["STRING", "AT1", "AT2"]);
    choose(&mut ws, &id, "WHERE1", "FIRST");
    choose(&mut ws, &id, "WHERE2", "LAST");
    assert_eq!(inputs(&ws), ["STRING"]);
    let state = |ws: &Workspace| ws.find(&id).unwrap().extra["extraState"].clone();
    assert_eq!(state(&ws), "<mutation at1=\"false\" at2=\"false\"></mutation>");
    choose(&mut ws, &id, "WHERE2", "FROM_END");
    assert_eq!(state(&ws), "<mutation at1=\"false\" at2=\"true\"></mutation>");
    assert_eq!(ws.find(&id).unwrap().input("AT2")[0].number("NUM"), Some(3.0));
}

#[test]
fn a_new_list_can_shrink_and_grow() {
    let (mut ws, id) = with("lists_create_with");
    let count = |ws: &Workspace| ws.find(&id).unwrap().item_count();
    assert_eq!(count(&ws), Some(3));
    ws.set_items(&id, 5);
    assert_eq!((count(&ws), ws.find(&id).unwrap().inputs.len()), (Some(5), 5));
    ws.set_items(&id, 1);
    assert_eq!((count(&ws), ws.find(&id).unwrap().inputs.len()), (Some(1), 1));
}

#[test]
fn a_list_does_not_go_where_a_number_is_needed() {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let mut make = |name: &str| Block::create(name, &mut id).unwrap();
    let (start, mut wait, mut show) = (make("d123_on_start"), make("d123_wait"), make("d123_show_text"));
    let (list, mut length, empty) = (make("lists_create_empty"), make("lists_length"), make("lists_create_empty"));
    wait.inputs[0].1.block = vec![list];
    length.inputs[0].1.block = vec![empty];
    show.inputs[0].1.block = vec![length];
    let bad = wait.inputs[0].1.block[0].id.clone();
    ws.stacks = vec![vec![start, wait, show]];
    let found: Vec<_> = check(&ws, &References::default()).into_iter().map(|i| (i.block, i.kind)).collect();
    assert_eq!(found, [(bad, IssueKind::WrongType)]);
}

#[test]
fn only_what_blockly_calls_a_loop_can_be_left() {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let var = ws.add_variable("項目");
    let mut make = |name: &str| Block::create(name, &mut id).unwrap();
    let (start, mut each, leave, list) =
        (make("d123_on_start"), make("controls_forEach"), make("controls_flow_statements"), make("lists_create_empty"));
    let own = each.id.clone();
    each.set_variable("VAR", &var);
    ws.stacks = vec![vec![start, each]];
    ws.place(vec![leave], &Place::Input { block: own.clone(), name: "DO".into() }).unwrap();
    ws.place(vec![list], &Place::Input { block: own, name: "LIST".into() }).unwrap();
    assert_eq!(check(&ws, &References::default()), []);
    let code = generate(&ws);
    assert!(code.contains("for (const _ of run.each(\"var1\", [])) {") && code.contains("break;"), "{code}");
}
