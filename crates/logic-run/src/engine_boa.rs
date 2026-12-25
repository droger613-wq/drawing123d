//! 桌面：內建的 Boa 引擎。

use boa_engine::object::JsObject;
use boa_engine::{Context, JsString, JsValue, Source};

/// 單一迴圈的圈數上限。積木的迴圈會自己讓出畫面，超過代表程式有錯，停下來好過卡死。
const MAX_LOOPS: u64 = 5_000_000;

pub(crate) struct Engine {
    context: Context,
    step: JsObject,
}

impl Engine {
    /// `body` 是函式內容，傳回「收文字、回文字」的函式。
    pub(crate) fn new(body: &str) -> Result<Self, String> {
        let mut context = Context::default();
        context.runtime_limits_mut().set_loop_iteration_limit(MAX_LOOPS);
        let source = format!("(function () {{\n{body}\n}})()");
        let made = context.eval(Source::from_bytes(&source)).map_err(|e| e.to_string())?;
        let step = made.as_callable().ok_or("執行程式沒有傳回函式")?;
        Ok(Self { context, step })
    }

    pub(crate) fn step(&mut self, input: &str) -> Result<String, String> {
        let args = [JsValue::from(JsString::from(input))];
        let out = self.step.call(&JsValue::undefined(), &args, &mut self.context).map_err(|e| e.to_string())?;
        let text = out.as_string().ok_or("執行程式沒有傳回文字")?;
        Ok(text.to_std_string_lossy())
    }
}
