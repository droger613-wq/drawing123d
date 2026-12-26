//! 編輯器的搬移、刪除、複製。

use logic_ast::{Block, Input, InputKind, Place, Workspace, catalog, fits, generate, position};

const DOOR: &str = include_str!("samples/door.json");

fn door() -> Workspace {
    Workspace::from_json(DOOR).unwrap()
}

fn ids(stack: &[Block]) -> Vec<&str> {
    stack.iter().map(|b| b.id.as_str()).collect()
}

fn into(block: &str, name: &str) -> Place {
    Place::Input { block: block.into(), name: name.into() }
}

#[test]
fn a_block_is_taken_with_or_without_the_ones_below() {
    let mut ws = door();
    let at = position(ws.stacks[0].first());
    assert_eq!(ids(&ws.take("a3", false)), ["a3", "a4"]);
    assert_eq!(ids(&ws.stacks[0]), ["a1", "a2"]);
    // 只拿第一塊時，下面的留在原位
    assert_eq!(ids(&ws.take("a1", true)), ["a1"]);
    assert_eq!(ids(&ws.stacks[0]), ["a2"]);
    assert_eq!(position(ws.stacks[0].first()), at);
    // 迴圈與判斷裡面的
    let mut ws = door();
    assert_eq!(ids(&ws.take("a5", true)), ["a5"]);
    assert_eq!(ids(ws.find("a4").unwrap().input("DO0")), ["a6"]);
    assert!(ws.take("nope", true).is_empty());
}

#[test]
fn blocks_go_where_they_are_dropped() {
    let mut ws = door();
    let s = ws.take("a7", false);
    assert!(ws.find("a4").unwrap().inputs.iter().all(|(n, _)| n != "ELSE"), "空的輸入不留");
    ws.place(s, &Place::After("a2".into())).unwrap();
    assert_eq!(ids(&ws.stacks[0]), ["a1", "a2", "a7", "a3", "a4"]);
    let s = ws.take("a3", true);
    ws.place(s, &into("a4", "DO0")).unwrap();
    assert_eq!(ids(ws.find("a4").unwrap().input("DO0")), ["a3", "a5", "a6"]);
    let s = ws.take("a7", true);
    ws.place(s, &Place::Free { x: 7.4, y: 300.0 }).unwrap();
    assert_eq!(position(ws.stacks.last().unwrap().first()), Some((7.0, 300.0)));
    let s = ws.take("a6", true);
    ws.place(s, &Place::Before("a7".into())).unwrap();
    assert_eq!(ids(ws.stacks.last().unwrap()), ["a6", "a7"]);
    assert_eq!(position(ws.stacks.last().unwrap().first()), Some((7.0, 300.0)));
    assert_eq!(Workspace::from_json(&ws.to_json()).unwrap().stacks, ws.stacks);
    let lost = ws.clone().place(vec![Block::new("d123_go_home", "z")], &Place::After("nope".into()));
    assert_eq!(ids(&lost.unwrap_err()), ["z"], "放不下時還回來");
}

#[test]
fn a_replaced_value_moves_aside_and_the_default_comes_back() {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let wait = Block::create("d123_wait", &mut id).unwrap();
    let (wait_id, first) = (wait.id.clone(), Block::create("math_arithmetic", &mut id).unwrap());
    let second = Block::create("math_number", &mut id).unwrap();
    let (first_id, second_id) = (first.id.clone(), second.id.clone());
    ws.place(vec![wait], &Place::Free { x: 0.0, y: 0.0 }).unwrap();
    ws.place(vec![first], &into(&wait_id, "SECS")).unwrap();
    ws.place(vec![second], &into(&wait_id, "SECS")).unwrap();
    assert_eq!(ids(ws.find(&wait_id).unwrap().input("SECS")), [second_id.as_str()]);
    assert_eq!(ids(&ws.stacks[1]), [first_id.as_str()]);
    ws.take(&second_id, false);
    assert_eq!(ws.find(&wait_id).unwrap().input("SECS")[0].number("NUM"), Some(1.0));
    assert_eq!(ws.parent(&ws.find(&wait_id).unwrap().input("SECS")[0].id).unwrap().id, wait_id);
}

#[test]
fn copies_get_new_numbers() {
    let mut ws = door();
    let copy = ws.copy("a2", false);
    assert_eq!(copy.len(), 3);
    let before = ws.blocks().len();
    ws.place(copy, &Place::Free { x: 0.0, y: 0.0 }).unwrap();
    let mut all: Vec<&str> = ws.blocks().iter().map(|b| b.id.as_str()).collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), ws.blocks().len());
    assert!(all.len() > before);
}

#[test]
fn too_many_layers_are_refused() {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let mut last = Block::create("controls_repeat_ext", &mut id).unwrap();
    let mut outer = last.id.clone();
    ws.place(vec![last], &Place::Free { x: 0.0, y: 0.0 }).unwrap();
    for i in 0..200 {
        last = Block::create("controls_repeat_ext", &mut id).unwrap();
        let next = last.id.clone();
        if ws.place(vec![last], &into(&outer, "DO")).is_err() {
            assert!(i > 40, "{i}");
            assert!(Workspace::from_json(&ws.to_json()).is_ok());
            return;
        }
        outer = next;
    }
    panic!("應該有上限");
}

