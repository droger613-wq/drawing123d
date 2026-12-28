//! 範例檔由真 Blockly 存出（tools/blockly-check），JavaScript 也在那邊實際執行過。

use logic_ast::{
    Block, Category, Input, Issue, IssueKind, LoadError, References, Workspace, catalog, check, def, generate,
    restore_unknown, wrap_unknown,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const DOOR: &str = include_str!("samples/door.json");
const ALL: &str = include_str!("samples/all.json");
const MORE: &str = include_str!("samples/more.json");
const PHYSICS: &str = include_str!("samples/physics.json");
const MATH: &str = include_str!("samples/math.json");
const FUNCTIONS: &str = include_str!("samples/functions.json");
const LISTS: &str = include_str!("samples/lists.json");
const TEXTS: &str = include_str!("samples/texts.json");
const COLORS: &str = include_str!("samples/colors.json");
const FOREIGN: &str = include_str!("samples/foreign.json");
const WRAPPED: &str = include_str!("samples/foreign-wrapped.json");

fn value(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn load(text: &str) -> Workspace {
    Workspace::from_json(text).unwrap()
}

fn refs() -> References {
    let set = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    References {
        objects: set(&["s_door", "s_lamp"]),
        nodes: [("m_1".to_owned(), set(&["rz"])), ("m_2".to_owned(), set(&["tx"]))].into(),
        paths: set(&["m_2"]),
        clips: set(&["clip_1"]),
        ..Default::default()
    }
}

#[test]
fn files_come_back_unchanged() {
    for text in [DOOR, ALL, MORE, MATH, FUNCTIONS, LISTS, TEXTS, COLORS, FOREIGN, WRAPPED, "{}", r#"{"variables":[{"name":"a","id":"b","type":"n"}]}"#] {
        assert_eq!(value(&load(text).to_json()), value(text));
    }
}

#[test]
fn shadow_blocks_and_unusual_data_are_kept() {
    let text = r#"{"blocks":{"languageVersion":0,"blocks":[{"type":"d123_wait","id":"a","collapsed":true,"icons":{"comment":{"text":"x"}},
        "inputs":{"SECS":{"shadow":{"type":"math_number","id":"b","fields":{"NUM":2}}}},"next":{"shadow":{"type":"d123_go_home","id":"c"}}}]}}"#;
    let ws = load(text);
    assert_eq!(value(&ws.to_json()), value(text));
    assert_eq!(ws.stacks[0][0].input("SECS")[0].number("NUM"), Some(2.0));
}

#[test]
fn a_long_chain_can_be_saved_and_opened() {
    let mut ws = Workspace::default();
    let mut stack = vec![Block::new("d123_on_start", "e")];
    stack.extend((0..1000).map(|i| Block::new("d123_go_home", &format!("b{i}"))));
    ws.stacks.push(stack);
    let back = load(&ws.to_json());
    assert_eq!(back.stacks, ws.stacks);
    assert_eq!(generate(&back).matches("run.goHome()").count(), 1000);
}

#[test]
fn broken_files_are_refused_without_crashing() {
    for text in ["", "{", "[1,]", "{\"a\":}", "{\"a\" 1}", "{} x", "\"\\", "{\"blocks\":{\"blocks\":[{\"type\":1}]}}"] {
        assert!(Workspace::from_json(text).is_err(), "{text}");
    }
    assert_eq!(Workspace::from_json("[]"), Err(LoadError::NotBlocks("workspace")));
    assert_eq!(Workspace::from_json(&"[".repeat(100_000)), Err(LoadError::TooDeep));
    // 積木裡再放積木太多層
    let mut b = Block::new("d123_wait", "x");
    for i in 0..80 {
        let mut outer = Block::new("controls_repeat_ext", &format!("r{i}"));
        outer.inputs.push(("DO".into(), Input { block: vec![b], ..Input::default() }));
        b = outer;
    }
    let ws = Workspace { stacks: vec![vec![b]], ..Workspace::default() };
    assert_eq!(Workspace::from_json(&ws.to_json()), Err(LoadError::TooDeep));
}

