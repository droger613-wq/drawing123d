//! 和別的 Blockly、別的專案交換積木。XML 與 JSON 範例由真 Blockly 用同一份內容存出。

use logic_ast::{IssueKind, LoadError, Names, References, Workspace, catalog, check, definitions, generate};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn value(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn read(text: &str) -> Workspace {
    Workspace::read_any(text).unwrap()
}

#[test]
fn old_xml_files_hold_the_same_blocks() {
    let pairs = [
        (include_str!("samples/door.xml"), include_str!("samples/door.json")),
        (include_str!("samples/all.xml"), include_str!("samples/all.json")),
        (include_str!("samples/more.xml"), include_str!("samples/more.json")),
        (include_str!("samples/physics.xml"), include_str!("samples/physics.json")),
        (include_str!("samples/math.xml"), include_str!("samples/math.json")),
        (include_str!("samples/functions.xml"), include_str!("samples/functions.json")),
        (include_str!("samples/lists.xml"), include_str!("samples/lists.json")),
        (include_str!("samples/texts.xml"), include_str!("samples/texts.json")),
        (include_str!("samples/colors.xml"), include_str!("samples/colors.json")),
        (include_str!("samples/camera.xml"), include_str!("samples/camera.json")),
        (include_str!("samples/legacy.xml"), include_str!("samples/legacy.json")),
    ];
    // 變數的先後不影響內容
    let sorted = |mut ws: Workspace| {
        ws.variables.sort_by(|a, b| a.id.cmp(&b.id));
        value(&ws.to_json())
    };
    for (xml, json) in pairs {
        // XML 不記沒用到的變數
        let mut want = read(json);
        want.variables = want.variables.iter().filter(|v| want.variable_uses(&v.id) > 0).cloned().collect();
        assert_eq!(generate(&read(xml)), generate(&want));
        assert_eq!(sorted(read(xml)), sorted(want));
    }
}

#[test]
fn variables_without_a_number_are_found_by_name() {
    // 2017 年以前的檔案沒有變數表
    let ws = read(
        r#"<xml><block type="math_change"><field name="VAR">Item</field></block>
        <block type="variables_get"><title name="VAR">item</title></block>
        <block type="procedures_defnoreturn"><mutation><arg name="x"/></mutation><field name="NAME">f</field></block>
        <block type="their_block"><mutation a="1&quot;"/><field name="N">5</field></block></xml>"#,
    );
    let names: Vec<&str> = ws.variables.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["Item", "x"]);
    assert_eq!(ws.stacks[0][0].text("VAR"), ws.stacks[1][0].text("VAR"));
    assert_eq!(ws.functions()[0].params, [(ws.variables[1].id.clone(), "x".to_owned())]);
    let theirs = &ws.stacks[3][0];
    assert_eq!((theirs.text("N"), &theirs.extra["extraState"]), ("5", &json!("<mutation a=\"1&quot;\"></mutation>")));
    assert_eq!(ws.unknown_kinds(), BTreeMap::from([("their_block".to_owned(), 1)]));
}

#[test]
fn single_blocks_and_older_notes_are_read() {
    let one = r#"{"type":"text_join","id":"a","extraState":"<mutation items=\"4\"></mutation>"}"#;
    for text in [one.to_owned(), format!("[{one}]"), format!("\u{feff} {{\"blocks\":{{\"blocks\":[{one}]}}}}")] {
        let ws = read(&text);
        assert_eq!((ws.stacks.len(), ws.stacks[0][0].item_count()), (1, Some(4)), "{text}");
    }
}

#[test]
fn other_files_are_refused_without_crashing() {
    let deep = "<block type=\"math_single\"><value name=\"NUM\">".repeat(100);
    let deep = format!("<xml>{deep}{}</xml>", "</value></block>".repeat(100));
    assert_eq!(Workspace::read_any(&deep), Err(LoadError::TooDeep));
    assert!(Workspace::read_any(&"<xml><block type=\"a\"><next>".repeat(20_000)).is_err());
    for text in ["", "<", "<html></html>", "<xml><block/></xml>", "<!DOCTYPE x [<!ENTITY a \"b\">]><xml>&a;</xml>", "PK\u{3}", "[1]"] {
        assert!(Workspace::read_any(text).is_err(), "{text}");
    }
    assert!(read("<xml/>").stacks.is_empty());
}