#[test]
fn every_new_block_is_complete_and_fits_its_place() {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let var = ws.add_variable("分數");
    for d in catalog() {
        let b = Block::create(&d.name, &mut id).unwrap();
        assert_eq!(b.def().map(|x| &x.name), Some(&d.name), "選項決定是哪一種");
        for i in &d.inputs {
            let need = !matches!(i.kind, InputKind::Boolean | InputKind::List | InputKind::Statement);
            assert_eq!(!b.input(&i.name).is_empty(), need, "{} {}", d.name, i.name);
            assert!(b.input(&i.name).iter().all(|x| fits(x.shape().unwrap(), i.kind)));
        }
    }
    let mut set = Block::create("variables_set", &mut id).unwrap();
    set.set_variable("VAR", &var);
    ws.place(vec![set], &Place::Free { x: 0.0, y: 0.0 }).unwrap();
    assert_eq!(ws.variable_uses(&var), 1);
}

#[test]
fn an_empty_branch_does_not_hide_the_next_one() {
    let mut b = Block::new("controls_if", "i");
    b.extra.insert("extraState".into(), serde_json::json!({ "elseIfCount": 2 }));
    let stop = Input { block: vec![Block::new("d123_stop_clip", "s")], ..Input::default() };
    b.inputs.push(("DO2".into(), stop));
    let ws = Workspace { stacks: vec![vec![Block::new("d123_on_start", "e"), b]], ..Workspace::default() };
    let code = generate(&ws);
    assert_eq!(code.matches("} else if (").count(), 2, "{code}");
    assert!(code.contains("run.stopClip()"));
}

#[test]
fn removed_branches_leave_their_blocks_beside() {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let b = Block::create("controls_if", &mut id).unwrap();
    let own = b.id.clone();
    ws.place(vec![b], &Place::Free { x: 0.0, y: 0.0 }).unwrap();
    ws.set_branches(&own, 1, true);
    assert_eq!(ws.find(&own).unwrap().branches(), (1, true));
    for name in ["DO1", "ELSE"] {
        let inner = Block::create("d123_go_home", &mut id).unwrap();
        ws.place(vec![inner], &into(&own, name)).unwrap();
    }
    ws.set_branches(&own, 0, true);
    assert_eq!((ws.find(&own).unwrap().branches(), ws.stacks.len()), ((0, true), 2));
    ws.set_branches(&own, 0, false);
    assert_eq!((ws.stacks.len(), ws.blocks().len()), (3, 3));
    ws.find_mut(&own).unwrap().set_enabled(false);
    assert!(Workspace::from_json(&ws.to_json()).unwrap().find(&own).unwrap().disabled());
}

#[test]
fn nothing_goes_below_a_block_that_leaves_the_loop() {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let mut new = |kind: &str| Block::create(kind, &mut id).unwrap();
    let (repeat, home, wait, leave) = (new("controls_repeat_ext"), new("d123_go_home"), new("d123_wait"), new("controls_flow_statements"));
    let [r, h, w, l] = [&repeat, &home, &wait, &leave].map(|b| b.id.clone());
    ws.place(vec![repeat], &Place::Free { x: 0.0, y: 0.0 }).unwrap();
    ws.place(vec![home, wait], &into(&r, "DO")).unwrap();
    // 插在中間時，下面的移到旁邊
    ws.place(vec![leave], &Place::After(h.clone())).unwrap();
    assert_eq!(ids(ws.find(&r).unwrap().input("DO")), [h.as_str(), l.as_str()]);
    assert_eq!(ids(&ws.stacks[1]), [w.as_str()]);
    assert_eq!(position(ws.stacks[1].first()), Some((40.0, 40.0)));
    let wait = ws.take(&w, false);
    assert!(ws.place(wait, &Place::After(l)).is_err());
}

#[test]
fn joined_parts_can_be_added_and_removed() {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let join = Block::create("text_join", &mut id).unwrap();
    let number = Block::create("math_number", &mut id).unwrap();
    let own = join.id.clone();
    ws.place(vec![join], &Place::Free { x: 0.0, y: 0.0 }).unwrap();
    ws.set_items(&own, 3);
    let b = ws.find(&own).unwrap();
    assert_eq!((b.item_count(), b.input("ADD2")[0].kind.as_str()), (Some(3), "text"));
    ws.place(vec![number], &into(&own, "ADD2")).unwrap();
    ws.set_items(&own, 2);
    assert_eq!((ws.find(&own).unwrap().item_count(), ws.stacks.len()), (Some(2), 2));
    assert_eq!(Workspace::from_json(&ws.to_json()).unwrap().stacks, ws.stacks);
}

#[test]
fn the_divisor_shows_only_when_needed() {
    let mut ws = Workspace::default();
    let mut id = ws.fresh_ids();
    let b = Block::create("math_number_property", &mut id).unwrap();
    let number = Block::create("math_random_int", &mut id).unwrap();
    let own = b.id.clone();
    ws.place(vec![b], &Place::Free { x: 0.0, y: 0.0 }).unwrap();
    let choose = |ws: &mut Workspace, what: &str| {
        ws.find_mut(&own).unwrap().set_text("PROPERTY", what);
        ws.fit_inputs(&own);
        ws.find(&own).unwrap().input("DIVISOR").len()
    };
    assert_eq!(choose(&mut ws, "DIVISIBLE_BY"), 1);
    ws.place(vec![number], &into(&own, "DIVISOR")).unwrap();
    assert_eq!((choose(&mut ws, "PRIME"), ws.stacks.len()), (0, 2), "放進去的積木移到旁邊");
}
