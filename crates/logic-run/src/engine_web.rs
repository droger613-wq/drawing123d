//! 網頁版：瀏覽器自己的引擎。

use js_sys::Function;
use wasm_bindgen::{JsCast, JsValue};

pub(crate) struct Engine {
    step: Function,
}

impl Engine {
    /// `body` 是函式內容，傳回「收文字、回文字」的函式。
    pub(crate) fn new(body: &str) -> Result<Self, String> {
        let made = Function::new_no_args(body).call0(&JsValue::UNDEFINED).map_err(message)?;
        Ok(Self { step: made.dyn_into().map_err(message)? })
    }

    pub(crate) fn step(&mut self, input: &str) -> Result<String, String> {
        let out = self.step.call1(&JsValue::UNDEFINED, &input.into()).map_err(message)?;
        out.as_string().ok_or_else(|| "執行程式沒有傳回文字".into())
    }
}

/// `new Function` 的語法錯誤不會走到這裡：程式碼是固定的，積木的程式在執行程式裡才編譯。
fn message(e: JsValue) -> String {
    e.dyn_ref::<js_sys::Error>().map_or_else(|| format!("{e:?}"), |e| String::from(e.message()))
}