#[test]
fn missing_and_repeated_ids_are_replaced() {
    let ws = load(r#"{"blocks":{"blocks":[{"type":"d123_go_home","id":"a"},{"type":"d123_go_home","id":"a"},{"type":"d123_go_home"}]}}"#);
    let ids: BTreeSet<&str> = ws.stacks.iter().map(|s| s[0].id.as_str()).collect();
    assert_eq!(ids.len(), 3);
    assert!(ids.contains("a") && !ids.contains(""));
}

/// 佔位積木裡的資料是文字，展開後才能比較。
fn expand(v: &mut Value) {
    match v {
        Value::Object(m) => {
            if let Some(Value::String(s)) = m.get("data")
                && let Ok(inner) = serde_json::from_str(s)
            {
                m.insert("data".into(), inner);
            }
            m.values_mut().for_each(expand);
        }
        Value::Array(l) => l.iter_mut().for_each(expand),
        _ => {}
    }
}

#[test]
fn unknown_blocks_are_wrapped_for_blockly_and_restored() {
    let ws = load(FOREIGN);
    let wrapped = wrap_unknown(&ws);
    let (mut have, mut want) = (value(&wrapped.to_json()), value(WRAPPED));
    want["backpack"] = json!(["kept"]);
    expand(&mut have);
    expand(&mut want);
    assert_eq!(have, want);
    assert_eq!(restore_unknown(&load(&wrapped.to_json())), ws);
    // 不認得的積木執行時回報，其他照常
    let code = generate(&ws);
    assert!(code.contains("run.unsupported(\"a2\");") && code.contains("yield* run.wait(run.unsupported(\"a5\"));"), "{code}");
    let unknown = check(&ws, &refs());
    let ids: Vec<&str> = unknown.iter().filter(|i| i.kind == IssueKind::Unknown).map(|i| i.block.as_str()).collect();
    assert_eq!(ids, ["a2", "a5", "b1"]);
}

#[test]
fn javascript_matches_the_tested_samples() {
    assert_eq!(generate(&load(DOOR)), include_str!("samples/door.js"));
    assert_eq!(generate(&load(ALL)), include_str!("samples/all.js"));
    assert_eq!(generate(&load(MORE)), include_str!("samples/more.js"));
    assert_eq!(generate(&load(PHYSICS)), include_str!("samples/physics.js"));
    assert_eq!(generate(&load(MATH)), include_str!("samples/math.js"));
    assert_eq!(generate(&load(FUNCTIONS)), include_str!("samples/functions.js"));
    assert_eq!(generate(&load(LISTS)), include_str!("samples/lists.js"));
    assert_eq!(generate(&load(TEXTS)), include_str!("samples/texts.js"));
    assert_eq!(generate(&load(COLORS)), include_str!("samples/colors.js"));
}

#[test]
fn names_never_become_code() {
    let mut ws = load(DOOR);
    let evil = "\"); alert(1); (\"\n\u{2028}</script>";
    ws.stacks[0][0].fields.insert("OBJ".into(), evil.into());
    ws.variables[0].name = evil.into();
    let code = generate(&ws);
    assert!(code.contains(r#"object: "\"); alert(1); (\"\n\u2028\u003c/script>" }"#), "{code}");
    assert_eq!(code.lines().count(), include_str!("samples/door.js").lines().count());
}

#[test]
fn good_samples_have_no_issues() {
    assert_eq!(check(&load(DOOR), &refs()), []);
    assert_eq!(check(&load(ALL), &refs()), []);
    assert_eq!(check(&load(MORE), &refs()), []);
    assert_eq!(check(&load(MATH), &refs()), []);
    assert_eq!(check(&load(FUNCTIONS), &refs()), []);
    assert_eq!(check(&load(LISTS), &refs()), []);
    assert_eq!(check(&load(TEXTS), &refs()), []);
    assert_eq!(check(&load(COLORS), &refs()), []);
}

#[test]
fn problems_point_at_the_block_and_the_field() {
    let issue = |block: &str, kind, part: &str| Issue { block: block.into(), kind, part: part.into() };
    // 物件與節點刪除、方向被固定
    let mut gone = refs();
    gone.objects.remove("s_lamp");
    gone.paths.clear();
    gone.nodes.insert("m_1".into(), BTreeSet::new());
    let list = check(&load(DOOR), &gone);
    for want in [
        issue("a7", IssueKind::Missing, "OBJ"),
        issue("a5", IssueKind::Missing, "NODE"),
        issue("a2", IssueKind::FixedAxis, "NODE"),
    ] {
        assert!(list.contains(&want), "{want:?} {list:?}");
    }
    let text = r#"{"blocks":{"blocks":[
        {"type":"d123_on_start","id":"e","fields":{"AGAIN":"ignore"}},
        {"type":"d123_on_every","id":"f","fields":{"AGAIN":"x","SECS":0},"next":{"block":{"type":"d123_show","id":"g","fields":{"OBJ":"","SHOW":"on"}}}},
        {"type":"d123_wait","id":"h"},
        {"type":"d123_wait","id":"i","inputs":{"SECS":{"block":{"type":"text","id":"j","fields":{"TEXT":""}}}}}]}}"#;
    let list = check(&load(text), &refs());
    let want = [
        issue("e", IssueKind::EmptyEvent, ""),
        issue("f", IssueKind::BadValue, "SECS"),
        issue("f", IssueKind::BadValue, "AGAIN"),
        issue("g", IssueKind::NotChosen, "OBJ"),
        issue("h", IssueKind::Loose, ""),
        issue("h", IssueKind::EmptyInput, "SECS"),
        issue("i", IssueKind::Loose, ""),
        issue("j", IssueKind::WrongType, ""),
    ];
    assert_eq!(list, want);
    assert!(IssueKind::Loose.is_warning() && !IssueKind::EmptyInput.is_warning());
}

