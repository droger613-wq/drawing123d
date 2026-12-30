//! 把積木轉成 JavaScript。
//!
//! 產生的是函式內容，外面提供 `d123`：
//! - `d123.variables({編號: 名稱})` 宣告變數，`d123.on(事件, 選項, function* (run) {...})` 登記事件。
//! - `run` 屬於那一次執行：停止或重新開始時，舊的 `run` 停在 `yield*`，不影響新的。
//! - 用 generator 而不用 `async`：每一幀由外面推進，在各種 JavaScript 引擎裡順序都相同。
//! - 每塊積木執行前呼叫 `run.step(編號)`，用來發亮，出錯時也知道是哪一塊。
//! - `d123.define(名稱, [參數編號], function* (run) {...})` 登記函式，`yield* run.call(名稱, [值])` 執行。
//! - 迴圈每圈呼叫 `run.turn()`（跑太久才讓出畫面）或 `run.frame()`（一定讓出一個畫面）。
//!
//! 名稱與編號一律以字串傳入，不會變成程式碼。

use crate::catalog::inputs_of;
use crate::foreign::is_statement;
use crate::functions::Function;
use crate::{Block, Workspace};
use serde_json::{Map, Value};
use std::fmt::Write;

mod data;

/// 有錯的積木也產生得出來：缺少的輸入用 0、false 或空字串，不認得的積木執行時回報。
pub fn generate(ws: &Workspace) -> String {
    let mut out = String::new();
    if !ws.variables.is_empty() {
        let names: Map<String, Value> =
            ws.variables.iter().map(|v| (v.id.clone(), Value::from(v.name.as_str()))).collect();
        let pairs: Vec<String> = names.iter().map(|(k, v)| format!("{}: {}", quote(k), quote_value(v))).collect();
        let _ = writeln!(out, "d123.variables({{{}}});", pairs.join(", "));
    }
    for stack in &ws.stacks {
        let Some((first, rest)) = stack.split_first().filter(|(b, _)| !b.disabled()) else { continue };
        if let Some(f) = ws.function(first) {
            define(&mut out, first, &f);
        }
        let Some((event, options)) = event(first) else { continue };
        let again = if first.text("AGAIN") == "restart" { "restart" } else { "ignore" };
        let _ = writeln!(
            out,
            "d123.on(\"{event}\", {{ block: {}, again: \"{again}\"{options} }}, function* (run) {{",
            quote(&first.id)
        );
        statements(&mut out, rest, 1, Around::default());
        out.push_str("});\n");
    }
    out
}

/// 事件名稱與條件。
fn event(b: &Block) -> Option<(&'static str, String)> {
    let object = || format!(", object: {}", field(b, "OBJ"));
    Some(match b.kind.as_str() {
        "d123_on_start" => ("start", String::new()),
        "d123_on_click" => ("click", object()),
        "d123_on_drag_start" => ("dragStart", object()),
        "d123_on_drag_end" => ("dragEnd", object()),
        "d123_on_limit" => {
            ("limit", format!(", node: {}, axis: {}, end: {}", field(b, "NODE"), field(b, "AXIS"), field(b, "END")))
        }
        "d123_on_hit" => ("hit", format!("{}, other: {}", object(), field(b, "OTHER"))),
        "d123_on_zone" => {
            ("zone", format!("{}, zone: {}, inside: {}", object(), field(b, "ZONE"), b.text("WAY") != "out"))
        }
        "d123_on_ground" => ("ground", object()),
        "d123_on_button" => ("button", format!(", name: {}", field(b, "LABEL"))),
        "d123_on_key" => ("key", format!(", key: {}", field(b, "KEY"))),
        "d123_on_every" => ("every", format!(", seconds: {}", b.number("SECS").unwrap_or(1.0).max(0.05))),
        "d123_on_message" => ("message", format!(", message: {}", field(b, "MSG"))),
        _ => return None,
    })
}

fn define(out: &mut String, b: &Block, f: &Function) {
    let params: Vec<String> = f.params.iter().map(|p| quote(&p.0)).collect();
    let _ = writeln!(out, "d123.define({}, [{}], function* (run) {{", function_name(&f.name), params.join(", "));
    statements(out, b.input("STACK"), 1, Around { again: None, function: true });
    if f.returns {
        let _ = writeln!(out, "  run.step({});\n  return {};", quote(&b.id), number(b, "RETURN"));
    }
    out.push_str("});\n");
}

/// 名稱不分大小寫，和 Blockly 相同。
fn function_name(name: &str) -> String {
    quote(&name.to_lowercase())
}

fn run_function(b: &Block) -> String {
    let args: Vec<String> = (0..b.call_params().len()).map(|i| number(b, &format!("ARG{i}"))).collect();
    format!("yield* run.call({}, [{}])", function_name(b.call_name()), args.join(", "))
}

