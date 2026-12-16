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

/// 4x4 的紅色 PNG（材質庫測試用）。
const TINY_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4, 0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147,
    9, 41, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 56, 97, 100, 4, 71, 12, 196, 113, 0, 241, 35, 18, 193, 155, 181,
    36, 192, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn json_of(stdout: &str) -> serde_json::Value {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).expect("標準輸出應為 JSON");
    assert_eq!(v["ok"], true, "{v}");
    v["data"].clone()
}

#[test]
fn material_匯入_列出_匯出_合併_刪除() {
    let dir = test_dir("matlib");
    std::fs::write(dir.join("Brick_Color.png"), TINY_PNG).unwrap();
    std::fs::write(dir.join("Brick_Roughness.png"), TINY_PNG).unwrap();

    // 檢查：自動配槽位＋小圖警告，不寫入
    let (code, stdout, stderr) =
        run(&["--json", "material", "--lib", "lib.json", "check", "Brick_Color.png", "Brick_Roughness.png"], &dir);
    assert_eq!(code, 0, "stderr: {stderr}");
    let d = json_of(&stdout);
    let slots: Vec<&str> = d["images"].as_array().unwrap().iter().map(|i| i["slot"].as_str().unwrap()).collect();
    assert_eq!(slots, ["base_color", "roughness"]);
    assert_eq!(d["advice"]["low"], true);
    assert!(!dir.join("lib.json").exists());

    // 檢查順便畫預覽：方塊，存成 PNG；已存在時要 --force
    let args = ["--json", "material", "--lib", "lib.json", "check", "Brick_Color.png", "Brick_Roughness.png", "--preview", "p.png", "--shape", "cube"];
    let (code, stdout, stderr) = run(&args, &dir);
    assert_eq!(code, 0, "stderr: {stderr}");
    let d = json_of(&stdout);
    assert_eq!(d["preview"]["shape"], "cube");
    assert_eq!(d["preview"]["size"], 512);
    let png = std::fs::read(dir.join("p.png")).unwrap();
    assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert!(!dir.join("lib.json").exists());
    let (code, _, _) = run(&args, &dir);
    assert_ne!(code, 0, "預覽圖已存在、沒加 --force 不應覆寫");
    let mut forced = args.to_vec();
    forced.push("--force");
    let (code, _, stderr) = run(&forced, &dir);
    assert_eq!(code, 0, "stderr: {stderr}");

    // 匯入：合成一個材質
    let (code, stdout, stderr) = run(
        &["--json", "material", "--lib", "lib.json", "import", "Brick_Color.png", "Brick_Roughness.png", "--name", "紅磚"],
        &dir,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    let d = json_of(&stdout);
    assert_eq!(d["imported"][0]["name"], "紅磚");

    let (code, stdout, _) = run(&["--json", "material", "--lib", "lib.json", "list"], &dir);
    assert_eq!(code, 0);
    let d = json_of(&stdout);
    assert_eq!(d["materials"].as_array().unwrap().len(), 1);
    let tex = d["materials"][0]["textures"].as_array().unwrap();
    assert!(tex.contains(&serde_json::json!("base_color")));
    assert!(tex.contains(&serde_json::json!("metallic_roughness")));

    // 匯出 .d123mat → 合併進另一個材質庫
    assert_eq!(run(&["material", "--lib", "lib.json", "export", "--out", "all.d123mat"], &dir).0, 0);
    let (code, stdout, _) = run(&["--json", "material", "--lib", "other.json", "merge", "all.d123mat"], &dir);
    assert_eq!(code, 0);
    assert_eq!(json_of(&stdout)["added"], 1);

    // 刪除（用名稱）；再刪一次找不到
    assert_eq!(run(&["material", "--lib", "other.json", "remove", "紅磚"], &dir).0, 0);
    let (code, _, stderr) = run(&["material", "--lib", "other.json", "remove", "紅磚"], &dir);
    assert_eq!(code, 6, "stderr: {stderr}");
    assert!(stderr.contains("E_NOT_FOUND"));
}

#[test]
fn material_套用到專案_材質跟著存檔_再加回材質庫() {
    let dir = test_dir("matlib-apply");
    std::fs::write(dir.join("Wood_BaseColor.png"), TINY_PNG).unwrap();
    assert_eq!(run(&["material", "--lib", "lib.json", "import", "Wood_BaseColor.png", "--name", "木紋"], &dir).0, 0);
    assert_eq!(run(&["new", "a.d123"], &dir).0, 0);
    std::fs::write(dir.join("ops.json"), ADD_BOX).unwrap();
    assert_eq!(run(&["run", "a.d123", "--ops", "ops.json", "--in-place"], &dir).0, 0);
    let (_, stdout, _) = run(&["--json", "info", "a.d123"], &dir);
    let id = json_of(&stdout)["objects"][0]["id"].as_str().unwrap().to_owned();

    // 沒指定存法是用法錯誤
    assert_eq!(run(&["material", "--lib", "lib.json", "apply", "a.d123", "--material", "木紋", "--id", &id], &dir).0, 2);

    let (code, _, stderr) = run(
        &["material", "--lib", "lib.json", "apply", "a.d123", "--material", "木紋", "--id", &id, "--out", "b.d123"],
        &dir,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    let (_, stdout, _) = run(&["--json", "info", "b.d123"], &dir);
    let d = json_of(&stdout);
    assert_eq!(d["custom_materials"][0]["name"], "木紋");
    assert_eq!(d["custom_materials"][0]["used_by"], 1);
    assert_eq!(d["objects"][0]["material"]["custom"], d["custom_materials"][0]["id"]);

    // 別台電腦：空材質庫從專案把材質加回來
    let (code, stdout, stderr) =
        run(&["--json", "material", "--lib", "new.json", "add-from-file", "b.d123", "--material", "木紋"], &dir);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(json_of(&stdout)["added"], true);
    let (_, stdout, _) = run(&["--json", "material", "--lib", "new.json", "list"], &dir);
    assert_eq!(json_of(&stdout)["materials"][0]["name"], "木紋");
}
