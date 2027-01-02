//! 圖紙排版的操作說明。

use super::{OpDoc, p};

pub const ADD_SHEET: OpDoc = OpDoc {
    name: "add_sheet",
    summary: "建立一張圖紙：紙張、方向、比例與標題欄，加上平面／立面／剖面視圖，存進專案檔。視圖位置是紙上座標（mm，原點左下角，pos 是視圖左下角）。info 的 sheets 列出全部；之後用 export_sheet 輸出 SVG／DXF／PDF。被圖紙引用的剖面不能刪除。",
    params: &[
        p("name", "string", false, "名稱；省略時自動編號「圖紙 1」、「圖紙 2」…"),
        p("paper", "string", false, "紙張 a4、a3、a2 或 a1，預設 a3").default("\"a3\"").values(&["a4", "a3", "a2", "a1"]),
        p("landscape", "bool", false, "true 橫式，預設 false 直式").default("false"),
        p("scale", "number", false, "比例分母，50 表示 1:50，預設 50").default("50"),
        p("title", "string", false, "標題欄標題；省略或空字串用圖紙名稱"),
        p("subtitle", "string", false, "標題欄副標題"),
        p("views", "[object]", false, "視圖清單，每個是 {kind, storey, dir, section, pos, scale}：kind 是 plan（平面，可給 storey 樓層名稱或 id，省略用目前樓層；剖高是樓層地面＋1200）／elevation（立面，dir 是 front／back／left／right，預設 front）／section（剖面，要給 section 剖面名稱或 id，也可以用 $別名）；pos 是紙上左下角 [x, y]（mm），省略時依序號排格位 [15+(i%2)*190, 15+(i/2)*130]；scale 省略用圖紙比例"),
    ],
    example: r#"{"op":"add_sheet","name":"一樓圖","paper":"a3","landscape":true,"scale":50,"views":[{"kind":"plan","storey":"1F","pos":[15,160]},{"kind":"elevation","dir":"front","pos":[15,30]},{"kind":"section","section":"縱剖面","pos":[220,160]}],"as":"圖紙"}"#,
};

pub const EDIT_SHEET: OpDoc = OpDoc {
    name: "edit_sheet",
    summary: "改圖紙：名稱、紙張、方向、比例、標題欄，或加一個視圖（可與其他欄位一起用）；remove_view、move_view、add_dim、remove_dim 與 delete 要單獨用。尺寸綁視圖、跟著視圖移動，文字以距離乘視圖比例自動算。",
    params: &[
        p("sheet", "string", true, "圖紙的名稱或 id（也可以用 $別名）"),
        p("name", "string", false, "新名稱"),
        p("paper", "string", false, "紙張 a4、a3、a2 或 a1").values(&["a4", "a3", "a2", "a1"]),
        p("landscape", "bool", false, "true 橫式、false 直式"),
        p("scale", "number", false, "比例分母，50 表示 1:50"),
        p("title", "string", false, "標題欄標題；空字串表示用圖紙名稱"),
        p("subtitle", "string", false, "標題欄副標題"),
        p("add_view", "object", false, "加一個視圖，格式同 add_sheet 的 views 每一項；pos 省略時依加入後的序號排格位 [15+(i%2)*190, 15+(i/2)*130]"),
        p("remove_view", "string", false, "移除這個視圖（視圖 id，用 info 的 sheets 查）；要單獨用，綁它的尺寸一併移除"),
        p("move_view", "object", false, "{view, pos}：把視圖移到紙上座標 pos（mm）；要單獨用"),
        p("add_dim", "object", false, "{view, a, b, offset}：加尺寸，a／b 相對視圖左下角（紙上 mm）、offset 尺寸線偏移預設 8；要單獨用"),
        p("remove_dim", "string", false, "移除這個尺寸（尺寸 id，用 info 的 sheets 查）；要單獨用"),
        p("delete", "bool", false, "true 刪除這張圖紙；不能和其他欄位一起用").default("false"),
    ],
    example: r#"{"op":"edit_sheet","sheet":"$圖紙","add_view":{"kind":"elevation","dir":"back","pos":[220,30]}}"#,
};

pub const EXPORT_SHEET: OpDoc = OpDoc {
    name: "export_sheet",
    summary: "把圖紙輸出成 SVG／DXF／PDF（含圖框、標題欄與全部視圖）。SVG 紙張尺寸以 mm 宣告；DXF 單位 mm、紙上座標 1:1、圖層對應標記、尺寸是 DIMENSION 物件；PDF 紙張尺寸 1:1、中文可選取／搜尋。給 path 就寫檔、訊息帶路徑；svg／dxf 沒給 path，內容直接當訊息回傳，pdf 一定要給 path。",
    params: &[
        p("sheet", "string", true, "圖紙的名稱或 id（也可以用 $別名）"),
        p("format", "string", false, "輸出格式 svg、dxf 或 pdf，預設 svg").default("\"svg\"").values(&["svg", "dxf", "pdf"]),
        p("path", "string", false, "寫到這個檔案（副檔名要與 format 一致，相對於工作資料夾）；svg／dxf 省略時內容當訊息回傳，pdf 必填"),
        p("force", "bool", false, "true 覆蓋已存在的檔案，預設 false").default("false"),
    ],
    example: r#"{"op":"export_sheet","sheet":"$圖紙","format":"pdf","path":"一樓圖.pdf"}"#,
};
