//! 存檔剖面的操作說明。

use super::{OpDoc, p};

pub const ADD_SECTION: OpDoc = OpDoc {
    name: "add_section",
    summary: "儲存一個剖面（軸向與位置），之後在剖面顯示裡點選就回到這個剖面；同一個場景可以有很多個，存進專案檔。info 的 sections 列出全部。",
    params: &[
        p("name", "string", false, "名稱；省略時自動編號「剖面 1」、「剖面 2」…"),
        p("axis", "string", false, "剖面軸向 x、y 或 z，預設 z（水平剖面）").values(&["x", "y", "z"]),
        p("offset", "number", false, "沿軸向的位置（mm，世界座標），預設 0"),
    ],
    example: r#"{"op":"add_section","name":"一樓平面","axis":"z","offset":1200}"#,
};

pub const EDIT_SECTION: OpDoc = OpDoc {
    name: "edit_section",
    summary: "改存檔的剖面：改名、改軸向或位置，或刪除。",
    params: &[
        p("section", "string", true, "剖面的名稱或 id（也可以用 $別名）"),
        p("name", "string", false, "新名稱"),
        p("axis", "string", false, "剖面軸向 x、y 或 z").values(&["x", "y", "z"]),
        p("offset", "number", false, "沿軸向的位置（mm，世界座標）"),
        p("delete", "bool", false, "true 刪除這個剖面；不能和其他欄位一起用"),
    ],
    example: r#"{"op":"edit_section","section":"一樓平面","offset":1500}"#,
};
