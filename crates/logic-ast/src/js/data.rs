//! 文字、清單與顏色的積木。實際的運算在 `runtime.js`，這裡只把選項與輸入照順序傳進去。

use super::{field, number, value};
use crate::Block;

/// 「第幾個」；選了「第一個」這類時沒有這格，執行時也不看。
fn at(b: &Block, name: &str) -> String {
    value(b, name, "1").0
}

fn text(b: &Block, name: &str) -> String {
    value(b, name, "\"\"").0
}

fn list(b: &Block, name: &str) -> String {
    value(b, name, "[]").0
}

/// 沒接東西時是黑色，和 Blockly 相同。
pub(super) fn color(b: &Block, name: &str) -> String {
    value(b, name, "\"#000000\"").0
}

pub(super) fn item(b: &Block) -> String {
    format!("run.listAt({}, {}, {}, {})", list(b, "VALUE"), field(b, "MODE"), field(b, "WHERE"), at(b, "AT"))
}

pub(super) fn set_item(b: &Block) -> String {
    let (mode, place) = (field(b, "MODE"), field(b, "WHERE"));
    format!("run.listSet({}, {mode}, {place}, {}, {})", list(b, "LIST"), at(b, "AT"), number(b, "TO"))
}

/// 一段的頭尾。
fn range(b: &Block) -> String {
    format!("{}, {}, {}, {}", field(b, "WHERE1"), at(b, "AT1"), field(b, "WHERE2"), at(b, "AT2"))
}

/// 算式與放進別的算式時需不需要括號；不是這幾類的積木回 `None`。
pub(super) fn value_of(b: &Block) -> Option<(String, bool)> {
    let f = |name: &str| field(b, name);
    let t = |name: &str| text(b, name);
    let l = |name: &str| list(b, name);
    let out = match b.kind.as_str() {
        "logic_null" => "null".into(),
        "text_length" | "lists_length" => format!("run.size({})", t("VALUE")),
        "text_isEmpty" | "lists_isEmpty" => format!("(run.size({}) === 0)", t("VALUE")),
        "text_indexOf" => format!("run.textFind({}, {}, {})", t("VALUE"), t("FIND"), f("END")),
        "text_charAt" => format!("run.textAt({}, {}, {})", t("VALUE"), f("WHERE"), at(b, "AT")),
        "text_getSubstring" => format!("run.textPart({}, {})", t("STRING"), range(b)),
        "text_changeCase" => format!("run.textCase({}, {})", t("TEXT"), f("CASE")),
        "text_trim" => format!("run.textTrim({}, {})", t("TEXT"), f("MODE")),
        "text_count" => format!("run.textCount({}, {})", t("TEXT"), t("SUB")),
        "text_replace" => format!("run.textReplace({}, {}, {})", t("TEXT"), t("FROM"), t("TO")),
        "text_reverse" => format!("run.textReverse({})", t("TEXT")),
        "text_prompt_ext" => return Some((ask(b, &t("TEXT")), true)),
        "text_prompt" => return Some((ask(b, &f("TEXT")), true)),
        "lists_create_empty" => "[]".into(),
        "lists_create_with" => {
            let parts: Vec<String> =
                (0..b.item_count().unwrap_or(0)).map(|i| value(b, &format!("ADD{i}"), "null").0).collect();
            format!("[{}]", parts.join(", "))
        }
        "lists_repeat" => format!("run.listRepeat({}, {})", value(b, "ITEM", "null").0, number(b, "NUM")),
        "lists_getIndex" => item(b),
        "lists_indexOf" => format!("run.listFind({}, {}, {})", l("VALUE"), number(b, "FIND"), f("END")),
        "lists_getSublist" => format!("run.listPart({}, {})", l("LIST"), range(b)),
        "lists_reverse" => format!("run.listReverse({})", l("LIST")),
        "lists_sort" => format!("run.listSort({}, {}, {})", l("LIST"), f("TYPE"), f("DIRECTION")),
        "lists_split" if b.text("MODE") == "JOIN" => format!("run.listJoin({}, {})", l("INPUT"), t("DELIM")),
        "lists_split" => format!("run.textSplit({}, {})", t("INPUT"), t("DELIM")),
        "colour_picker" => f("COLOUR"),
        "colour_random" => "run.colorRandom()".into(),
        "colour_rgb" => format!("run.colorRgb({}, {}, {})", number(b, "RED"), number(b, "GREEN"), number(b, "BLUE")),
        "colour_blend" => {
            let ratio = value(b, "RATIO", "0.5").0;
            format!("run.colorBlend({}, {}, {ratio})", color(b, "COLOUR1"), color(b, "COLOUR2"))
        }
        "math_on_list" => format!("run.listMath({}, {})", f("OP"), l("LIST")),
        _ => return None,
    };
    Some((out, false))
}

/// 問使用者，等他回答。
fn ask(b: &Block, message: &str) -> String {
    format!("yield* run.ask({message}, {})", b.text("TYPE") == "NUMBER")
}
