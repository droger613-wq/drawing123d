//! 場景清單操作的說明，由 `catalog::OPS` 引用。

use super::{OpDoc, ParamDoc, p};

const ID: ParamDoc = p("id", "string", true, "場景 id 或名稱（info 的 scenes）");

pub(super) const ADD: OpDoc = OpDoc {
    name: "scene_add",
    summary: "新增一個場景並切過去，之後的操作都作用在新場景。一個 .d123 可以放多個場景，零件庫、孔規格與自訂材質共用；其他操作與 export、snapshot 都只看目前的場景。",
    params: &[p("name", "string", false, "場景名稱，不可重複；省略＝自動編號"), p("copy_id", "string", false, "要複製的場景 id 或名稱（物件、動畫、互動全部複製，物件 id 不變）；省略＝空的場景")],
    example: r#"{"op":"scene_add","name":"廚房","as":"廚房"}"#,
};

pub(super) const DELETE: OpDoc = OpDoc {
    name: "scene_delete",
    summary: "刪除場景與裡面的物件；至少要留一個。刪的是目前的場景時切到隔壁。",
    params: &[ID],
    example: r#"{"op":"scene_delete","id":"廚房"}"#,
};

pub(super) const RENAME: OpDoc = OpDoc {
    name: "scene_rename",
    summary: "改場景名稱。",
    params: &[ID, p("name", "string", true, "新名稱，不可重複")],
    example: r#"{"op":"scene_rename","id":"場景 1","name":"客廳"}"#,
};

pub(super) const MOVE: OpDoc = OpDoc {
    name: "scene_move",
    summary: "調整場景在清單裡的順序。",
    params: &[ID, p("index", "usize", true, "移到第幾個，從 0 起算；超過就放最後")],
    example: r#"{"op":"scene_move","id":"廚房","index":0}"#,
};

pub(super) const START: OpDoc = OpDoc {
    name: "scene_start",
    summary: "設定開場場景。沒設定時是清單的第一個。",
    params: &[ID],
    example: r#"{"op":"scene_start","id":"客廳"}"#,
};

pub(super) const SWITCH: OpDoc = OpDoc {
    name: "scene_switch",
    summary: "切換目前的場景，之後的操作都作用在它；存檔後再打開也停在這裡。",
    params: &[ID],
    example: r#"{"op":"scene_switch","id":"$廚房"}"#,
};
