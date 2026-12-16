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
        "material" => print_material(data),
        "snapshot" => println!(
            "已輸出 {}（{}x{}）",
            data["out"].as_str().unwrap_or_default(),
            data["width"],
            data["height"],
        ),
        "frames" => {
            println!(
                "已輸出 {} 格到 {}（{}x{}，{} fps；本次畫 {} 格、沿用 {} 格）",
                data["frame_count"],
                data["out"].as_str().unwrap_or_default(),
                data["width"],
                data["height"],
                data["fps"].as_str().unwrap_or_default(),
                data["rendered"],
                data["reused"],
            );
            if let Some(d) = data["diagnostics"].as_array().filter(|d| !d.is_empty()) {
                println!("動畫診斷 {} 項（詳見 --json 輸出）", d.len());
            }
        }
        "collide" => print_collide(data),
        "export" => println!(
            "已輸出 {}（{}，{} 位元組）",
            data["out"].as_str().unwrap_or_default(),
            data["format"].as_str().unwrap_or_default(),
            data["bytes"],
        ),
        _ => println!("{}", serde_json::to_string_pretty(data).unwrap_or_default()),
    }
}

/// 材質庫指令的文字輸出。
fn print_material(data: &Value) {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let line = |m: &Value| {
        let textures: Vec<String> =
            m["textures"].as_array().into_iter().flatten().map(|t| s(t)).collect();
        let tex = if textures.is_empty() {
            "無貼圖".to_owned()
        } else {
            format!("貼圖 {}，{}", textures.join("、"), human_bytes(m["texture_bytes"].as_u64().unwrap_or(0)))
        };
        format!("{}  {}  {}（{}）", s(&m["id"]), s(&m["name"]), s(&m["color"]), tex)
    };
    let print_check = |data: &Value| {
        if data["images"].as_array().is_some_and(|a| !a.is_empty()) {
            println!("建議名稱：{}", s(&data["suggested_name"]));
        }
        for img in data["images"].as_array().into_iter().flatten() {
            println!("  {}  {}x{}  → {}", s(&img["file"]), img["size"][0], img["size"][1], s(&img["slot"]));
        }
        for g in data["glb_materials"].as_array().into_iter().flatten() {
            println!("  {}：GLB 材質「{}」", s(&g["file"]), s(&g["name"]));
        }
        for e in data["glb_errors"].as_array().into_iter().flatten() {
            println!("  無法讀取 {}", s(e));
        }
        if data["skipped"].as_u64().unwrap_or(0) > 0 {
            println!("  略過 {} 個不支援的檔案", data["skipped"]);
        }
        if let Some(msg) = data["advice"]["message"].as_str() {
            println!("解析度建議：{msg}");
        }
    };
    match data["action"].as_str().unwrap_or_default() {
        "list" => {
            let list = data["materials"].as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                println!("材質庫是空的（{}）", s(&data["library"]));
            } else {
                println!("材質庫 {}：{} 個材質", s(&data["library"]), list.len());
                for m in &list {
                    println!("  {}", line(m));
                }
            }
        }
        "check" => {
            print_check(data);
            let p = &data["preview"];
            if p.is_object() {
                let shape = if s(&p["shape"]) == "cube" { "方塊" } else { "球" };
                println!("預覽（{shape}，「{}」）存到 {}", s(&p["material"]), s(&p["out"]));
            }
        }
        "import" => {
            print_check(data);
            let size = data["max_size"].as_u64().unwrap_or(0);
            let size = if size == 0 { "保留原圖".to_owned() } else { format!("最長邊 {size}") };
            for m in data["imported"].as_array().into_iter().flatten() {
                println!("已匯入（{size}）：{}", line(m));
            }
        }
        "remove" => println!("已刪除：{}", line(&data["removed"])),
        "export" => println!("已匯出 {} 個材質到 {}", data["count"], s(&data["out"])),
        "merge" => println!("已合併 {}：新增 {} 個，材質庫共 {} 個", s(&data["file"]), data["added"], data["total"]),
        "apply" => println!(
            "已把「{}」套用到 {} 個物件，存到 {}",
            s(&data["material"]["name"]),
            data["ids"].as_array().map_or(0, Vec::len),
            s(&data["out"]),
        ),
        "add_from_file" => println!(
            "{}：{}",
            if data["added"].as_bool().unwrap_or(false) { "已加入材質庫" } else { "已更新材質庫裡的同一個材質" },
            line(&data["material"]),
        ),
        _ => println!("{}", serde_json::to_string_pretty(data).unwrap_or_default()),
    }
}