#[test]
fn a_program_without_events_gets_a_start() {
    let text = r#"{"blocks":{"blocks":[
        {"type":"text_print","id":"b","x":10,"y":300},
        {"type":"procedures_defnoreturn","id":"f","x":400,"y":0,"fields":{"NAME":"f"}},
        {"type":"text_print","id":"a","x":20,"y":20,"next":{"block":{"type":"text_print","id":"a2"}}},
        {"type":"math_number","id":"n","x":0,"y":900}]}}"#;
    let mut ws = read(text);
    assert!(ws.add_start());
    let kinds: Vec<&str> = ws.stacks[0].iter().map(|b| b.id.as_str()).collect();
    assert_eq!(kinds[1..], ["a", "a2", "b"], "照上下順序執行");
    assert_eq!((ws.stacks[0][0].kind.as_str(), &ws.stacks[0][0].extra["x"]), ("d123_on_start", &json!(20)));
    assert!(ws.stacks[0][1..].iter().all(|b| !b.extra.contains_key("x")));
    assert_eq!(ws.stacks.len(), 3);
    assert!(!ws.add_start(), "已經有事件");
    // 開頭不認得，可能是別家的事件
    let mut theirs = read(r#"[{"type":"event_whenflagclicked"},{"type":"text_print"}]"#);
    assert!(!theirs.add_start());
}

fn names(objects: &[(&str, &str)], nodes: &[(&str, &str)]) -> Names {
    let list = |l: &[(&str, &str)]| l.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect();
    Names { objects: list(objects), nodes: list(nodes), clips: BTreeMap::new() }
}

#[test]
fn objects_are_matched_by_name_in_another_project() {
    let door = read(include_str!("samples/door.json"));
    let text = door.export(&names(&[("s_door", "門"), ("s_lamp", "燈"), ("s_9", "沒用到")], &[("m_1", "門"), ("m_2", "車")]));
    assert_eq!(value(&text)["d123"], json!({ "objects": { "s_door": "門", "s_lamp": "燈" }, "nodes": { "m_1": "門", "m_2": "車" } }));
    // 同一個專案：完全不變
    let mut same = read(&text);
    assert_eq!(same.relink(&names(&[("s_door", "門"), ("s_lamp", "燈")], &[("m_1", "門"), ("m_2", "車")])), 0);
    assert_eq!(same, door);
    // 別的專案：編號剛好相同但名稱不同的不能沿用；兩個同名時不猜
    let mut other = read(&text);
    let lost = other.relink(&names(&[("s_door", "燈"), ("s_1", "門")], &[("m_1", "門"), ("a", "車"), ("b", "車")]));
    let fields = |kind: &str, field: &str| -> Vec<String> {
        other.blocks().iter().filter(|b| b.kind == kind).map(|b| b.text(field).to_owned()).collect()
    };
    assert_eq!(fields("d123_on_click", "OBJ"), ["s_1"]);
    assert_eq!(fields("d123_set_color", "OBJ"), ["s_door", "s_door"]);
    assert_eq!((fields("d123_node_to", "NODE"), fields("d123_path_to", "NODE")), (vec!["m_1".to_owned()], vec![String::new()]));
    assert_eq!(lost, 1);
    // 沒記名稱的檔案照原來的編號
    let mut plain = door.clone();
    assert_eq!((plain.relink(&Names::default()), &plain), (0, &door));
}

#[test]
fn a_file_joins_the_blocks_already_here() {
    let text = include_str!("samples/functions.json");
    let mut ws = read(text);
    let (blocks, functions, variables) = (ws.blocks().len(), ws.functions().len(), ws.variables.len());
    let before = check(&ws, &References::default());
    // 變數編號相同但名稱不同：不是同一個
    let mut other = read(text);
    let id = other.variables[0].id.clone();
    other.rename_variable(&id, "另一個");
    ws.absorb(other);
    assert_eq!((ws.blocks().len(), ws.functions().len(), ws.variables.len()), (blocks * 2, functions * 2, variables + 1));
    let ids: std::collections::BTreeSet<&str> = ws.blocks().iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids.len(), blocks * 2);
    let after = check(&ws, &References::default());
    assert_eq!(after.len(), before.len() * 2, "{after:?}");
    assert!(after.iter().all(|i| !matches!(i.kind, IssueKind::SameName | IssueKind::BadCall | IssueKind::Missing)));
    assert_eq!(read(&ws.to_json()), ws);
}

#[test]
fn definitions_match_the_file_tested_in_blockly() {
    let tr = |key: &str| {
        let Some(name) = key.strip_prefix("msg.") else { return key.to_owned() };
        let d = catalog().iter().find(|d| d.name.to_lowercase() == name).unwrap();
        let parts = d.fields.iter().map(|f| &f.name).chain(d.inputs.iter().map(|i| &i.name));
        parts.fold(name.to_owned(), |text, part| format!("{text} {{{part}}}"))
    };
    // 自己的積木，以及沒裝套件時才補上的顏色積木
    let list = |text: &str| -> Vec<Value> {
        let parts = text.split("Blockly.defineBlocksWithJsonArray(").skip(1);
        parts.map(|t| value(&t[..=t.rfind("\n]").unwrap() + 1])).collect()
    };
    assert_eq!(list(&definitions(&tr)), list(include_str!("samples/definitions.js")));
}
