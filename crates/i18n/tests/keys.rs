//! T1.2 守門：`assets/locales/` 的翻譯檔能被載入，且 zh-TW 與 en 的 key 集合完全一致、
//! 佔位符（`{name}`）也一致。

use i18n::parse_flat;
use std::collections::BTreeSet;
use std::path::Path;

fn load(lang: &str) -> std::collections::BTreeMap<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/locales").join(format!("{lang}.toml"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("讀取 {}：{e}", path.display()));
    parse_flat(&text).unwrap_or_else(|e| panic!("解析 {}：{e}", path.display()))
}

/// 取出文字中所有 `{name}` 佔位符名稱（排序後的集合）。
fn placeholders(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        out.insert(after[..close].to_string());
        rest = &after[close + 1..];
    }
    out
}

#[test]
fn zh_tw_and_en_have_identical_key_sets() {
    let zh = load("zh-TW");
    let en = load("en");
    let zh_keys: BTreeSet<_> = zh.keys().collect();
    let en_keys: BTreeSet<_> = en.keys().collect();
    assert_eq!(zh_keys, en_keys, "zh-TW 與 en 的 key 必須一致");
    assert!(!zh_keys.is_empty());
}

#[test]
fn placeholders_match_between_languages() {
    let zh = load("zh-TW");
    let en = load("en");
    for (key, zh_text) in &zh {
        let en_text = &en[key];
        assert_eq!(placeholders(zh_text), placeholders(en_text), "key `{key}` 的佔位符不一致");
    }
}

#[test]
fn no_empty_translations() {
    for lang in ["zh-TW", "en"] {
        for (key, text) in load(lang) {
            assert!(!text.trim().is_empty(), "{lang} 的 `{key}` 是空字串");
        }
    }
}