/// 積木外面是什麼。
#[derive(Clone, Copy, Default)]
struct Around<'a> {
    /// 外面那層迴圈每圈結尾要做的事；不在迴圈裡是 `None`。
    again: Option<&'a str>,
    function: bool,
}

fn statements(out: &mut String, stack: &[Block], depth: usize, around: Around) {
    for b in stack.iter().filter(|b| !b.disabled()) {
        let pad = "  ".repeat(depth);
        let _ = writeln!(out, "{pad}run.step({});", quote(&b.id));
        if !is_statement(b) {
            let _ = writeln!(out, "{pad}run.unsupported({});", quote(&b.id));
        } else if b.kind.starts_with("controls_") {
            control(out, b, depth, around);
        } else if b.kind == "procedures_ifreturn" && around.function {
            let back = if b.gives_value() { format!(" {}", number(b, "VALUE")) } else { String::new() };
            let _ = writeln!(out, "{pad}if ({}) return{back};", value(b, "CONDITION", "false").0);
        } else {
            let _ = writeln!(out, "{pad}{};", call(b));
        }
    }
}

fn call(b: &Block) -> String {
    let on = |name: &str, yes: &str| b.text(name) == yes;
    let f = |name: &str| field(b, name);
    let v = |name: &str| value(b, name, "0").0;
    match b.kind.as_str() {
        "d123_node_to" => format!("yield* run.nodeTo({}, {}, {}, {})", f("NODE"), f("AXIS"), v("VALUE"), v("SECS")),
        "d123_path_to" => format!("yield* run.pathTo({}, {}, {})", f("NODE"), v("PCT"), v("SECS")),
        "d123_play_clip" => format!("yield* run.playClip({}, {})", f("CLIP"), !on("WAIT", "none")),
        "d123_stop_clip" => "run.stopClip()".into(),
        "d123_show" => format!("run.show({}, {})", f("OBJ"), !on("SHOW", "off")),
        "d123_set_color" => format!("run.setColor({}, {})", f("OBJ"), f("COLOR")),
        "d123_paint" => format!("run.paint({}, {})", f("OBJ"), data::color(b, "COLOR")),
        "d123_set_drag" => format!("run.setDrag({}, {})", f("OBJ"), !on("DRAG", "off")),
        "d123_show_text" => format!("run.showText({})", value(b, "TEXT", "\"\"").0),
        "d123_spawn" => format!("run.spawn({}, {}, {}, {}, {})", f("OBJ"), f("AT"), v("DX"), v("DY"), v("DZ")),
        "d123_delete" => format!("run.remove({})", f("OBJ")),
        "d123_go_home" => "yield* run.goHome()".into(),
        "d123_camera_to" => format!("yield* run.cameraTo({}, {})", f("SHOT"), v("SECS")),
        "d123_camera_play" => format!("yield* run.cameraPlay({})", f("SHOT")),
        "d123_camera_look" => format!("yield* run.cameraLook({}, {})", f("OBJ"), v("SECS")),
        "d123_camera_zoom" => format!("yield* run.cameraZoom({}, {})", v("SCALE"), v("SECS")),
        "d123_camera_player" => format!("run.cameraPlayer({}, {})", f("WHAT"), !on("ALLOW", "off")),
        "d123_camera_follow" => format!("run.cameraFollow({}, {})", f("OBJ"), f("SIDE")),
        "d123_camera_stay" => "run.cameraStay()".into(),
        "d123_camera_first" => format!("run.firstPerson({}, {})", f("OBJ"), v("SPEED")),
        "d123_sound_play" => format!("run.playSound({})", f("SOUND")),
        "d123_music_play" => format!("run.playMusic({})", f("SOUND")),
        "d123_sound_stop" => format!("run.stopSound({})", f("WHAT")),
        "d123_sound_volume" => format!("run.soundVolume({}, {})", f("WHAT"), v("VOLUME")),
        "d123_stick_drive" => format!("run.stickDrive({}, {})", f("OBJ"), v("SPEED")),
        "d123_go_scene" => format!("run.goScene({}, {})", f("ENTRY"), v("SECS")),
        "d123_wait" => format!("yield* run.wait({})", v("SECS")),
        "d123_broadcast" => format!("run.broadcast({})", f("MSG")),
        "d123_physics" => format!("run.physics({})", !on("RUN", "stop")),
        "d123_shoot" => format!("run.shoot({}, {}, {})", f("OBJ"), f("AT"), v("FAST")),
        "d123_push" => format!("run.push({}, {}, {})", f("OBJ"), f("DIR"), v("SPEED")),
        "d123_set_velocity" => format!("run.setVelocity({}, {}, {})", f("OBJ"), f("AXIS"), v("VALUE")),
        "d123_set_gravity" => format!("run.setGravity({})", v("PCT")),
        "d123_set_body" => format!("run.setBody({}, {})", f("OBJ"), !on("BODY", "fixed")),
        "d123_put_back" => format!("run.putBack({})", f("OBJ")),
        "variables_set" | "variables_set_dynamic" => format!("run.setVar({}, {})", f("VAR"), v("VALUE")),
        "math_change" => format!("run.addVar({}, {})", f("VAR"), v("DELTA")),
        "procedures_callnoreturn" => run_function(b),
        "text_append" => format!("run.appendText({}, {})", f("VAR"), value(b, "TEXT", "\"\"").0),
        "text_print" => format!("run.showText({})", value(b, "TEXT", "\"\"").0),
        "lists_getIndex" => data::item(b),
        "lists_setIndex" => data::set_item(b),
        _ => format!("run.unsupported({})", quote(&b.id)),
    }
}

