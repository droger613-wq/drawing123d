//! 每一幀的輸入與輸出，以及執行中的一份積木。

use crate::engine::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// 執行程式；`export ` 是給檢視器打包用的，這裡當一般程式碼執行。
const RUNTIME: &str = include_str!("../assets/runtime.js");

/// 使用者做的事。`objects` 是點到的物件與它外層的群組。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    Click { objects: Vec<String> },
    DragStart { objects: Vec<String> },
    DragEnd { objects: Vec<String> },
    Key { key: String },
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Input {
    /// 離上一幀的秒數。
    pub dt: f64,
    /// 正被手抓住的節點；積木不搶它。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    /// 用手拖到的值。
    pub values: HashMap<String, [f64; 6]>,
    pub events: Vec<Event>,
    /// 第一幀：執行「開始時」。由 [`Runner`] 填。
    pub first: bool,
}

/// 動畫段落目前播到哪裡；`released` 是已改由積木或手移動的節點。
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ClipPose {
    pub id: String,
    pub time: f64,
    pub released: Vec<String>,
}

/// 執行出錯的積木。
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Fault {
    pub block: String,
    pub message: String,
}

/// 一幀的結果。`show`、`color`、`drag` 是（物件, 設定），後來設定的排在後面。
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Output {
    pub values: HashMap<String, [f64; 6]>,
    pub clip: Option<ClipPose>,
    pub show: Vec<(String, bool)>,
    pub color: Vec<(String, String)>,
    pub drag: Vec<(String, bool)>,
    pub text: String,
    /// 這一幀執行到的積木。
    pub steps: Vec<String>,
    /// 還沒做完、停在上面的積木。
    pub active: Vec<String>,
    pub errors: Vec<Fault>,
}

pub struct Runner {
    engine: Engine,
    started: bool,
}

impl Runner {
    /// `setup` 是 `{code, nodes, clips}`，由 `doc::Doc::logic_setup` 產生。
    pub fn new(setup: &Value) -> Result<Self, String> {
        let runtime = RUNTIME.replacen("\nexport function", "\nfunction", 1);
        // 一律以 JSON 文字往返，兩種引擎的行為才會相同
        let source = format!(
            "\"use strict\";\n{runtime}\nconst it = createRuntime(JSON.parse({}));\n\
             return (text) => JSON.stringify(it.step(JSON.parse(text)));",
            Value::from(setup.to_string())
        );
        Ok(Self { engine: Engine::new(&source)?, started: false })
    }

    pub fn step(&mut self, input: Input) -> Result<Output, String> {
        let input = Input { first: !self.started, ..input };
        self.started = true;
        let text = serde_json::to_string(&input).map_err(|e| e.to_string())?;
        serde_json::from_str(&self.engine.step(&text)?).map_err(|e| e.to_string())
    }
}
