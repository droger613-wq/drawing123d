//! 底層的訊息型別（T1.11）：翻譯 key 加上具名參數。
//!
//! geom、engine、session 不產生給使用者看的文字，只回傳 [`Msg`]；
//! 文字由 apps 依目前語系查翻譯表產生。這裡不依賴 i18n，因為 geom 是 L0。
//! key 的命名見 `docs/i18n-keys.md` 的 `err.`／`msg.` 前綴。

use std::fmt;

/// 過渡用 key：[`Msg::raw`] 保留原中文字串，渲染時原樣輸出。T1.11 B6 移除。
pub const RAW_KEY: &str = "raw";

/// 訊息：翻譯 key 加上依呼叫順序排列的具名參數。
#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub key: &'static str,
    pub args: Vec<(&'static str, Arg)>,
}

/// 訊息參數。幾何數值一律 `f64`（AGENTS §3）。
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// 名稱、檔名，或第三方函式庫的原始錯誤文字；不翻譯，原樣放入。
    Text(String),
    /// 幾何數值與小數位數。精度由底層指定，不寫進譯文。
    Num(f64, u8),
    Int(i64),
    /// 標籤或列舉的翻譯 key；渲染時才查表，底層不持有中文。
    Key(&'static str),
    /// 下層的訊息（對應舊的 `"{e}"`）。
    Msg(Box<Msg>),
}

impl Msg {
    /// 沒有參數的訊息。
    pub fn new(key: &'static str) -> Self {
        Self { key, args: Vec::new() }
    }

    /// 加上一個具名參數；呼叫順序就是參數順序。
    pub fn with(mut self, name: &'static str, arg: Arg) -> Self {
        self.args.push((name, arg));
        self
    }

    /// 過渡用：直接包住中文字串，渲染時原樣輸出。
    pub fn raw(text: impl Into<String>) -> Self {
        Self::new(RAW_KEY).with("text", Arg::Text(text.into()))
    }
}

/// 只給除錯與測試看，不是給使用者看的文字。
impl fmt::Display for Msg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key)?;
        for (name, arg) in &self.args {
            write!(f, " {name}={arg:?}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_has_key_and_no_args() {
        let m = Msg::new("err.step.bad_pointer");
        assert_eq!(m.key, "err.step.bad_pointer");
        assert!(m.args.is_empty());
    }

    #[test]
    fn with_keeps_argument_order() {
        let m = Msg::new("err.x").with("index", Arg::Int(3)).with("len", Arg::Num(1.5, 2));
        assert_eq!(m.args, vec![("index", Arg::Int(3)), ("len", Arg::Num(1.5, 2))]);
    }

    #[test]
    fn raw_wraps_text_under_raw_key() {
        let m = Msg::raw("不是有效的 .123dx");
        assert_eq!(m.key, RAW_KEY);
        assert_eq!(m.args, vec![("text", Arg::Text("不是有效的 .123dx".into()))]);
    }

    #[test]
    fn nested_message_is_kept_as_is() {
        let inner = Msg::new("err.zip.bad_dir");
        let outer = Msg::new("err.dx123.read").with("e", Arg::Msg(Box::new(inner.clone())));
        assert_eq!(outer.args, vec![("e", Arg::Msg(Box::new(inner)))]);
    }

    #[test]
    fn display_is_key_and_args_for_debugging() {
        let m = Msg::new("err.step.bad_pointer").with("index", Arg::Int(2));
        assert_eq!(m.to_string(), "err.step.bad_pointer index=Int(2)");
    }
}