/// 位元組轉成好讀的大小（與桌面版相同：1 MB 以上用 MB，否則 KB）。
fn human_bytes(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", n.div_ceil(1024))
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
    if let Some(clips) = data["clips"].as_array() {
        print_anim_clips(clips);
        return;
    }
    if let Some(poses) = data["poses"].as_array() {
        print_anim_pose(data, poses);
        return;
    }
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

/// `query --anim`：每段一行，下面每筆動作一行（時間區間、種類、目標）。
fn print_anim_clips(clips: &[Value]) {
    if clips.is_empty() {
        println!("沒有動畫段落");
    }
    for c in clips {
        println!(
            "{}  {}  {} 秒  {}  動作 {}",
            c["id"].as_str().unwrap_or_default(),
            c["name"].as_str().unwrap_or_default(),
            c["duration"],
            c["loop_mode"].as_str().unwrap_or_default(),
            c["actions"].as_array().map(|a| a.len()).unwrap_or(0),
        );
        for a in c["actions"].as_array().into_iter().flatten() {
            let span = match (a["span"]["start"].as_f64(), a["span"]["end"].as_f64()) {
                (Some(s), Some(e)) => format!("{s}–{e} 秒"),
                _ => "停用".to_owned(),
            };
            let targets: Vec<String> = a["targets"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| t["instance_id"].as_str().or(t["id"].as_str()).unwrap_or_default().to_owned())
                .collect();
            println!(
                "  {}  {}  {span}  {}",
                a["id"].as_str().unwrap_or_default(),
                a["type"].as_str().unwrap_or_default(),
                targets.join("、"),
            );
        }
        for d in c["diags"].as_array().into_iter().flatten() {
            println!("  診斷 {}  {}", d["code"].as_str().unwrap_or_default(), d["detail"].as_str().unwrap_or_default());
        }
    }
}

/// `query --clip --t`：每個受控物件一行（世界位置與角度）。
fn print_anim_pose(data: &Value, poses: &[Value]) {
    println!(
        "{}  {} 秒（全長 {} 秒）",
        data["clip"]["name"].as_str().unwrap_or_default(),
        data["t"],
        data["duration"],
    );
    for p in poses {
        let t = &p["target"];
        let id = t["instance_id"].as_str().or(t["id"].as_str()).unwrap_or_default();
        let w = if p["world"].is_null() { &p["local"] } else { &p["world"] };
        println!("  {id}  位置 {}  角度 {}  縮放 {}", vec3(&w["pos"]), vec3(&w["rot_deg"]), vec3(&w["scale"]));
    }
    for d in data["diags"].as_array().into_iter().flatten() {
        println!("  診斷 {}  {}", d["code"].as_str().unwrap_or_default(), d["detail"].as_str().unwrap_or_default());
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

/// 碰撞預覽的文字輸出：結論、各筆接觸與未驗證區間。
fn print_collide(data: &Value) {
    let f = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
    let name = |b: &Value| {
        let n = b["name"].as_str().unwrap_or_default();
        if n.is_empty() { b["id"].as_str().unwrap_or_default().to_owned() } else { n.to_owned() }
    };
    let verdict = match data["verdict"].as_str().unwrap_or_default() {
        "contact" => "有接觸",
        "no_contact" => "播放中沒有碰到",
        _ => "未完全驗證（不算安全通過）",
    };
    println!(
        "段落「{}」{:.3}–{:.3} 秒：{verdict}（{} 對零件、{} 段、{:.0} ms）",
        data["clip"]["name"].as_str().unwrap_or_default(),
        f(&data["t0"]),
        f(&data["t1"]),
        data["stats"]["pairs"],
        data["stats"]["segments"],
        f(&data["stats"]["elapsed_ms"]),
    );
    for e in data["events"].as_array().into_iter().flatten() {
        let kind = match e["kind"].as_str().unwrap_or_default() {
            "initial_overlap" => "起始重疊",
            "initial_touch" => "起始貼合",
            _ => "接觸",
        };
        let mut line = format!(
            "  {:.4} 秒 {kind}：{} ↔ {}（{} 轉 {:.3}°、移 {:.3} mm）",
            f(&e["t"]),
            name(&e["a"]),
            name(&e["b"]),
            name(&e["a"]),
            f(&e["a_motion"]["angle_deg"]),
            f(&e["a_motion"]["travel_mm"]),
        );
        if let Some(p) = e["point"].as_array() {
            line.push_str(&format!(" 位置 ({:.2}, {:.2}, {:.2})", f(&p[0]), f(&p[1]), f(&p[2])));
        }
        if let Some(d) = e["depth"].as_f64() {
            line.push_str(&format!(" 深 {d:.3} mm"));
        }
        println!("{line}");
    }
    for l in data["limitations"].as_array().into_iter().flatten() {
        let why = match l["code"].as_str().unwrap_or_default() {
            "scale_change" => "縮放改變",
            "not_rigid" => "矩陣不是剛體",
            "open_mesh" => "網格不封閉，只檢查表面",
            "no_mesh" => "沒有可用網格",
            "unsupported" => "形狀組合不支援",
            "cancelled" => "已取消",
            other => other,
        };
        let who = if l["body"].is_object() { name(&l["body"]) } else { String::new() };
        println!("  未驗證 {:.3}–{:.3} 秒 {who}：{why}", f(&l["t0"]), f(&l["t1"]));
    }
    println!(
        "  方法：{}，形狀 {}，接觸容差 {} mm，路徑容差 {} mm，三角化弦高 {} mm",
        data["method"]["engine"].as_str().unwrap_or_default(),
        data["method"]["shape"].as_str().unwrap_or_default(),
        data["method"]["contact_tol"],
        data["method"]["path_tol"],
        data["method"]["linear"],
    );
}
