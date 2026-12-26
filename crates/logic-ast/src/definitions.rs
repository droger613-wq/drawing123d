//! 給別的 Blockly 用的積木定義。沒有這些定義時，Blockly 會拒絕開啟含有我們積木的檔案。

use serde_json::{Value, json};

/// 選項在語系檔裡的名稱。
pub fn option_key(label: &str) -> String {
    let name = label.strip_prefix("%{BKY_D123_").map_or(label, |l| l.trim_end_matches('}'));
    name.to_lowercase().replace('#', "")
}

/// 一段 JavaScript，在 Blockly 之後載入就能開啟我們的積木。`tr` 查語系檔 `panel.blocks` 下的文字。
pub fn definitions(tr: &dyn Fn(&str) -> String) -> String {
    let text = include_str!("../assets/blocks.json");
    let list: Vec<Value> = serde_json::from_str(text).expect("內建的積木定義");
    let part = |wanted: &dyn Fn(&Value) -> bool| {
        let blocks: Vec<String> = list.iter().filter(|b| wanted(b)).map(|b| written(b.clone(), tr).to_string()).collect();
        blocks.join(",\n")
    };
    let own = part(&|b| b["d123"]["builtin"] != Value::Bool(true));
    // 顏色積木從 Blockly 11 起要另外裝套件；沒裝時也要打得開
    let plugin = part(&|b| b["d123"]["plugin"] == Value::Bool(true));
    format!(
        "Blockly.defineBlocksWithJsonArray([\n{own}\n]);\n\
         Blockly.defineBlocksWithJsonArray([\n{plugin}\n].filter((b) => !Blockly.Blocks[b.type]));\n"
    )
}

fn written(mut b: Value, tr: &dyn Fn(&str) -> String) -> Value {
    let name = b["type"].as_str().unwrap_or_default().to_lowercase();
    let mut message = tr(&format!("msg.{name}"));
    let args = b["args0"].as_array_mut().map(std::mem::take).unwrap_or_default();
    let args = args.into_iter().enumerate().map(|(i, mut a)| {
        let part = a["name"].as_str().unwrap_or_default().to_owned();
        message = message.replace(&format!("{{{part}}}"), &format!("%{}", i + 1));
        for o in a.get_mut("options").and_then(Value::as_array_mut).into_iter().flatten() {
            let label = o[0].as_str().unwrap_or_default().to_owned();
            if label.starts_with("%{") {
                o[0] = tr(&format!("opt.{}", option_key(&label))).into();
            }
        }
        if a["type"] == "field_colour" {
            // 選顏色的欄位在套件裡，改用打字的
            a = json!({ "type": "field_input", "name": part, "text": a["colour"] });
        }
        if let Some(m) = a.as_object_mut() {
            m.remove("d123");
        }
        a
    });
    b["args0"] = args.collect();
    b["message0"] = message.into();
    b["tooltip"] = tr(&format!("help.{name}")).into();
    if let Some(m) = b.as_object_mut() {
        m.remove("d123");
    }
    b
}
