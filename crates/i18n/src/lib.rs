//! 語系庫：介面文字以 key 查詢（`menu.file`），文字存在 TOML 檔。
//!
//! - 內建語系（`zh-TW`、`en`）取自 `assets/locales/`，以 `include_str!` 編進執行檔。
//! - 外部資料夾（預設為執行檔旁的 `locales/`）的 `*.toml` 會覆蓋同名語系的 key，
//!   也可以新增語系；外部檔只寫想改的幾行也有效。
//! - 查詢順序：當前語系 → `en` → key 本身。不 panic。
//!
//! 本 crate 不依賴 egui 或其他專案 crate，可以單獨測試。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 內建語系：(語系代碼, TOML 內容)。直接用倉庫根目錄的正式翻譯檔，避免兩份內容分岔。
const BUILTIN: [(&str, &str); 2] = [
    ("zh-TW", include_str!("../../../assets/locales/zh-TW.toml")),
    ("en", include_str!("../../../assets/locales/en.toml")),
];

/// 語系代碼 → (攤平後的 key → 文字)。
type Catalogs = BTreeMap<String, BTreeMap<String, String>>;

/// 快捷鍵提示裡的主要修飾鍵名稱。語系檔寫 `{mod}`，載入時換成這個值。
pub const MOD_KEY: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

pub struct I18n {
    current: String,
    catalogs: Catalogs,
    external_dir: Option<PathBuf>,
    load_errors: Vec<String>,
}

impl I18n {
    /// 載入內建語系，再讀執行檔旁的 `locales/`。外部檔的錯誤存在 [`I18n::load_errors`]。
    pub fn new(default_lang: &str) -> Self {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("locales")));
        Self::with_external_dir(default_lang, dir)
    }

    /// 指定外部資料夾（`None` 表示不讀外部）。測試與特殊部署用。
    pub fn with_external_dir(default_lang: &str, dir: Option<PathBuf>) -> Self {
        let mut i18n = Self {
            current: default_lang.to_string(),
            catalogs: Catalogs::new(),
            external_dir: dir,
            load_errors: Vec::new(),
        };
        let _ = i18n.reload_external();
        i18n
    }

    /// 最近一次載入時的外部檔錯誤（每個壞檔一條：檔名＋原因）。
    pub fn load_errors(&self) -> &[String] {
        &self.load_errors
    }

    pub fn current_lang(&self) -> &str {
        &self.current
    }

    /// 切換語系；不存在的語系代碼不做任何事。
    pub fn set_lang(&mut self, lang: &str) {
        if self.catalogs.contains_key(lang) {
            self.current = lang.to_string();
        }
    }

    /// 所有可用語系代碼（字母排序）。
    pub fn available_langs(&self) -> Vec<String> {
        self.catalogs.keys().cloned().collect()
    }

    /// 指定語系的文字；沒有時照 [`I18n::t`] 找。
    pub fn t_in<'a>(&'a self, lang: &str, key: &'a str) -> &'a str {
        self.catalogs.get(lang).and_then(|m| m.get(key)).map_or_else(|| self.t(key), String::as_str)
    }

    /// 查詢文字：當前語系 → `en` → key 本身。
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        if let Some(v) = self.catalogs.get(&self.current).and_then(|m| m.get(key)) {
            return v;
        }
        if let Some(v) = self.catalogs.get("en").and_then(|m| m.get(key)) {
            return v;
        }
        key
    }

    /// 查詢並替換 `{name}` 佔位符。缺少的參數保留原樣；替換後的值不會再被替換。
    pub fn t_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        fill(self.t(key), args)
    }

    /// 重讀外部資料夾。先在暫存結構完整組好，成功後才換掉目前資料，
    /// 因此外部檔損壞不會清空已載入的內容。回傳成功載入的外部檔數；有壞檔時回傳錯誤清單。
    pub fn reload_external(&mut self) -> Result<usize, Vec<String>> {
        let mut catalogs = builtin_catalogs();
        let mut errors = Vec::new();
        let mut loaded = 0usize;

        if let Some(dir) = self.external_dir.as_deref().filter(|d| d.is_dir()) {
            match read_toml_files(dir) {
                Ok(files) => {
                    for (lang, path) in files {
                        match load_one(&path) {
                            Ok(map) => {
                                catalogs.entry(lang).or_default().extend(map);
                                loaded += 1;
                            }
                            Err(e) => errors.push(format!("{}：{e}", path.display())),
                        }
                    }
                }
                Err(e) => errors.push(format!("{}：{e}", dir.display())),
            }
        }

        // 載入時就換好，畫面每幀查字串時不用再處理
        for map in catalogs.values_mut() {
            for value in map.values_mut() {
                if value.contains("{mod}") {
                    *value = value.replace("{mod}", MOD_KEY);
                }
            }
        }

        if !catalogs.contains_key(&self.current) {
            self.current = "en".to_string();
        }
        self.catalogs = catalogs;
        self.load_errors = errors.clone();
        if errors.is_empty() { Ok(loaded) } else { Err(errors) }
    }
}

