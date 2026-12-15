//! 結果輸出：給人看的文字，或加 `--json` 時的單行 JSON 外殼。

use automation::{envelope, ApiError, ApiResult};
use serde_json::Value;
use std::process::ExitCode;

/// 印出結果並回傳結束碼。成功是 0，失敗依錯誤代碼對應（見 `Code::exit_code`）。
pub fn finish(json: bool, command: &str, result: ApiResult) -> ExitCode {
    if json {
        println!("{}", envelope(&result));
    } else {
        match &result {
            Ok(data) => print_text(command, data),
            Err(e) => print_error(e),
        }
    }
    match &result {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => ExitCode::from(e.code.exit_code()),
    }
}

fn print_text(command: &str, data: &Value) {
    match command {
        "new" => println!("已建立 {}", data["file"].as_str().unwrap_or_default()),
        "info" => {
            if let Some(objects) = data["objects"].as_array() {
                for obj in objects {
                    print_node(obj, 0);
                }
            }
            let c = &data["counts"];
            // 總數須含全部六類（舊版漏加標註、且未列組裝／實例，總數與明細對不起來）
            let n = |k: &str| c[k].as_u64().unwrap_or(0);
            println!(
                "共 {} 個物件（實體 {}、群組 {}、草圖 {}、組裝 {}、實例 {}、標註 {}）",
                n("solid") + n("group") + n("sketch") + n("assembly") + n("instance") + n("annotation"),
                c["solid"],
                c["group"],
                c["sketch"],
                c["assembly"],
                c["instance"],
                c["annotation"],
            );
        }
        "query" => print_query(data),
        "lint" => print_lint(data),
        "run" => print_run(data),
        "ops" => print_ops(data),
        "snapshot" => println!(
            "已輸出 {}（{}x{}）",
            data["out"].as_str().unwrap_or_default(),
            data["width"],
            data["height"],
        ),
        "export" => println!(
            "已輸出 {}（{}，{} 位元組）",
            data["out"].as_str().unwrap_or_default(),
            data["format"].as_str().unwrap_or_default(),
            data["bytes"],
        ),
        _ => println!("{}", serde_json::to_string_pretty(data).unwrap_or_default()),
    }
}

/// lint 報告：摘要一行、每個問題一行（嚴重度／規則／物件／英文訊息，
/// 量測值與門檻附在後面），跳過的檢查也列出來。
fn print_lint(data: &Value) {
    let s = &data["summary"];
    println!(
        "檢查 {} 個物件：錯誤 {}、警告 {}、資訊 {}",
        data["checked_objects"], s["errors"], s["warnings"], s["infos"],
    );
    for issue in data["issues"].as_array().into_iter().flatten() {
        let severity = match issue["severity"].as_str() {
            Some("error") => "錯誤",
            Some("warning") => "警告",
            _ => "資訊",
        };
        let object = issue["object_name"].as_str().unwrap_or_default();
        let object = if object.is_empty() { String::new() } else { format!("（{object}）") };
        let mut measured = String::new();
        if !issue["measured"].is_null() {
            measured.push_str(&format!("［量測 {}", issue["measured"]));
            if !issue["threshold"].is_null() {
                measured.push_str(&format!("，門檻 {}", issue["threshold"]));
            }
            measured.push('］');
        }
        println!(
            "[{severity}] {}{object}：{}{measured}",
            issue["rule"].as_str().unwrap_or_default(),
            issue["message"].as_str().unwrap_or_default(),
        );
        if let Some(hint) = issue["hint"].as_str().filter(|h| !h.is_empty()) {
            println!("  提示：{hint}");
        }
    }
    for skipped in data["skipped"].as_array().into_iter().flatten() {
        println!(
            "跳過 {}：{}",
            skipped["check"].as_str().unwrap_or_default(),
            skipped["reason"].as_str().unwrap_or_default(),
        );
    }
}

/// 操作說明：清單模式每行一個操作；`--detail` 逐個印完整說明；
/// 單一操作直接印完整說明。
fn print_ops(data: &Value) {
    if let Some(list) = data["ops"].as_array() {
        for o in list {
            if o.get("params").is_some() {
                print_op_detail(o);
            } else {
                println!("{}  {}", o["name"].as_str().unwrap_or_default(), o["summary"].as_str().unwrap_or_default());
            }
        }
        return;
    }
    print_op_detail(data);
}

