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
    /// 兩個物件碰在一起。
    Hit { objects: Vec<String>, others: Vec<String> },
    /// 物件進入（`inside`）或離開觸發區。
    Zone { objects: Vec<String>, zone: String, inside: bool },
    /// 物件碰到地面。
    Ground { objects: Vec<String> },
    Key { key: String },
    /// 按下畫面上的按鈕。
    Button { name: String },
    /// 回答 [`Ask`]；沒有填就是空白。
    Answer { id: u64, value: String },
}

/// 物理目前的狀況；只含積木會問到的，由 `doc::Doc::logic_setup` 的 `physics` 列出。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Sensed {
    /// mm/s。
    pub speeds: HashMap<String, [f64; 3]>,
    /// 碰在一起的一對；第二項空白是地面。
    pub touching: Vec<(String, String)>,
}

/// 積木要物理做的事。物件可能是群組，裡面每個都要做。
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Physics {
    Run { on: bool },
    Push { object: String, by: [f64; 3] },
    Velocity { object: String, axis: usize, value: f64 },
    Gravity { percent: f64 },
    Body { object: String, moves: bool },
    /// 用來走路：站直、不被摩擦力黏住。
    Walk { object: String },
    Back { object: String },
    /// 全部回到原位。
    Home,
}

/// 積木要鏡頭做的事。`late` 是這件事照理已經開始了幾秒。
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum CameraOrder {
    /// 移到存下來的鏡頭。
    Shot { shot: String, secs: f64, late: f64 },
    /// 播放存下來的鏡頭錄的移動。
    Play { shot: String, secs: f64, late: f64 },
    /// 原地轉向物件。
    Look { object: String, secs: f64, late: f64 },
    /// 拉近幾倍；小於 1 是拉遠。
    Zoom { times: f64, secs: f64, late: f64 },
    /// 玩家能不能轉動（`turn`）或縮放（`zoom`）。
    Player { what: String, on: bool },
    /// 一直跟著物件；`side` 是 `behind`、`side`、`top`、`keep`，
    /// 或 `first`（從物件的眼睛看出去）。
    Follow { object: String, side: String },
    /// 停止跟隨。
    Stay,
}

/// 積木要畫面複製或刪除的物件。
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Spawn {
    /// 把 `object` 複製一份叫 `id`，中心放在 `at` 的中心加上 `offset`（mm）。
    /// 有 `shoot` 時改成從 `at` 的前面朝鏡頭方向射出，每秒這麼多 mm。
    Spawn {
        id: String,
        object: String,
        at: String,
        offset: [f64; 3],
        #[serde(default)]
        shoot: Option<f64>,
    },
    /// 拿掉一個複製品，或這個物件和它全部的複製品。
    Delete { object: String },
}

/// 積木要播的聲音，名稱見 `sound` 的配方。`what` 是 `sound`、`music` 或 `all`。
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Sound {
    Play { sound: String },
    /// 一直重複，換掉正在播的音樂。
    Music { sound: String },
    Stop { what: String },
    /// 0 到 100。
    Volume { what: String, percent: f64 },
}

/// 積木要換場景；和 [`Runner`] 的設定 `carried` 接起來，變數就帶到下一個場景。
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct GoScene {
    /// `場景編號`，或 `場景編號/入口編號`。
    pub entry: String,
    /// 淡出加淡入的秒數。
    pub secs: f64,
    /// 變數名稱 → 值。
    pub vars: serde_json::Map<String, Value>,
}

/// 畫面上的搖桿，都是 -1 到 1。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Stick {
    pub right: f64,
    pub up: f64,
    /// 照鏡頭方向換成的世界方向。
    pub x: f64,
    pub y: f64,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physics: Option<Sensed>,
    /// 有搖桿時才給。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stick: Option<Stick>,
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

/// 積木在問使用者；回答前那一串停著等，其他的照常。
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Ask {
    pub id: u64,
    pub text: String,
    /// 要填數字。
    pub number: bool,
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
    pub ask: Option<Ask>,
    pub physics: Vec<Physics>,
    pub camera: Vec<CameraOrder>,
    pub objects: Vec<Spawn>,
    pub sounds: Vec<Sound>,
    #[serde(default)]
    pub scene: Option<GoScene>,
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
    /// `setup` 是 `{code, nodes, clips, physics?, own?, carried?}`，由 `doc::Doc::logic_setup` 產生。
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
