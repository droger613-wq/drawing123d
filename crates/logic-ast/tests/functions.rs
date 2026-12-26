//! 自訂函式：改名、改參數時，定義、函式裡的積木與執行它的積木要一致。

use logic_ast::{Block, IssueKind, Place, References, Workspace, check, generate};

const FREE: Place = Place::Free { x: 0.0, y: 0.0 };

fn sample() -> Workspace {
    Workspace::from_json(include_str!("samples/functions.json")).unwrap()
}

fn problems(ws: &Workspace) -> Vec<(String, IssueKind)> {
    check(ws, &References::default()).into_iter().map(|i| (i.block, i.kind)).collect()
}

fn names(ws: &Workspace, id: &str) -> (String, Vec<String>) {
    let b = ws.find(id).unwrap();
    (b.call_name().to_owned(), b.call_params().into_iter().map(str::to_owned).collect())
}

#[test]
fn renaming_a_function_renames_every_call() {
    let mut ws = sample();
    ws.rename_function("f1", "  階乘 ");
    for id in ["k1", "k4"] {
        assert_eq!(names(&ws, id), ("階乘".into(), vec!["n".into()]));
    }
    assert_eq!(names(&ws, "k2").0, "加分");
    // 同名時加數字，空白不改
    ws.rename_function("f2", "階乘");
    assert_eq!((ws.functions()[1].name.as_str(), names(&ws, "k3").0.as_str()), ("階乘 2", "階乘 2"));
    ws.rename_function("f2", " ");
    assert_eq!(ws.functions()[1].name, "階乘 2");
    assert_eq!(problems(&ws), []);
    assert_eq!(Workspace::from_json(&ws.to_json()).unwrap(), ws);
}

#[test]
fn parameters_can_be_added_renamed_and_removed() {
    let mut ws = sample();
    ws.add_param("f2", "倍數");
    let f = ws.functions()[1].clone();
    assert_eq!(f.params.iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), ["n", "倍數"]);
    assert_eq!(ws.find("k2").unwrap().input("ARG1")[0].number("NUM"), Some(0.0));
    ws.add_param("f2", "N");
    assert_eq!(ws.functions()[1].params.len(), 2, "不能和別的參數同名");
    // 只有這個函式的 n 改名；另一個函式和外面的變數不變
    ws.rename_param("f2", 0, "分");
    let f = ws.functions();
    assert_eq!((f[0].params[0].1.as_str(), f[1].params[0].1.as_str()), ("n", "分"));
    assert_eq!(ws.find("g4").unwrap().text("VAR"), f[1].params[0].0);
    assert_eq!(ws.find("g7").unwrap().text("VAR"), "p1");
    assert_eq!(names(&ws, "k3").1, ["分", "倍數"]);
    // 沒在別處用到時直接改名
    let count = ws.variables.len();
    ws.rename_param("f2", 1, "次");
    assert_eq!((ws.variables.len(), names(&ws, "k3").1[1].as_str()), (count, "次"));
    // 拿掉第一個：填的積木移到旁邊，第二格往前
    ws.remove_param("f2", 0);
    assert_eq!(names(&ws, "k3").1, ["次"]);
    assert!(ws.find("k4").is_some() && ws.stacks.iter().any(|s| s[0].id == "k4"));
    assert_eq!(ws.find("k2").unwrap().inputs.len(), 1);
    assert!(ws.functions()[0].params.len() == 1);
}

#[test]
fn renaming_the_variable_renames_the_parameter() {
    let mut ws = sample();
    ws.rename_variable("p1", "數");
    assert_eq!((ws.functions()[0].params[0].1.as_str(), names(&ws, "k1").1[0].as_str()), ("數", "數"));
    assert_eq!(ws.variable_uses("p1"), 10);
}

#[test]
fn a_copied_function_gets_its_own_name() {
    let mut ws = sample();
    let copy = ws.copy("f1", true);
    let id = copy[0].id.clone();
    ws.place(copy, &FREE).unwrap();
    assert_eq!(ws.functions().last().unwrap().name, "Factorial 2");
    assert_eq!(names(&ws, "k4").0, "Factorial");
    assert!(ws.is_inside("g2", "factorial") && !ws.is_inside("g2", "加分") && !ws.is_inside("s5", "Factorial"));
    // 上下不能接別的積木
    let mut fresh = ws.fresh_ids();
    let home = Block::create("d123_go_home", &mut fresh).unwrap();
    assert!(ws.place(vec![home], &Place::After(id)).is_err());
}

#[test]
fn leaving_early_follows_its_function() {
    let mut ws = sample();
    let leave = ws.take("r2", true);
    ws.place(leave, &Place::Input { block: "f1".into(), name: "STACK".into() }).unwrap();
    assert_eq!(ws.find("r2").unwrap().input("VALUE").len(), 1);
    let leave = ws.take("r1", true);
    ws.place(leave, &Place::Input { block: "f2".into(), name: "STACK".into() }).unwrap();
    assert!(ws.find("r1").unwrap().input("VALUE").is_empty());
    assert_eq!(problems(&ws), [("n2".into(), IssueKind::Loose)], "原本要傳回的值移到旁邊");
}

#[test]
fn broken_calls_are_reported_and_still_run() {
    let mut ws = sample();
    let leave = ws.take("r2", true);
    ws.place(leave, &Place::After("s4".into())).unwrap();
    ws.take("f1", true);
    let list = problems(&ws);
    assert!(list.contains(&("r2".into(), IssueKind::OutsideFunction)), "{list:?}");
    assert!(list.contains(&("k4".into(), IssueKind::BadCall)), "{list:?}");
    assert!(generate(&ws).contains("run.unsupported(\"r2\")"));
    // 停用的函式也不能執行；從別處來的檔案可能有同名的函式
    let mut ws = sample();
    ws.find_mut("f2").unwrap().set_enabled(false);
    assert!(!generate(&ws).contains("加分\", [\"p1\"]"));
    assert_eq!(problems(&ws).iter().filter(|i| i.1 == IssueKind::BadCall).count(), 2);
    let mut ws = sample();
    ws.find_mut("f2").unwrap().set_text("NAME", "FACTORIAL");
    assert!(problems(&ws).contains(&("f2".into(), IssueKind::SameName)));
}
