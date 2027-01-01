//! 樓層的操作說明。

use super::{OpDoc, p};

pub const ADD_STOREY: OpDoc = OpDoc {
    name: "add_storey",
    summary: "新增樓層並切過去，之後的新物件都屬於這一層。第一層收下現有的物件；座標照舊是世界座標，樓層地面高度看 info 的 storeys。",
    params: &[
        p("name", "string", false, "名稱；省略時自動編號 1F、2F、B1"),
        p("height", "number", false, "到上一層地面的高度，預設 3000"),
        p("below", "bool", false, "true 加在最下面（地下室），其他樓層不動"),
        p("copy_of", "string", false, "把這一層的全部物件複製到它的正上方，上面的樓層往上移；不能和其他欄位一起用"),
    ],
    example: r#"{"op":"add_storey","height":3200}"#,
};

pub const EDIT_STOREY: OpDoc = OpDoc {
    name: "edit_storey",
    summary: "改樓層。改高度時上面的樓層跟著移動，和樓高一樣高的牆與樓梯也跟著改。",
    params: &[
        p("storey", "string", true, "樓層的名稱或 id"),
        p("name", "string", false, "新名稱"),
        p("height", "number", false, "到上一層地面的高度"),
        p("hidden", "bool", false, "true 關掉整層的顯示、false 打開"),
        p("delete", "bool", false, "true 刪除樓層，物件不動、併到相鄰的樓層；不能和其他欄位一起用"),
    ],
    example: r#"{"op":"edit_storey","storey":"1F","height":3600}"#,
};

pub const SET_STOREY: OpDoc = OpDoc {
    name: "set_storey",
    summary: "給 ids 時把物件歸到一層（位置不動）；沒給 ids 時切換目前樓層。",
    params: &[
        p("storey", "string", false, "樓層的名稱或 id；省略表示不分樓層"),
        p("ids", "[string]", false, "最上層的物件"),
    ],
    example: r#"{"op":"set_storey","storey":"1F","ids":["$底座"]}"#,
};