fn control(out: &mut String, b: &Block, depth: usize, around: Around) {
    let pad = "  ".repeat(depth);
    let line = |out: &mut String, text: &str| {
        let _ = writeln!(out, "{pad}{text}");
    };
    let bool_of = |name: &str| value(b, name, "false");
    match b.kind.as_str() {
        "controls_repeat_ext" | "controls_repeat" => {
            // 巢狀迴圈各有自己的範圍，變數名稱相同也不會混在一起
            let times = b.number("TIMES").map_or_else(|| value(b, "TIMES", "0").0, |n| n.to_string());
            line(out, &format!("for (let i = 0, n = {times}; i < n; i++) {{"));
            repeated(out, b, depth, around, "yield* run.turn();");
        }
        "controls_for" => {
            let number = |name: &str| value(b, name, "0").0;
            let (from, to, by) = (number("FROM"), number("TO"), value(b, "BY", "1").0);
            line(out, &format!("for (const _ of run.count({}, {from}, {to}, {by})) {{", field(b, "VAR")));
            repeated(out, b, depth, around, "yield* run.turn();");
        }
        "controls_forEach" => {
            let list = value(b, "LIST", "[]").0;
            line(out, &format!("for (const _ of run.each({}, {list})) {{", field(b, "VAR")));
            repeated(out, b, depth, around, "yield* run.turn();");
        }
        "controls_flow_statements" => match around.again {
            // 跳到下一圈前也要讓出畫面，否則迴圈可能停不下來
            Some(again) if b.text("FLOW") == "CONTINUE" => {
                line(out, again);
                line(out, "continue;");
            }
            Some(_) => line(out, "break;"),
            None => line(out, &format!("run.unsupported({});", quote(&b.id))),
        },
        "controls_whileUntil" => {
            let test = bool_of("BOOL").0;
            let test = if b.text("MODE") == "UNTIL" { format!("!({test})") } else { test };
            line(out, &format!("while ({test}) {{"));
            repeated(out, b, depth, around, "yield* run.frame();");
        }
        _ => {
            line(out, &format!("if ({}) {{", bool_of("IF0").0));
            statements(out, b.input("DO0"), depth + 1, around);
            // 空的分支不會存進檔案，要看積木有幾個分支，不能看有哪些輸入
            let branches = b.def().map_or(1, |d| {
                inputs_of(b, d).iter().filter(|i| i.name.starts_with("IF")).count()
            });
            for i in 1..branches {
                line(out, &format!("}} else if ({}) {{", bool_of(&format!("IF{i}")).0));
                statements(out, b.input(&format!("DO{i}")), depth + 1, around);
            }
            if !b.input("ELSE").is_empty() {
                line(out, "} else {");
                statements(out, b.input("ELSE"), depth + 1, around);
            }
            line(out, "}");
        }
    }
}

/// 迴圈裡的積木與結尾。
fn repeated(out: &mut String, b: &Block, depth: usize, around: Around, again: &str) {
    let pad = "  ".repeat(depth);
    statements(out, b.input("DO"), depth + 1, Around { again: Some(again), ..around });
    let _ = writeln!(out, "{pad}  {again}\n{pad}}}");
}