/// 逐一掃描 `{name}`，只替換有提供的參數；比逐個 `replace` 安全，值內的 `{x}` 不會被二次替換。
fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match args.iter().find(|(k, _)| *k == name) {
                    Some((_, v)) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

fn builtin_catalogs() -> Catalogs {
    let mut catalogs = Catalogs::new();
    for (lang, text) in BUILTIN {
        // 內建檔由本 crate 自己提供，格式錯誤屬於開發期錯誤，由測試保證不會發生。
        let map = parse_flat(text).expect("內建語系檔格式錯誤");
        catalogs.insert(lang.to_string(), map);
    }
    catalogs
}

/// 列出外部資料夾中的 `*.toml`，回傳（語系代碼＝檔名去掉副檔名, 路徑），依檔名排序。
fn read_toml_files(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
        .filter_map(|p| {
            let lang = p.file_stem()?.to_str()?.to_string();
            Some((lang, p))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

fn load_one(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_flat(&text)
}

/// 解析 TOML 並攤平成 `a.b.c` → 文字。陣列與日期等型別忽略；數字與布林轉成字串。
pub fn parse_flat(text: &str) -> Result<BTreeMap<String, String>, String> {
    let value: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    flatten("", &value, &mut out);
    Ok(out)
}

fn flatten(prefix: &str, value: &toml::Value, out: &mut BTreeMap<String, String>) {
    match value {
        toml::Value::Table(table) => {
            for (k, v) in table {
                let next = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&next, v, out);
            }
        }
        toml::Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        toml::Value::Integer(i) => {
            out.insert(prefix.to_string(), i.to_string());
        }
        toml::Value::Float(f) => {
            out.insert(prefix.to_string(), f.to_string());
        }
        toml::Value::Boolean(b) => {
            out.insert(prefix.to_string(), b.to_string());
        }
        _ => {}
    }
}

#[cfg(test)]
mod mod_key_tests {
    use super::*;

    #[test]
    fn builtin_values_have_no_mod_placeholder_left() {
        let i = I18n::with_external_dir("zh-TW", None);
        for (lang, map) in &i.catalogs {
            for (key, v) in map {
                assert!(!v.contains("{mod}"), "{lang} {key} 仍含 {{mod}}");
            }
        }
    }

    #[test]
    fn zh_undo_hint_uses_cmd_on_macos_and_ctrl_elsewhere() {
        let i = I18n::with_external_dir("zh-TW", None);
        let tip = i.t("help.shortcuts.body");
        if cfg!(target_os = "macos") {
            assert!(tip.contains("Cmd+Z"), "{tip}");
        } else {
            assert!(tip.contains("Ctrl+Z"), "{tip}");
        }
    }

    #[test]
    fn en_undo_hint_uses_cmd_on_macos_and_ctrl_elsewhere() {
        let i = I18n::with_external_dir("en", None);
        let tip = i.t("help.shortcuts.body");
        if cfg!(target_os = "macos") {
            assert!(tip.contains("Cmd+Z"), "{tip}");
        } else {
            assert!(tip.contains("Ctrl+Z"), "{tip}");
        }
    }
}