#[test]
fn leaving_a_loop_needs_a_loop() {
    let text = r#"{"blocks":{"blocks":[{"type":"d123_on_start","id":"e","fields":{"AGAIN":"ignore"},"next":{"block":
        {"type":"controls_flow_statements","id":"f","fields":{"FLOW":"BREAK"}}}}]}}"#;
    let ws = load(text);
    let want = Issue { block: "f".into(), kind: IssueKind::OutsideLoop, part: String::new() };
    assert_eq!(check(&ws, &refs()), [want]);
    // 迴圈外寫 break 會讓整份程式讀不進去
    let code = generate(&ws);
    assert!(!code.contains("break") && code.contains("run.unsupported(\"f\")"), "{code}");
}

#[test]
fn disabled_blocks_do_not_run() {
    let mut ws = load(DOOR);
    ws.stacks[0][1].extra.insert("disabledReasons".into(), json!(["MANUALLY_DISABLED"]));
    ws.stacks[1][0].extra.insert("enabled".into(), json!(false));
    let code = generate(&ws);
    assert!(!code.contains("nodeTo") && !code.contains("\"limit\"") && code.contains("run.wait(1)"));
}

#[test]
fn the_catalog_has_the_planned_blocks() {
    let count = |c| catalog().iter().filter(|d| d.category == c).count();
    assert_eq!(
        [Category::Event, Category::Action, Category::Time, Category::Logic].map(count),
        [9, 11, 2, 13]
    );
    assert_eq!([Category::Value, Category::Physics, Category::Function].map(count), [20, 13, 5]);
    assert_eq!([Category::Text, Category::List, Category::Color].map(count), [18, 17, 5]);
    assert!(def("d123_node_to").is_some_and(|d| d.fields.len() == 2 && d.inputs.len() == 2));
}
