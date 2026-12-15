//! 端到端測試：實際執行編譯出的 `drawing123d-cli`，檢查結束碼與輸出。

use std::path::{Path, PathBuf};
use std::process::Command;

fn run(args: &[&str], dir: &Path) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_drawing123d-cli"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("d123-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn new_第一次成功_第二次回傳_3() {
    let dir = test_dir("new");
    let (code, _, _) = run(&["new", "a.d123"], &dir);
    assert_eq!(code, 0);
    assert!(dir.join("a.d123").is_file());

    let (code, _, stderr) = run(&["new", "a.d123"], &dir);
    assert_eq!(code, 3, "stderr: {stderr}");
    assert!(stderr.contains("E_EXISTS"));
}

#[test]
fn json_info_是合法的_json_且物件為空() {
    let dir = test_dir("info-json");
    assert_eq!(run(&["new", "a.d123"], &dir).0, 0);

    let (code, stdout, stderr) = run(&["--json", "info", "a.d123"], &dir);
    assert_eq!(code, 0, "stderr: {stderr}");
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).expect("標準輸出應為 JSON");
    assert_eq!(v["ok"], true);
    assert_eq!(v["data"]["objects"], serde_json::json!([]));
}

#[test]
fn json_info_找不到檔案回傳_3_與_e_io() {
    let dir = test_dir("info-missing");
    let (code, stdout, _) = run(&["--json", "info", "不存在.d123"], &dir);
    assert_eq!(code, 3);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).expect("標準輸出應為 JSON");
    assert_eq!(v["error"]["code"], "E_IO");
}

#[test]
fn 沒有子指令回傳_2() {
    let dir = test_dir("no-subcommand");
    let (code, _, _) = run(&[], &dir);
    assert_eq!(code, 2);
}

#[test]
fn help_回傳_0() {
    let dir = test_dir("help");
    let (code, stdout, _) = run(&["--help"], &dir);
    assert_eq!(code, 0);
    assert!(stdout.contains("new"));
}

#[test]
fn json_query_空專案回傳空清單() {
    let dir = test_dir("query-empty");
    assert_eq!(run(&["new", "a.d123"], &dir).0, 0);
    let (code, stdout, stderr) = run(&["--json", "query", "a.d123"], &dir);
    assert_eq!(code, 0, "stderr: {stderr}");
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).expect("標準輸出應為 JSON");
    assert_eq!(v["data"]["objects"], serde_json::json!([]));
}

fn run_with_stdin(args: &[&str], dir: &std::path::Path, input: &str) -> (i32, String, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_drawing123d-cli"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // 寫完立即關閉標準輸入，讓程式讀到結尾
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const ADD_BOX: &str = r#"[{"op":"add_prim","kind":"box"}]"#;

#[test]
fn run_從檔案執行後_info_看到_1_個實體() {
    let dir = test_dir("run-file");
    assert_eq!(run(&["new", "a.d123"], &dir).0, 0);
    std::fs::write(dir.join("ops.json"), ADD_BOX).unwrap();
    let (code, _, stderr) = run(&["run", "a.d123", "--ops", "ops.json", "--out", "b.d123"], &dir);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, stdout, _) = run(&["--json", "info", "b.d123"], &dir);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(v["data"]["objects"].as_array().unwrap().len(), 1);
}

#[test]
fn run_從標準輸入讀取操作清單() {
    let dir = test_dir("run-stdin");
    assert_eq!(run(&["new", "a.d123"], &dir).0, 0);
    let (code, stdout, stderr) = run_with_stdin(&["run", "a.d123", "--ops", "-", "--out", "b.d123"], &dir, ADD_BOX);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("已存到"));
    let (_, stdout, _) = run(&["--json", "info", "b.d123"], &dir);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(v["data"]["objects"].as_array().unwrap().len(), 1);
}

#[test]
fn run_第二步錯誤回傳_6_且不寫出檔案() {
    let dir = test_dir("run-error");
    assert_eq!(run(&["new", "a.d123"], &dir).0, 0);
    let ops = r#"[{"op":"add_prim","kind":"box"},{"op":"translate","ids":["nope"],"delta":[1,0,0]}]"#;
    std::fs::write(dir.join("ops.json"), ops).unwrap();
    let (code, stdout, _) = run(&["--json", "run", "a.d123", "--ops", "ops.json", "--out", "b.d123"], &dir);
    assert_eq!(code, 6);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(v["error"]["op_index"], 1);
    assert!(!dir.join("b.d123").exists());
}

#[test]
fn run_沒給輸出方式回傳_2() {
    let dir = test_dir("run-no-mode");
    assert_eq!(run(&["new", "a.d123"], &dir).0, 0);
    std::fs::write(dir.join("ops.json"), ADD_BOX).unwrap();
    let (code, _, _) = run(&["run", "a.d123", "--ops", "ops.json"], &dir);
    assert_eq!(code, 2);
}

#[test]
fn run_帶_bom_的_ops_json_可以讀() {
    let dir = test_dir("run-bom");
    assert_eq!(run(&["new", "a.d123"], &dir).0, 0);
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(ADD_BOX.as_bytes());
    std::fs::write(dir.join("ops.json"), bytes).unwrap();
    let (code, stdout, stderr) = run(&["run", "a.d123", "--ops", "ops.json", "--dry-run"], &dir);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("試跑"));
}

#[test]
fn lint_空專案_error_結束碼非_0_乾淨方塊_0_strict_warning_非_0() {
    let dir = test_dir("lint");
    assert_eq!(run(&["new", "a.d123"], &dir).0, 0);
    // 空專案：empty_document 是 error 級
    let (code, stdout, _) = run(&["--json", "lint", "a.d123"], &dir);
    assert_eq!(code, 1, "stdout: {stdout}");
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(v["ok"], true);
    assert!(v["data"]["summary"]["errors"].as_u64().unwrap() >= 1);
    assert!(
        v["data"]["issues"].as_array().unwrap().iter().any(|i| i["rule"] == "empty_document"),
        "{v}"
    );

    // 薄板：thin_wall warning，預設結束碼 0、--strict 非 0
    let ops = r#"[{"op":"add_prim","kind":"box","params":{"w":60,"d":40,"h":0.8}}]"#;
    std::fs::write(dir.join("ops.json"), ops).unwrap();
    assert_eq!(run(&["run", "a.d123", "--ops", "ops.json", "--in-place"], &dir).0, 0);
    let (code, stdout, _) = run(&["--json", "lint", "a.d123"], &dir);
    assert_eq!(code, 0, "stdout: {stdout}");
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(v["data"]["summary"]["errors"], 0);
    assert!(v["data"]["summary"]["warnings"].as_u64().unwrap() >= 1);
    let (code, _, _) = run(&["lint", "a.d123", "--strict"], &dir);
    assert_eq!(code, 1);
    // 門檻覆寫放寬後 strict 也通過（no_material 只是 info）
    let (code, stdout, _) = run(&["lint", "a.d123", "--strict", "--min-wall", "0.5"], &dir);
    assert_eq!(code, 0, "stdout: {stdout}");
}