/// 輸入的算式，以及放進別的算式時需不需要括號。
fn value(b: &Block, name: &str, default: &str) -> (String, bool) {
    let Some(x) = b.input(name).first().filter(|x| !x.disabled()) else { return (default.into(), false) };
    if let Some(text) = data::value_of(x) {
        return text;
    }
    if x.kind.starts_with("math_") {
        return math(x);
    }
    match x.kind.as_str() {
        "text" => (field(x, "TEXT"), false),
        "variables_get" | "variables_get_dynamic" => (format!("run.getVar({})", field(x, "VAR")), false),
        "d123_node_value" => (format!("run.nodeValue({}, {})", field(x, "NODE"), field(x, "AXIS")), false),
        "d123_stick" => (format!("run.stick({})", field(x, "WAY")), false),
        "d123_speed" => (format!("run.speed({}, {})", field(x, "OBJ"), field(x, "AXIS")), false),
        "d123_touching" => (format!("run.touching({}, {})", field(x, "OBJ"), field(x, "OTHER")), false),
        "d123_touching_ground" => (format!("run.touching({}, \"\")", field(x, "OBJ")), false),
        "d123_min_max" => {
            let how = if x.text("OP") == "MIN" { "min" } else { "max" };
            (format!("run.{how}({}, {})", number(x, "A"), number(x, "B")), false)
        }
        "text_join" => {
            let inputs = x.def().map(|d| inputs_of(x, d)).unwrap_or_default();
            let parts: Vec<String> = inputs.iter().map(|i| value(x, &i.name, "\"\"").0).collect();
            (format!("run.join({})", parts.join(", ")), false)
        }
        "procedures_callreturn" => (run_function(x), true),
        "logic_boolean" => ((x.text("BOOL") == "TRUE").to_string(), false),
        "logic_negate" => (format!("!{}", side(x, "BOOL", "false")), false),
        "logic_ternary" => {
            (format!("{} ? {} : {}", side(x, "IF", "false"), side(x, "THEN", "0"), side(x, "ELSE", "0")), true)
        }
        "logic_compare" => {
            let op = match x.text("OP") {
                "NEQ" => "!=",
                "LT" => "<",
                "LTE" => "<=",
                "GT" => ">",
                "GTE" => ">=",
                _ => "==",
            };
            pair(x, op, "0")
        }
        "logic_operation" => pair(x, if x.text("OP") == "OR" { "||" } else { "&&" }, "false"),
        _ => (format!("run.unsupported({})", quote(&x.id)), false),
    }
}

/// `math_` 開頭的數值積木。
fn math(x: &Block) -> (String, bool) {
    let v = |name: &str| number(x, name);
    let text = match x.kind.as_str() {
        "math_number" => x.number("NUM").unwrap_or(0.0).to_string(),
        "math_arithmetic" => match x.text("OP") {
            "MINUS" => return pair(x, "-", "0"),
            "MULTIPLY" => return pair(x, "*", "0"),
            "DIVIDE" => return pair(x, "/", "0"),
            "POWER" => format!("Math.pow({}, {})", v("A"), v("B")),
            _ => return pair(x, "+", "0"),
        },
        "math_modulo" => return (format!("{} % {}", side(x, "DIVIDEND", "0"), side(x, "DIVISOR", "0")), true),
        "math_round" => {
            let how = match x.text("OP") {
                "ROUNDUP" => "ceil",
                "ROUNDDOWN" => "floor",
                _ => "round",
            };
            format!("Math.{how}({})", v("NUM"))
        }
        "math_single" | "math_trig" => format!("run.math({}, {})", field(x, "OP"), v("NUM")),
        "math_atan2" => format!("run.angle({}, {})", v("X"), v("Y")),
        "math_constant" => match x.text("CONSTANT") {
            "E" => "Math.E".into(),
            "GOLDEN_RATIO" => "((1 + Math.sqrt(5)) / 2)".into(),
            "SQRT2" => "Math.SQRT2".into(),
            "SQRT1_2" => "Math.SQRT1_2".into(),
            "INFINITY" => "Infinity".into(),
            _ => "Math.PI".into(),
        },
        "math_number_property" => {
            format!("run.is({}, {}, {})", field(x, "PROPERTY"), v("NUMBER_TO_CHECK"), v("DIVISOR"))
        }
        "math_constrain" => format!("run.constrain({}, {}, {})", v("VALUE"), v("LOW"), v("HIGH")),
        "math_random_int" => format!("run.randomInt({}, {})", v("FROM"), v("TO")),
        "math_random_float" => "Math.random()".into(),
        _ => format!("run.unsupported({})", quote(&x.id)),
    };
    (text, false)
}

fn number(b: &Block, name: &str) -> String {
    value(b, name, "0").0
}

/// 放進別的算式裡，需要時加括號。
fn side(b: &Block, name: &str, default: &str) -> String {
    let (text, compound) = value(b, name, default);
    if compound { format!("({text})") } else { text }
}

fn pair(b: &Block, op: &str, default: &str) -> (String, bool) {
    (format!("{} {op} {}", side(b, "A", default), side(b, "B", default)), true)
}

fn field(b: &Block, name: &str) -> String {
    quote(b.text(name))
}

fn quote(text: &str) -> String {
    quote_value(&Value::from(text))
}

/// JSON 字串就是 JavaScript 字串；`<` 改寫法，放進網頁時才不會提早結束 `<script>`。
fn quote_value(v: &Value) -> String {
    v.to_string().replace('<', "\\u003c").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029")
}
