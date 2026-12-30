//! 場景清單操作的說明，由 `catalog::OPS` 引用。

use super::{OpDoc, ParamDoc, p};

const ID: ParamDoc = p("id", "string", true, "場景 id 或名稱（info 的 scenes）");

pub(super) const ADD: OpDoc = OpDoc {
    name: "scene_add",
    summary: "新增一個場景並切過去，之後的操作都作用在新場景。一個 .d123 可以放多個場景，零件庫、孔規格與自訂材質共用；其他操作與 export、snapshot 都只看目前的場景。",
    params: &[p("name", "string", false, "場景名稱，不可重複；省略＝自動編號"), p("copy_id", "string", false, "要複製的場景 id 或名稱（物件、動畫、互動全部複製，物件 id 不變）；省略＝空的場景"), p("share", "bool", false, "複製時和來源場景共用模型（形狀、名稱、顏色、材質與孔改了一起變；位置、旋轉、縮放與顯示各場景自己決定）；預設 false＝各自獨立")],
    example: r#"{"op":"scene_add","name":"廚房","as":"廚房"}"#,
};

pub(super) const PLACE: OpDoc = OpDoc {
    name: "scene_place",
    summary: "把目前場景的物件也放進另一個場景，兩邊共用同一個模型：形狀、名稱、顏色、材質與孔改了一起變；位置、旋轉、縮放與顯示各場景自己決定。已經在那裡的不重複放。",
    params: &[
        p("ids", "[string]", true, "目前場景最上層的物件（可以是群組）"),
        p("scene_id", "string", true, "另一個場景的 id 或名稱"),
        p("remove", "bool", false, "true＝從那個場景移出，目前場景的不動"),
    ],
    example: r#"{"op":"scene_place","ids":["$桌"],"scene_id":"$廚房"}"#,
};

pub(super) const UNSHARE: OpDoc = OpDoc {
    name: "scene_unshare",
    summary: "目前場景的物件改成獨立，之後修改不影響其他場景。",
    params: &[p("ids", "[string]", true, "目前場景最上層的物件（可以是群組）")],
    example: r#"{"op":"scene_unshare","ids":["$桌"]}"#,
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
