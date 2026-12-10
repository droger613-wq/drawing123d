use i18n::{I18n, parse_flat};
use std::path::PathBuf;

/// 每個測試一個暫存資料夾（以測試名＋程序號區分），結束時刪除。
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("i18n-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }
    fn path(&self) -> PathBuf {
        self.0.clone()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn none() -> I18n {
    I18n::with_external_dir("zh-TW", None)
}

#[test]
fn flatten_nested_tables_numbers_and_bools() {
    let map = parse_flat(
        r#"
[menu]
file = "檔案"
[menu.sub]
deep = "深"
[nums]
count = 3
ratio = 1.5
on = true
[ignored]
list = [1, 2]
"#,
    )
    .unwrap();
    assert_eq!(map.get("menu.file").map(String::as_str), Some("檔案"));
    assert_eq!(map.get("menu.sub.deep").map(String::as_str), Some("深"));
    assert_eq!(map.get("nums.count").map(String::as_str), Some("3"));
    assert_eq!(map.get("nums.ratio").map(String::as_str), Some("1.5"));
    assert_eq!(map.get("nums.on").map(String::as_str), Some("true"));
    assert!(!map.keys().any(|k| k.starts_with("ignored")), "陣列應被忽略");
}

#[test]
fn placeholders_replace_missing_and_repeated() {
    let mut i = none();
    i.set_lang("zh-TW");
    // 內建 zh-TW 的 msg.count = "共 {count} 個物件"
    assert_eq!(i.t_args("msg.count", &[("count", "5")]), "共 5 個物件");
    // 缺參數時保留 {count}
    assert_eq!(i.t_args("msg.count", &[]), "共 {count} 個物件");
    // 同一佔位符出現多次時全部替換（用外部檔設定）
    let dir = Dir::new("repeat");
    dir.write("zh-TW.toml", "[t]\nx = \"{a}-{a}-{b}\"\n");
    let j = I18n::with_external_dir("zh-TW", Some(dir.path()));
    assert_eq!(j.t_args("t.x", &[("a", "1")]), "1-1-{b}");
}

#[test]
fn value_containing_placeholder_is_not_replaced_twice() {
    let dir = Dir::new("twice");
    dir.write("zh-TW.toml", "[t]\nx = \"{a}|{b}\"\n");
    let i = I18n::with_external_dir("zh-TW", Some(dir.path()));
    // a 的值本身含 {b}，不可被再次替換成 B
    assert_eq!(i.t_args("t.x", &[("a", "{b}"), ("b", "B")]), "{b}|B");
}

#[test]
fn falls_back_to_en_then_key() {
    let mut i = none();
    i.set_lang("en");
    assert_eq!(i.t("menu.file.new"), "New Document");
    // 完全不存在的 key 回傳 key 本身
    assert_eq!(i.t("no.such.key"), "no.such.key");

    // 正式檔的兩個語系 key 集合相同，因此用外部檔各補一個「只有單一語系才有」的 key 來測後備。
    let dir = Dir::new("fallback");
    dir.write("zh-TW.toml", "[msg]\nonly_zh = \"只有中文有\"\n");
    dir.write("en.toml", "[msg]\nonly_en = \"English only\"\n");
    let mut j = I18n::with_external_dir("zh-TW", Some(dir.path()));
    // zh-TW 獨有：切到 en 時 en 沒有，退回 key 本身
    assert_eq!(j.t("msg.only_zh"), "只有中文有");
    j.set_lang("en");
    assert_eq!(j.t("msg.only_zh"), "msg.only_zh");
    // en 獨有：當前是 zh-TW 時，zh-TW 沒有，退回 en
    j.set_lang("zh-TW");
    assert_eq!(j.t("msg.only_en"), "English only");
}

#[test]
fn embedded_catalogs_come_from_assets() {
    // 內建語系直接取自 assets/locales/，這裡確認編進去的確實是正式翻譯。
    let i = none();
    assert_eq!(i.available_langs(), vec!["en", "zh-TW"]);
    assert_eq!(i.t("menu.file.new"), "開新檔案");
    assert_eq!(i.t("err.no_selection"), "請先選取物件");
    assert_eq!(i.t_args("msg.count", &[("count", "2")]), "共 2 個物件");
    let mut en = none();
    en.set_lang("en");
    assert_eq!(en.t("menu.file.new"), "New Document");
    assert_eq!(en.t("err.no_selection"), "Select an object first");
    assert_eq!(en.t_args("msg.count", &[("count", "2")]), "2 objects");
}

#[test]
fn external_file_merges_over_builtin() {
    let dir = Dir::new("merge");
    dir.write("zh-TW.toml", "[menu.file]\nnew = \"文件\"\n");
    let i = I18n::with_external_dir("zh-TW", Some(dir.path()));
    assert_eq!(i.t("menu.file.new"), "文件", "外部檔應覆蓋同名 key");
    assert_eq!(i.t("menu.file.save"), "儲存專案", "沒寫的 key 應保留內建值");
    assert!(i.load_errors().is_empty());
}

#[test]
fn external_file_can_add_new_language() {
    let dir = Dir::new("newlang");
    dir.write("ja.toml", "[menu.file]\nnew = \"ファイル\"\n[msg]\ncount = \"{count} 個\"\n");
    let mut i = I18n::with_external_dir("zh-TW", Some(dir.path()));
    assert!(i.available_langs().contains(&"ja".to_string()));
    i.set_lang("ja");
    assert_eq!(i.current_lang(), "ja");
    assert_eq!(i.t("menu.file.new"), "ファイル");
    assert_eq!(i.t_args("msg.count", &[("count", "3")]), "3 個");
    // ja 沒有的 key 退回 en
    assert_eq!(i.t("err.no_selection"), "Select an object first");
}

#[test]
fn broken_external_file_keeps_builtin_and_other_files() {
    let dir = Dir::new("broken");
    dir.write("en.toml", "[menu\nfile = \"壞掉\"\n"); // 語法錯誤
    dir.write("ja.toml", "[menu.file]\nnew = \"ファイル\"\n"); // 正常的檔案仍應載入
    let mut i = I18n::with_external_dir("en", Some(dir.path()));
    let err = i.reload_external().expect_err("壞檔應回報錯誤");
    assert_eq!(err.len(), 1);
    assert!(err[0].contains("en.toml"), "錯誤訊息應指出檔名：{}", err[0]);
    assert_eq!(i.t("menu.file.new"), "New Document", "壞檔不應影響內建英文");
    i.set_lang("ja");
    assert_eq!(i.t("menu.file.new"), "ファイル", "其他外部檔仍應載入");
}

#[test]
fn available_langs_sorted() {
    let dir = Dir::new("sorted");
    dir.write("ko.toml", "[a]\nb = \"c\"\n");
    dir.write("ja.toml", "[a]\nb = \"c\"\n");
    let i = I18n::with_external_dir("zh-TW", Some(dir.path()));
    let langs = i.available_langs();
    let mut sorted = langs.clone();
    sorted.sort();
    assert_eq!(langs, sorted);
    assert_eq!(langs, vec!["en", "ja", "ko", "zh-TW"]);
}

#[test]
fn set_lang_ignores_unknown_language() {
    let mut i = none();
    i.set_lang("zh-TW");
    i.set_lang("xx-YY");
    assert_eq!(i.current_lang(), "zh-TW");
}

#[test]
fn missing_external_directory_does_not_panic() {
    let dir = Dir::new("missing");
    let missing = dir.path().join("does-not-exist");
    let i = I18n::with_external_dir("zh-TW", Some(missing));
    assert_eq!(i.t("menu.file.new"), "開新檔案");
    assert!(i.load_errors().is_empty(), "資料夾不存在不視為錯誤");
}

#[test]
fn reload_picks_up_changed_file() {
    let dir = Dir::new("reload");
    dir.write("zh-TW.toml", "[menu.file]\nnew = \"第一\"\n");
    let mut i = I18n::with_external_dir("zh-TW", Some(dir.path()));
    assert_eq!(i.t("menu.file.new"), "第一");
    dir.write("zh-TW.toml", "[menu.file]\nnew = \"第二\"\n");
    i.reload_external().unwrap();
    assert_eq!(i.t("menu.file.new"), "第二");
}