fn print_op_detail(data: &Value) {
    println!("{}：{}", data["name"].as_str().unwrap_or_default(), data["summary"].as_str().unwrap_or_default());
    if let Some(params) = data["params"].as_array() {
        for p in params {
            let req = if p["required"].as_bool().unwrap_or(false) { "必填" } else { "選填" };
            let mut extra = String::new();
            if !p["default"].is_null() {
                extra.push_str(&format!("，預設 {}", p["default"]));
            }
            if let Some(values) = p["enum"].as_array().filter(|v| !v.is_empty()) {
                let joined = values.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join("／");
                extra.push_str(&format!("，可用值 {joined}"));
            }
            println!("  {}（{}，{}{}）  {}", p["name"].as_str().unwrap_or_default(), p["type"].as_str().unwrap_or_default(), req, extra, p["doc"].as_str().unwrap_or_default());
        }
    }
    println!("範例：{}", data["example"]);
}

/// 一個物件一行：`id  類型  名稱`，子物件每層縮排兩格。
fn print_node(node: &Value, depth: usize) {
    let hidden = if node["hidden"].as_bool().unwrap_or(false) { "（隱藏）" } else { "" };
    println!(
        "{}{}  {}  {}{}",
        "  ".repeat(depth),
        node["id"].as_str().unwrap_or_default(),
        node["type"].as_str().unwrap_or_default(),
        node["name"].as_str().unwrap_or_default(),
        hidden,
    );
    if let Some(children) = node["children"].as_array() {
        for child in children {
            print_node(child, depth + 1);
        }
    }
}

/// 每個實體一行；有要求面或邊時，下面每筆一行。
fn print_query(data: &Value) {
    let Some(objects) = data["objects"].as_array() else { return };
    if objects.is_empty() {
        println!("沒有可查的實體");
    }
    for o in objects {
        let id = o["id"].as_str().unwrap_or_default();
        if let Some(err) = o["error"].as_str() {
            println!("{id}  錯誤：{err}");
            continue;
        }
        if o["type"] == "sketch" {
            let regions = o["regions"].as_array().map(|r| r.len()).unwrap_or(0);
            if o["face"].as_bool().unwrap_or(false) {
                println!("{id}  草圖（整個面）  實體 {}", o["entity_count"]);
            } else {
                println!("{id}  草圖  實體 {}  區域 {regions}", o["entity_count"]);
            }
            continue;
        }
        println!(
            "{id}  尺寸 {}×{}×{}  體積 {}  面 {}  邊 {}",
            o["size"][0], o["size"][1], o["size"][2], o["volume"], o["face_count"], o["edge_count"],
        );
        if let Some(faces) = o["faces"].as_array() {
            for f in faces {
                let planar = if f["planar"].as_bool().unwrap_or(false) { "  平面" } else { "" };
                println!(
                    "  面 {}  面積 {}  中心 {}  法向 {}{planar}",
                    f["index"],
                    f["area"],
                    vec3(&f["center"]),
                    vec3(&f["normal"]),
                );
            }
        }
        if let Some(edges) = o["edges"].as_array() {
            for e in edges {
                println!("  邊 {}  長 {}  封閉 {}", e["index"], e["length"], e["closed"]);
            }
        }
        if o["truncated"].as_bool().unwrap_or(false) {
            println!("  （還有更多，用 --offset 取下一頁）");
        }
    }
}

/// 每個結果一行 `N. op：message（新增 …｜移除 …）`，最後說明有沒有存檔。
fn print_run(data: &Value) {
    for r in data["results"].as_array().into_iter().flatten() {
        let n = r["index"].as_u64().unwrap_or(0) + 1;
        let mut extras = Vec::new();
        let created = ids_of(&r["created"]);
        if !created.is_empty() {
            extras.push(format!("新增 {created}"));
        }
        let removed = ids_of(&r["removed"]);
        if !removed.is_empty() {
            extras.push(format!("移除 {removed}"));
        }
        let tail = if extras.is_empty() { String::new() } else { format!("（{}）", extras.join("｜")) };
        println!("{n}. {}：{}{tail}", r["op"].as_str().unwrap_or_default(), r["message"].as_str().unwrap_or_default());
    }
    if data["saved"].as_bool().unwrap_or(false) {
        let target = data["out"].as_str().or(data["file"].as_str()).unwrap_or_default();
        println!("已存到 {target}");
    } else {
        println!("試跑，未存檔");
    }
}

fn ids_of(v: &Value) -> String {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
}

fn vec3(v: &Value) -> String {
    format!("({}, {}, {})", v[0], v[1], v[2])
}

fn print_error(e: &ApiError) {
    let op = match (e.op_index, &e.op_name) {
        (Some(i), Some(name)) => format!("（第 {} 個操作 {name}）", i + 1),
        (Some(i), None) => format!("（第 {} 個操作）", i + 1),
        _ => String::new(),
    };
    let field = e.field.as_ref().map(|f| format!("（欄位 {f}）")).unwrap_or_default();
    eprintln!("錯誤 [{}]{}{}：{}", e.code.as_str(), op, field, e.message);
    if let Some(hint) = &e.hint {
        eprintln!("提示：{hint}");
    }
}
