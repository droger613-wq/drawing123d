//! 操作說明表：每個 `Op` 變體一筆，給代理與使用者查用法，不用看原始碼。
//!
//! 通用規則：長度單位 mm（ops 數值永遠是 mm，不受文件顯示單位影響；info 另回 display_unit）、角度單位度、Z 朝上；沒有特別說明時，旋轉中心是世界原點。
//! 物件引用可以寫 id、`$別名`，或 `$last`（上一個新建的物件）；
//! `sketch_id`、`constraint_id` 等以 `_id` 結尾的欄位同樣可以用別名，
//! 新建的約束／零件／孔規格／孔 id 也會出現在 created，可用 `as` 綁定。

use crate::args::OpsArgs;
use crate::{Api, ApiError, ApiResult, Code};
use serde_json::{json, Value};

pub struct ParamDoc {
    pub name: &'static str,
    pub ty: &'static str,
    pub required: bool,
    pub doc: &'static str,
    /// 省略時的預設值（JSON 字面字串，例如 `"[0,0,0]"`、`"360"`、`"\"auto\""`）；
    /// `None` 表示沒有固定預設（省略＝不設定／依情境決定）。
    pub default: Option<&'static str>,
    /// 字串參數的允許值；空清單表示不限制（或見 doc 說明）。
    pub enum_values: &'static [&'static str],
}

impl ParamDoc {
    const fn default(mut self, default: &'static str) -> Self {
        self.default = Some(default);
        self
    }

    const fn values(mut self, enum_values: &'static [&'static str]) -> Self {
        self.enum_values = enum_values;
        self
    }
}

pub struct OpDoc {
    pub name: &'static str,
    pub summary: &'static str,
    pub params: &'static [ParamDoc],
    /// 一個 JSON 物件；測試會確認它能反序列化成 `Op`。
    pub example: &'static str,
}

const fn p(name: &'static str, ty: &'static str, required: bool, doc: &'static str) -> ParamDoc {
    ParamDoc { name, ty, required, doc, default: None, enum_values: &[] }
}

pub const OPS: &[OpDoc] = &[
    OpDoc {
        name: "add_prim",
        summary: "新增基本實體（方塊、圓柱、球等）。原點位置依形狀不同，見各參數說明。",
        params: &[
            p("kind", "string", true, "box、sphere、cylinder、cone、torus、wedge、prism、pyramid、hemisphere、thread").values(&["box", "sphere", "cylinder", "cone", "torus", "wedge", "prism", "pyramid", "hemisphere", "thread"]),
            p("params", "object", false, "尺寸，鍵名依形狀：box／wedge 用 w、d、h（XY 置中，底面 z=0）；cylinder 用 r、h（底面 z=0）；cone 用 r1、r2、h（底面 z=0）；sphere／hemisphere 用 r（中心 (0,0,r)）；torus 用 R、r（中心 (0,0,r)）；prism／pyramid 用 n、r、h"),
            p("pos", "[f64;3]", false, "位置（mm），預設 [0,0,0]").default("[0,0,0]"),
            p("rot_deg", "[f64;3]", false, "繞 X、Y、Z 旋轉的角度（度），預設 [0,0,0]").default("[0,0,0]"),
        ],
        example: r#"{"op":"add_prim","kind":"box","params":{"w":20,"d":20,"h":10},"pos":[0,0,0],"as":"底座"}"#,
    },
    OpDoc {
        name: "translate",
        summary: "平移物件。delta 是世界座標的位移（mm）。",
        params: &[
            p("ids", "[string]", true, "要平移的物件"),
            p("delta", "[f64;3]", true, "位移量（mm）"),
        ],
        example: r#"{"op":"translate","ids":["$底座"],"delta":[10,0,0]}"#,
    },
    OpDoc {
        name: "rotate",
        summary: "繞軸旋轉物件。旋轉中心預設是世界原點，要改就給 pivot。",
        params: &[
            p("ids", "[string]", true, "要旋轉的物件"),
            p("axis", "string 或 [f64;3]", true, "x、y、z 之一，或任意方向向量"),
            p("angle_deg", "f64", true, "旋轉角度（度）"),
            p("pivot", "[f64;3]", false, "旋轉中心（mm），預設世界原點").default("[0,0,0]"),
        ],
        example: r#"{"op":"rotate","ids":["$底座"],"axis":"z","angle_deg":45}"#,
    },
    OpDoc {
        name: "scale",
        summary: "縮放物件。factor 是一個數（等比例）或三個軸的倍率。",
        params: &[
            p("ids", "[string]", true, "要縮放的物件"),
            p("factor", "f64 或 [f64;3]", true, "倍率；數字為等比例，陣列為 X、Y、Z 各自的倍率"),
            p("pivot", "[f64;3]", false, "縮放中心（mm），沒給就用物件自己的座標原點"),
        ],
        example: r#"{"op":"scale","ids":["$底座"],"factor":2}"#,
    },
    OpDoc {
        name: "set_transform",
        summary: "直接設定物件的位置、旋轉與縮放；沒給的欄位維持原值。",
        params: &[
            p("id", "string", true, "物件"),
            p("pos", "[f64;3]", false, "位置（mm）"),
            p("rot_deg", "[f64;3]", false, "旋轉角度（度）"),
            p("scale", "[f64;3]", false, "各軸縮放"),
        ],
        example: r#"{"op":"set_transform","id":"$底座","pos":[0,0,5]}"#,
    },
    OpDoc {
        name: "set_params",
        summary: "修改基本實體的尺寸參數，鍵名同 add_prim 的 params。",
        params: &[
            p("id", "string", true, "基本實體（不能是草圖或網格）"),
            p("params", "object", true, "要改的參數，沒列出的維持原值"),
        ],
        example: r#"{"op":"set_params","id":"$底座","params":{"h":30}}"#,
    },
    OpDoc {
        name: "set_color",
        summary: "設定物件顏色，格式 #rrggbb。",
        params: &[
            p("ids", "[string]", true, "要上色的物件"),
            p("color", "string", true, "#rrggbb，例如 #c0392b"),
        ],
        example: r##"{"op":"set_color","ids":["$底座"],"color":"#c0392b"}"##,
    },
    OpDoc {
        name: "set_hidden",
        summary: "隱藏或顯示物件。隱藏的物件不會被匯出與拍照。",
        params: &[
            p("ids", "[string]", true, "物件"),
            p("hidden", "bool", true, "true 隱藏、false 顯示"),
        ],
        example: r#"{"op":"set_hidden","ids":["$底座"],"hidden":true}"#,
    },
    OpDoc {
        name: "rename",
        summary: "重新命名物件。",
        params: &[
            p("id", "string", true, "物件"),
            p("name", "string", true, "新名稱"),
        ],
        example: r#"{"op":"rename","id":"$底座","name":"底座"}"#,
    },
    OpDoc {
        name: "delete",
        summary: "刪除物件。群組刪除時連同底下的物件一起刪。",
        params: &[p("ids", "[string]", true, "要刪除的物件")],
        example: r#"{"op":"delete","ids":["$底座"]}"#,
    },
    OpDoc {
        name: "group",
        summary: "把物件收進新群組。",
        params: &[p("ids", "[string]", true, "要群組的物件（至少一個）")],
        example: r#"{"op":"group","ids":["$底座","$柱子"]}"#,
    },
    OpDoc {
        name: "ungroup",
        summary: "解散群組，底下的物件回到上一層。",
        params: &[p("id", "string", true, "群組")],
        example: r#"{"op":"ungroup","id":"$群組"}"#,
    },
    OpDoc {
        name: "duplicate",
        summary: "複製物件，新複本會出現在 created。",
        params: &[p("ids", "[string]", true, "要複製的物件")],
        example: r#"{"op":"duplicate","ids":["$底座"]}"#,
    },
    OpDoc {
        name: "add_face",
        summary: "新增 2D 面（矩形、圓、橢圓、多邊形），之後可以用 extrude 拉伸。面不是實體。",
        params: &[
            p("kind", "string", true, "rect、circle、ellipse、polygon").values(&["rect", "circle", "ellipse", "polygon"]),
            p("params", "object", true, "尺寸：rect 用 w、d；circle 用 r；ellipse 用 rx、ry；polygon 用 n、r"),
            p("pos", "[f64;3]", false, "位置（mm）"),
            p("rot_deg", "[f64;3]", false, "旋轉（度）"),
            p("host", "string", false, "放在哪個物件的表面上，沒給就是世界 XY 平面"),
        ],
        example: r#"{"op":"add_face","kind":"rect","params":{"w":20,"d":20},"as":"面"}"#,
    },
    OpDoc {
        name: "add_sketch",
        summary: "新增草圖。草圖的線條要閉合成區域，才能拉伸。",
        params: &[
            p("entities", "[object]", true, "線條與圓等實體，每個有 type 欄位，例如 line（a、b）、circle（c、r）"),
            p("pos", "[f64;3]", false, "草圖平面原點（mm）"),
            p("rot_deg", "[f64;3]", false, "草圖平面旋轉（度）"),
            p("host", "string", false, "放在哪個物件的表面上"),
            p("name", "string", false, "草圖名稱"),
        ],
        example: r#"{"op":"add_sketch","entities":[{"type":"circle","c":[0,0],"r":5}],"as":"草圖"}"#,
    },
    OpDoc {
        name: "extrude",
        summary: "把草圖或 2D 面拉伸成實體。兩個以上封閉區域時要用 point 指定哪一個。差集（cut，或 auto 往實體內拉）會切到草圖所在的實體，以及擠出範圍穿過的其他看得見的實體；後者的 id 不變，群組、組裝與網格物件不受影響。",
        params: &[
            p("sketch", "string", true, "草圖或 2D 面"),
            p("dist", "f64", true, "拉伸距離（mm），沿草圖法向"),
            p("draft_deg", "f64", false, "側壁拔模角（度），預設 0").default("0"),
            p("mode", "string", false, "auto、new、union、cut、common，預設 auto").default("\"auto\"").values(&["auto", "new", "union", "cut", "common"]),
            p("point", "[f64;2]", false, "草圖平面上的一點，用來選區域"),
        ],
        example: r#"{"op":"extrude","sketch":"$草圖","dist":10}"#,
    },
    OpDoc {
        name: "revolve",
        summary: "把草圖繞軸旋轉成實體。軸可以是 x、y 或一條直線。",
        params: &[
            p("sketch", "string", true, "草圖"),
            p("axis", "string 或 object", true, "x、y，或 {p, d} 指定直線（p 為通過點，d 為方向）"),
            p("angle_deg", "f64", false, "旋轉角度（度），預設 360").default("360"),
            p("mode", "string", false, "auto、new、union、cut、common，預設 auto").default("\"auto\"").values(&["auto", "new", "union", "cut", "common"]),
            p("point", "[f64;2]", false, "草圖平面上的一點，用來選區域"),
        ],
        example: r#"{"op":"revolve","sketch":"$草圖","axis":"y","angle_deg":360}"#,
    },
    OpDoc {
        name: "boolean",
        summary: "布林運算。ids[0] 是目標，其餘是工具；cut 是目標減掉工具，common 是交集。",
        params: &[
            p("kind", "string", true, "union（聯集）、cut（差集）、common（交集）").values(&["union", "cut", "common"]),
            p("ids", "[string]", true, "至少兩個實體，第一個是目標"),
        ],
        example: r#"{"op":"boolean","kind":"cut","ids":["$底座","$孔"]}"#,
    },
    OpDoc {
        name: "pattern",
        summary: "陣列或鏡射，新複本出現在 created（不含原件）。",
        params: &[
            p("ids", "[string]", true, "來源物件"),
            p("pattern", "object", true, "type 為 rect（dirs：dir、spacing、count）、circular（axis、count、angle_deg、point）、path（points、count、spacing）、mirror（point、normal）"),
        ],
        example: r#"{"op":"pattern","ids":["$柱子"],"pattern":{"type":"rect","dirs":[{"dir":[1,0,0],"spacing":30,"count":3}]}}"#,
    },
    OpDoc {
        name: "align",
        summary: "沿一個軸對齊多個物件的外框。",
        params: &[
            p("ids", "[string]", true, "至少兩個不同的物件，草圖沒有實體不能對齊"),
            p("axis", "string", true, "x、y、z").values(&["x", "y", "z"]),
            p("mode", "string", true, "min（最小）、center（中心）、max（最大）").values(&["min", "center", "max"]),
        ],
        example: r#"{"op":"align","ids":["$底座","$柱子"],"axis":"z","mode":"min"}"#,
    },
    OpDoc {
        name: "import",
        summary: "匯入 STL、STEP（.step／.stp）、123dx、SVG、DXF、GLB、SKP 檔案。GLB（glTF 2.0 binary）每 primitive 一網格物件，PBR 材質/貼圖/UV 保留為自訂材質。SKP（SketchUp 3–2026）每個群組／元件擺放各成網格物件（名稱沿用 SketchUp，顏色/貼圖保留為自訂材質；隱藏的、隱藏標記上的不匯入；只取正面；線條/文字/尺寸不匯入；超過 2000 個擺放改依材質合併）。路徑相對於工作資料夾。STEP 多實例走舊群組路徑；要保留組裝結構（實例共用原型、可納入零件庫、打孔、爆炸）請用 import_assembly。",
        params: &[
            p("path", "string", true, "檔案路徑，副檔名決定格式"),
            p("unit", "string", false, "STL 假設單位（mm/cm/m/km/in/ft/mi，預設 mm）；STEP/SVG/DXF/GLB/SKP 依檔案宣告，不可指定").default("\"mm\"").values(&["mm", "cm", "m", "km", "in", "ft", "mi"]),
        ],
        example: r#"{"op":"import","path":"零件.step","as":"零件"}"#,
    },
    OpDoc {
        name: "convert_mesh",
        summary: "把網格物件轉成可編輯的 STEP 實體。ids 空白時轉換全部網格。",
        params: &[
            p("ids", "[string]", false, "網格物件，預設全部").default("[]"),
            p("mode", "string", false, "smart（預設）、native、planar、raw").default("\"smart\"").values(&["smart", "native", "planar", "raw"]),
        ],
        example: r#"{"op":"convert_mesh","ids":["$網格"],"mode":"smart"}"#,
    },
    OpDoc {
        name: "fillet",
        summary: "對實體的邊做圓角。半徑太大會失敗（E_OP 或 E_KERNEL），文件不會改變。",
        params: &[
            p("id", "string", true, "實體"),
            p("edges", "[u32] | \"all\" | selector", true, "邊：編號清單、\"all\" 全部，或語意選擇器（vertical_edges、top_edges、closed_edges 等，見 rules.selectors）；編號特徵操作後會改變，選擇器在執行當下以世界座標重新解析"),
            p("r", "f64", true, "圓角半徑（mm）"),
        ],
        example: r#"{"op":"fillet","id":"$底座","edges":"vertical_edges","r":2}"#,
    },
    OpDoc {
        name: "chamfer",
        summary: "對實體的邊做倒角。",
        params: &[
            p("id", "string", true, "實體"),
            p("edges", "[u32] | \"all\" | selector", true, "邊：編號清單、\"all\" 全部，或語意選擇器（見 rules.selectors）"),
            p("d", "f64", true, "倒角距離（mm）"),
        ],
        example: r#"{"op":"chamfer","id":"$底座","edges":{"select":"top_edges"},"d":1}"#,
    },
    OpDoc {
        name: "shell",
        summary: "抽殼：移除指定的面，剩下的壁厚為 thickness。可用語意選擇器指涉面（如 top_face），不必先 query 編號。",
        params: &[
            p("id", "string", true, "實體"),
            p("faces", "[u32] | \"all\" | selector", true, "要開口的面：編號清單、\"all\" 全部，或語意選擇器（top_face、horizontal_faces 等，見 rules.selectors）"),
            p("thickness", "f64", true, "壁厚（mm）"),
            p("dir", "string", false, "in（向內，預設）、out、both").default("\"in\"").values(&["in", "out", "both"]),
        ],
        example: r#"{"op":"shell","id":"$底座","faces":"top_face","thickness":1}"#,
    },
    OpDoc {
        name: "mesh_decimate",
        summary: "QEM 網格簡化（0.38.0）：把實體網格減面，給 target_faces 目標面數或 ratio 保留比例（0 到 1）。結果寫回同一物件變成網格物件，參數歷史不保留（Undo 可還原）。",
        params: &[
            p("id", "string", true, "實體"),
            p("target_faces", "usize", false, "目標面數（至少 4）；與 ratio 擇一"),
            p("ratio", "f64", false, "保留比例 (0, 1]，如 0.5 減半；與 target_faces 擇一"),
        ],
        example: r#"{"op":"mesh_decimate","id":"$匯入模型","ratio":0.5}"#,
    },
    OpDoc {
        name: "mesh_shell",
        summary: "網格抽殼（0.38.0）：沿法線向內偏移建內壁，壁厚 thickness；open_top 移除頂面開口。結果寫回同一物件變成網格物件（Undo 可還原）。參數實體的精確抽殼請用 shell。",
        params: &[
            p("id", "string", true, "實體"),
            p("thickness", "f64", true, "壁厚（mm）"),
            p("open_top", "bool", false, "移除頂面開口，預設 false（封閉中空）").default("false"),
        ],
        example: r#"{"op":"mesh_shell","id":"$盒子","thickness":2,"open_top":true}"#,
    },
    OpDoc {
        name: "mesh_bevel",
        summary: "網格倒角（0.38.0）：所有邊以 width 寬度切角。結果寫回同一物件變成網格物件（Undo 可還原）。參數實體的精確倒角請用 chamfer／fillet。",
        params: &[
            p("id", "string", true, "實體"),
            p("width", "f64", true, "倒角寬度（mm），過大自動夾限"),
        ],
        example: r#"{"op":"mesh_bevel","id":"$盒子","width":1}"#,
    },
    OpDoc {
        name: "mesh_subsurf",
        summary: "細分曲面（0.38.0）：Loop 細分 levels 次（1 到 3，每次面數約四倍）平滑網格。結果寫回同一物件變成網格物件（Undo 可還原）。",
        params: &[
            p("id", "string", true, "實體"),
            p("levels", "u32", false, "細分次數 1 到 3，預設 1").default("1"),
        ],
        example: r#"{"op":"mesh_subsurf","id":"$盒子","levels":2}"#,
    },
    OpDoc {
        name: "mesh_section",
        summary: "剖面重建：在網格（或實體）上切一刀，把剖面擬合成直線、圓弧、圓（或樣條）的草圖，原物件保留。count 2 以上時等距切數刀、每刀只取外輪廓，之後可用 nurbs 的 loft 放樣。",
        params: &[
            p("id", "string", true, "網格或實體"),
            p("plane", "string", false, "軸向平面 xy、xz、yz，預設 xy；不可與 normal 併用").values(&["xy", "xz", "yz"]),
            p("normal", "[x,y,z]", false, "任意角度切面的法向（世界座標），朝外"),
            p("point", "[x,y,z]", false, "搭配 normal：切面深度 0 通過的點，預設網格中心"),
            p("at", "f64", false, "位置（mm）：軸向平面是該軸座標（預設中間）；normal 時是從 point 往內的深度（預設 0）。count 2 以上時是起點"),
            p("to", "f64", false, "count 2 以上時的終點位置（mm）"),
            p("count", "u32", false, "剖面數 1 到 100，預設 1").default("1"),
            p("tolerance", "f64", false, "擬合容差（mm），預設 0.05；掃描網格約取雜訊的 2 倍").default("0.05"),
            p("spline", "bool", false, "尖角之間的曲線用樣條，不切成多段圓弧").default("false"),
            p("constrain", "bool", false, "建立時順便加自動約束（同 auto_constrain）；加不上時草圖照常建立").default("false"),
        ],
        example: r#"{"op":"mesh_section","id":"$匯入模型","plane":"xy","at":5,"spline":true}"#,
    },
    OpDoc {
        name: "face_extrude",
        summary: "從實體的一個面往外（或往內）拉伸。group 內部的面要用 mode new。",
        params: &[
            p("id", "string", true, "實體"),
            p("face", "u32 | selector", true, "面：編號，或單數語意選擇器（top_face、face_near 等，解析須恰好一筆；見 rules.selectors）"),
            p("dist", "f64", true, "拉伸距離（mm），負數往內"),
            p("draft_deg", "f64", false, "拔模角（度），預設 0").default("0"),
            p("mode", "string", false, "auto、new、union、cut、common，預設 auto").default("\"auto\"").values(&["auto", "new", "union", "cut", "common"]),
        ],
        example: r#"{"op":"face_extrude","id":"$底座","face":"top_face","dist":5}"#,
    },
    OpDoc {
        name: "add_constraint",
        summary: "在草圖加一條 2D 約束並求解（圖元可能被移動）。草圖必須是最上層物件；新約束 id 出現在 created，可用 as 綁定。跟現有約束打架或不收斂時整批失敗、不寫檔。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("constraint", "object", true, "type 決定欄位：coincident（a、b 為 {entity, point}，point 是 start／end／center）、horizontal／vertical（line）、parallel／perpendicular／tangent／equal（a、b 圖元 id）、point_on_line（point 為 {entity, point}、line）、distance（a、b 為 {entity, point}、value mm）、angle（a、b 圖元 id、value_deg 度 0..=180）、radius（circle、value mm）。distance 可加 axis：aligned（直線距，預設）／horizontal／vertical；distance／angle／radius 可加 reference: true 當參考尺寸（只顯示、不驅動）。圖元 id 用 info 查草圖的 entities；id 可省略（自動產生 c_1、c_2…），enabled 可省略（預設 true）"),
        ],
        example: r#"{"op":"add_constraint","sketch_id":"$草圖","constraint":{"type":"horizontal","line":"e_1"},"as":"約束"}"#,
    },
    OpDoc {
        name: "auto_constrain",
        summary: "從圖形看出重合、水平／垂直、相切、同心、平行／兩線垂直、等半徑與共線，一次加成約束（id 為 c_auto_N），圖元最多微調容差的 2 倍。樣條與橢圓不支援；超過 150 個圖元或沒有可加的約束時失敗。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("tolerance", "f64", false, "端點多近才算相接（mm），預設 0.05").default("0.05"),
        ],
        example: r#"{"op":"auto_constrain","sketch_id":"$草圖"}"#,
    },
    OpDoc {
        name: "remove_constraint",
        summary: "刪除草圖的一條約束。不動圖元、不重解；草圖必須是最上層物件。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("constraint_id", "string", true, "約束 id，用 info 查草圖的 constraints，或 add_constraint 時用 as 綁定的別名"),
        ],
        example: r#"{"op":"remove_constraint","sketch_id":"$草圖","constraint_id":"$約束"}"#,
    },
    OpDoc {
        name: "update_dimension",
        summary: "改尺寸約束的值並求解（圖元跟著變）。距離／半徑用 value（mm），角度用 value_deg（度），兩個只能給一個。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("constraint_id", "string", true, "distance／angle／radius 約束的 id"),
            p("value", "f64", false, "距離／半徑的新值（mm，須大於 0）；與 value_deg 只能給一個"),
            p("value_deg", "f64", false, "角度的新值（度，0..=180）；與 value 只能給一個"),
        ],
        example: r#"{"op":"update_dimension","sketch_id":"$草圖","constraint_id":"$約束","value":6}"#,
    },
    OpDoc {
        name: "set_constraint_enabled",
        summary: "啟用或停用單一約束。停用保留定義但不參與求解；重新啟用會求解，圖元可能被拉回約束狀態。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("constraint_id", "string", true, "約束 id"),
            p("enabled", "bool", true, "true 啟用、false 停用"),
        ],
        example: r#"{"op":"set_constraint_enabled","sketch_id":"$草圖","constraint_id":"$約束","enabled":false}"#,
    },
    OpDoc {
        name: "stretch_sketch_edge",
        summary: "草圖邊長拉伸：沿邊方向把邊長改成 length。moving 省略＝終點移動、起點固定；邊上有啟用的距離尺寸約束時同步改值。草圖必須是最上層物件。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("entity_id", "string", true, "邊的圖元 id，用 info 查草圖的 entities"),
            p("length", "f64", true, "新的邊長（mm，須大於 0）"),
            p("moving", "string", false, "移動哪一端：start、end、center；省略＝end（終點移動、起點固定）").default("\"end\"").values(&["start", "end", "center"]),
        ],
        example: r#"{"op":"stretch_sketch_edge","sketch_id":"$草圖","entity_id":"e_1","length":30}"#,
    },
    OpDoc {
        name: "move_sketch_point",
        summary: "草圖端點移動：把端點移到 to（草圖局部座標）並即時求解約束。草圖必須是最上層物件。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("point", "object", true, "要移動的端點：{entity: 圖元 id, point: start／end／center}，圖元 id 用 info 查草圖的 entities"),
            p("to", "[f64;2]", true, "目標位置（草圖局部座標，mm）"),
        ],
        example: r#"{"op":"move_sketch_point","sketch_id":"$草圖","point":{"entity":"e_1","point":"end"},"to":[30,0]}"#,
    },
    OpDoc {
        name: "sketch_smart_scale",
        summary: "草圖智慧縮放：factor 一個數等比或 [fx, fy] 非等比；offset 是草圖局部座標位移，省略＝繞草圖原點縮放。一般物件請用 smart_scale。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("factor", "f64 或 [f64;2]", true, "倍率（須大於 0）：一個數等比，或 [fx, fy] 逐軸"),
            p("offset", "[f64;2]", false, "草圖局部座標位移（mm），預設 [0,0]").default("[0,0]"),
        ],
        example: r#"{"op":"sketch_smart_scale","sketch_id":"$草圖","factor":[2,0.5]}"#,
    },
    OpDoc {
        name: "import_assembly",
        summary: "匯入 STEP（.step／.stp）成組裝節點：STEP 資料只存一份，實例共用原型（單一零件也一樣）。新節點 id 出現在 created，可用 as 綁定；實例與原型清單用 info 查組裝節點的 instances／protos。其他副檔名回 E_USAGE。",
        params: &[p("path", "string", true, "STEP 檔案路徑，相對於工作資料夾；節點名稱取檔名去副檔名")],
        example: r#"{"op":"import_assembly","path":"組裝.step","as":"組裝"}"#,
    },
    OpDoc {
        name: "reimport_assembly",
        summary: "以新 STEP 內容重新匯入既有組裝節點。同 index＋proto_id 的實例保留 hidden／顏色／名稱／零件庫連結／孔／爆炸覆寫與實例 id。",
        params: &[
            p("id", "string", true, "組裝節點"),
            p("path", "string", true, "新的 STEP 檔案路徑（.step／.stp）"),
        ],
        example: r#"{"op":"reimport_assembly","id":"$組裝","path":"組裝-v2.step"}"#,
    },
    OpDoc {
        name: "set_instance_hidden",
        summary: "隱藏或顯示組裝內的單一實例。實例 id 用 info 查組裝節點的 instances。",
        params: &[
            p("assembly_id", "string", true, "組裝節點"),
            p("instance_id", "string", true, "組裝內的實例 id"),
            p("hidden", "bool", true, "true 隱藏、false 顯示"),
        ],
        example: r#"{"op":"set_instance_hidden","assembly_id":"$組裝","instance_id":"i_1","hidden":true}"#,
    },
    OpDoc {
        name: "add_part_to_library",
        summary: "把組裝的一個原型納入零件庫；同來源同原型的實例全部連結，之後到零件庫編輯一次全部一起變。新 part_id 出現在 created，可用 as 綁定。已在零件庫中會失敗。",
        params: &[
            p("assembly_id", "string", true, "組裝節點"),
            p("proto_id", "u32", true, "原型編號，用 info 查組裝節點的 protos"),
            p("name", "string", true, "零件顯示名稱"),
        ],
        example: r#"{"op":"add_part_to_library","assembly_id":"$組裝","proto_id":0,"name":"螺絲","as":"零件"}"#,
    },
    OpDoc {
        name: "add_solid_to_library",
        summary: "把自己畫的一般實體納入零件庫：幾何匯出成 STEP 存進條目，原實體就地轉成 Instance（id／擺放／顏色／隱藏保留），之後可用 add_instance 重複加入共用同一幾何，編輯零件一次全部一起變。新 part_id 出現在 created，可用 as 綁定。參數化定義與材質不保留；多個分離實體、群組本身不能納入（群組內的實體可以）。",
        params: &[
            p("id", "string", true, "一般實體（Solid）節點"),
            p("name", "string", true, "零件顯示名稱"),
        ],
        example: r#"{"op":"add_solid_to_library","id":"$底座","name":"底座零件","as":"零件"}"#,
    },
    OpDoc {
        name: "rename_part",
        summary: "改零件庫零件的顯示名稱。part_id 用 info 查 part_library，或 add_part_to_library 時用 as 綁定的別名。",
        params: &[
            p("part_id", "string", true, "零件庫零件"),
            p("name", "string", true, "新名稱"),
        ],
        example: r#"{"op":"rename_part","part_id":"$零件","name":"螺絲 M6"}"#,
    },
    OpDoc {
        name: "set_part_color",
        summary: "設定零件預設顏色（未覆寫顏色的 Instance 跟著變）；省略 color 清除預設顏色、沿用原型色。",
        params: &[
            p("part_id", "string", true, "零件庫零件"),
            p("color", "string", false, "#rrggbb，例如 #00ff00；省略表示清除"),
        ],
        example: r##"{"op":"set_part_color","part_id":"$零件","color":"#00ff00"}"##,
    },
    OpDoc {
        name: "delete_part",
        summary: "刪除零件庫零件。仍被 Instance 引用時失敗並回報引用數（info 的 part_library ref_count 可先查）。",
        params: &[p("part_id", "string", true, "零件庫零件")],
        example: r#"{"op":"delete_part","part_id":"$零件"}"#,
    },
    OpDoc {
        name: "add_instance",
        summary: "從零件庫加入一個 Instance 節點（共用零件幾何）。新節點 id 出現在 created，可用 as 綁定。",
        params: &[
            p("part_id", "string", true, "零件庫零件"),
            p("pos", "[f64;3]", false, "位置（mm），預設原點 [0,0,0]").default("[0,0,0]"),
            p("rot_deg", "[f64;3]", false, "繞 X、Y、Z 旋轉的角度（度），預設 [0,0,0]").default("[0,0,0]"),
            p("scale", "[f64;3]", false, "各軸縮放（不可為 0），預設 [1,1,1]").default("[1,1,1]"),
        ],
        example: r#"{"op":"add_instance","part_id":"$零件","pos":[30,0,0],"as":"實例"}"#,
    },
    OpDoc {
        name: "reimport_part",
        summary: "以新 STEP 重新匯入零件庫零件的幾何，全部連結的 Instance 一起更新。proto_id 是新檔中要用的原型編號（從 0 起算）。",
        params: &[
            p("part_id", "string", true, "零件庫零件"),
            p("path", "string", true, "新的 STEP 檔案路徑（.step／.stp）"),
            p("proto_id", "u32", true, "新檔中的原型編號"),
        ],
        example: r#"{"op":"reimport_part","part_id":"$零件","path":"螺絲-v2.step","proto_id":0}"#,
    },
    OpDoc {
        name: "set_explode",
        summary: "設定爆炸圖百分比：0 歸位、100 為預設最大位移，可超過 100 放大範圍（上限 300）；與目前值相同不記歷程。只影響 snapshot 顯示，不改模型座標（query／export 維持未爆炸）；目前值用 info 的 explode_percent 查。",
        params: &[p("percent", "f64", true, "爆炸百分比（有限數值，超出 0..=300 自動 clamp）")],
        example: r#"{"op":"set_explode","percent":50}"#,
    },
    OpDoc {
        name: "set_explode_override",
        summary: "設定單一實例的爆炸方向／距離覆寫；dir 與 dist 都省略＝恢復預設（組裝中心往外）。assembly_id 省略時 instance_id 指 Instance 節點，有值時指該組裝內的實例。",
        params: &[
            p("assembly_id", "string", false, "組裝節點；省略表示 instance_id 是 Instance 節點"),
            p("instance_id", "string", true, "實例 id（組裝實例用 info 查 instances）"),
            p("dir", "[f64;3]", false, "爆炸方向（世界座標，不必是單位向量，不可為零向量）"),
            p("dist", "f64", false, "爆炸最大距離（mm，100% 時的位移量，須大於等於 0）"),
        ],
        example: r#"{"op":"set_explode_override","assembly_id":"$組裝","instance_id":"i_1","dir":[1,0,0],"dist":25}"#,
    },
    OpDoc {
        name: "add_hole_spec",
        summary: "新增命名螺紋孔規格（螺紋專用；一份規格可被多顆孔引用，改規格全部一起變）。preset 給內建規格代號（與實體螺紋共用同一份預設表：M3–M20 粗牙、Tr8/Tr10/Tr12/Tr16/Tr20 梯形牙、UNC/UNF）自動帶攻牙底孔徑、螺距與牙型，diameter／pitch／thread／profile 可覆寫，left_hand 左旋；不用 preset 是客製規格（name／diameter／pitch 自填）。新 spec id 出現在 created，可用 as 綁定；規格清單與內建表用 info 查 hole_specs／thread_presets。",
        params: &[
            p("name", "string", false, "規格名稱（命名孔）；省略時用螺紋標示，客製規格且沒給 thread 時必須給"),
            p("preset", "string", false, "內建螺紋規格代號（M3/M4/M5/M6/M8/M10/M12/M14/M16/M20、Tr8/Tr10/Tr12/Tr16/Tr20、#8-32/#10-24/1/4-20/5/16-18/3/8-16/1/2-13/1/4-28/3/8-24），自動帶底孔徑、螺距與牙型；全表見 info thread_presets"),
            p("diameter", "f64", false, "攻牙底孔徑（mm，須大於 0），內螺紋小徑；給 preset 時省略用建議值，客製規格必須給"),
            p("thread", "string", false, "螺紋標示，例如 M6 × 1.0；標示開頭的 M<數字>／Tr<數字> 是公稱徑，牙溝切到該直徑。給 preset 時省略自動產生"),
            p("pitch", "f64", false, "螺距（mm，須大於 0）；給 preset 時省略用粗牙螺距。螺距未知或底孔徑與公稱徑不合時僅切底孔"),
            p("depth", "f64", false, "盲孔深（mm，自打孔面起算）；省略表示貫穿"),
            p("countersink", "object", false, "沉孔／埋頭：diameter（表面開口直徑，須大於底孔徑）、depth（深度）、conical（省略／false 平底沉孔、true 錐形埋頭）"),
            p("max_turns", "f64", false, "牙型圈數上限（圈，須大於 0）；省略＝自動，依需要牙長÷螺距算建議圈數（貫穿用估計宿主厚度、盲孔用深度，估不出厚度退回 160 圈）。實際切削 = min(需要圈數, 上限)；自訂超過建議值只會增加切削負擔、牙型不會更長"),
            p("profile", "string", false, "牙型 triangle（60° 三角）／trapezoid（梯形），與實體螺紋對齊；省略用 preset 牙型，客製省略依標示推導（Tr 開頭為梯形）").values(&["triangle", "trapezoid"]),
            p("left_hand", "bool", false, "左旋螺紋；省略／false 為右旋。上下導角不適用螺孔，入口倒角用 countersink").default("false"),
        ],
        example: r#"{"op":"add_hole_spec","name":"M6 螺孔","preset":"M6","depth":12,"as":"規格"}"#,
    },
    OpDoc {
        name: "update_hole_spec",
        summary: "編輯命名螺紋孔規格內容（整份取代：省略的 depth／countersink 變成沒有、max_turns 變回自動）；preset 可帶入底孔徑／螺距／標示預設，明確欄位覆寫。全部引用它的孔一起變。",
        params: &[
            p("spec_id", "string", true, "孔規格（info 查 hole_specs，或 add_hole_spec 時 as 綁定的別名）"),
            p("name", "string", true, "規格名稱"),
            p("preset", "string", false, "內建螺紋規格代號（M3–M20、Tr8–Tr20、UNC/UNF，全表見 info thread_presets），自動帶底孔徑、螺距與牙型"),
            p("diameter", "f64", false, "攻牙底孔徑（mm，須大於 0）；給 preset 時可省略"),
            p("thread", "string", false, "螺紋標示；給 preset 時省略自動產生，客製省略補客製標示"),
            p("pitch", "f64", false, "螺距（mm，須大於 0）；給 preset 時省略用粗牙螺距"),
            p("depth", "f64", false, "盲孔深（mm）；省略表示貫穿"),
            p("countersink", "object", false, "沉孔／埋頭：diameter、depth、conical；省略表示清除"),
            p("max_turns", "f64", false, "牙型圈數上限（圈，須大於 0）；省略＝自動（依需要牙長÷螺距算建議圈數），實際切削 = min(需要圈數, 上限)"),
            p("profile", "string", false, "牙型 triangle／trapezoid；省略用 preset 牙型，客製省略依標示推導（整份取代）").values(&["triangle", "trapezoid"]),
            p("left_hand", "bool", false, "左旋螺紋；省略／false 為右旋（整份取代）").default("false"),
        ],
        example: r#"{"op":"update_hole_spec","spec_id":"$規格","name":"M8 螺孔","preset":"M8"}"#,
    },
    OpDoc {
        name: "delete_hole_spec",
        summary: "刪除命名螺紋孔規格。仍被孔引用時失敗並回報引用數（info 的 hole_specs ref_count 可先查）；請先用 replace_hole_spec 批次改指到其他規格。",
        params: &[p("spec_id", "string", true, "孔規格")],
        example: r#"{"op":"delete_hole_spec","spec_id":"$規格"}"#,
    },
    OpDoc {
        name: "add_hole",
        summary: "照命名螺紋孔規格鑽孔。宿主恰好給 solid_id（一般實體）或 instance_id（Instance 節點；組裝實例再加 assembly_id）其中一個，孔只影響該宿主。position／direction 是宿主局部座標（Instance 是原型座標），direction 是打孔面外法線；不驗證位置是否打在實體上。深度：through=true 貫穿、depth 給盲孔深，兩者都省略用規格深度。新 hole id 出現在 created，可用 as 綁定。",
        params: &[
            p("solid_id", "string", false, "一般實體宿主；與 instance_id 二選一"),
            p("assembly_id", "string", false, "組裝節點；instance_id 指組裝實例時給"),
            p("instance_id", "string", false, "Instance 宿主；與 solid_id 二選一"),
            p("position", "[f64;3]", true, "打孔面上的點（宿主局部座標，mm）"),
            p("direction", "[f64;3]", true, "打孔面外法線（宿主局部座標，不可為零向量，會正規化）"),
            p("spec_id", "string", true, "孔規格"),
            p("through", "bool", false, "true＝這顆孔貫穿（覆寫規格深度）；與 depth 只能給一個，兩者都省略用規格深度"),
            p("depth", "f64", false, "這顆孔的盲孔深（mm，自 position 起算，覆寫規格深度）；與 through 只能給一個"),
        ],
        example: r#"{"op":"add_hole","instance_id":"$實例","position":[0,0,10],"direction":[0,0,1],"spec_id":"$規格","as":"孔"}"#,
    },
    OpDoc {
        name: "delete_hole",
        summary: "刪除宿主上的一顆孔。宿主給法同 add_hole（solid_id 或 instance_id 二選一，組裝實例再加 assembly_id）。hole id 用 info 查該宿主的 holes，或 add_hole 時 as 綁定的別名。",
        params: &[
            p("solid_id", "string", false, "一般實體宿主；與 instance_id 二選一"),
            p("assembly_id", "string", false, "組裝節點；instance_id 指組裝實例時給"),
            p("instance_id", "string", false, "Instance 宿主；與 solid_id 二選一"),
            p("hole_id", "string", true, "孔 id"),
        ],
        example: r#"{"op":"delete_hole","instance_id":"$實例","hole_id":"$孔"}"#,
    },
    OpDoc {
        name: "set_hole_spec",
        summary: "只改一顆孔引用的規格，其他孔不受影響。宿主給法同 add_hole（solid_id 或 instance_id 二選一，組裝實例再加 assembly_id）。",
        params: &[
            p("solid_id", "string", false, "一般實體宿主；與 instance_id 二選一"),
            p("assembly_id", "string", false, "組裝節點；instance_id 指組裝實例時給"),
            p("instance_id", "string", false, "Instance 宿主；與 solid_id 二選一"),
            p("hole_id", "string", true, "孔 id"),
            p("spec_id", "string", true, "新的孔規格"),
        ],
        example: r#"{"op":"set_hole_spec","instance_id":"$實例","hole_id":"$孔","spec_id":"$新規格"}"#,
    },
    OpDoc {
        name: "replace_hole_spec",
        summary: "批次把引用 from_spec_id 的孔改指 to_spec_id。scope 省略＝全檔案；給 scope 物件＝只改該 Instance 內的孔（scope.assembly_id 省略時 scope.instance_id 指 Instance 節點，巢狀 id 一樣可用 $別名）。沒有可更換的孔會失敗。",
        params: &[
            p("from_spec_id", "string", true, "原孔規格"),
            p("to_spec_id", "string", true, "新孔規格（不可與 from_spec_id 相同）"),
            p("scope", "object", false, "省略＝全檔案；{assembly_id?, instance_id}＝只改單一 Instance 內的孔"),
        ],
        example: r#"{"op":"replace_hole_spec","from_spec_id":"$規格","to_spec_id":"$新規格","scope":{"instance_id":"$實例"}}"#,
    },

    OpDoc {
        name: "capture_shared_hole",
        summary: "擷取共用孔（草圖外型）進零件庫：node_id 是已用草圖擠出差集挖孔的一般實體時，擷取最近一次差集擠出的草圖 profile（圓／矩形／異形皆可），原孔改記為連結的已挖洞；node_id 是草圖時擷取圖元與約束、不產生已挖洞。來源不是草圖擠出差集（布林差集實體等）會失敗並提示改選草圖。原點基準是區域選取點（草圖擷取為外框中心）。新共用孔 id 出現在 created，可用 as 綁定；定義清單用 info 查 shared_holes。",
        params: &[
            p("node_id", "string", true, "已挖孔的一般實體，或要擷取外型的草圖"),
            p("name", "string", true, "共用孔名稱"),
        ],
        example: r#"{"op":"capture_shared_hole","node_id":"$實體","name":"矩形孔","as":"共用孔"}"#,
    },
    OpDoc {
        name: "rename_shared_hole",
        summary: "改共用孔名稱。",
        params: &[
            p("shared_id", "string", true, "共用孔（info 查 shared_holes，或 capture_shared_hole 時 as 綁定的別名）"),
            p("name", "string", true, "新名稱"),
        ],
        example: r#"{"op":"rename_shared_hole","shared_id":"$共用孔","name":"方孔"}"#,
    },
    OpDoc {
        name: "delete_shared_hole",
        summary: "刪除共用孔定義。仍被已挖洞引用時失敗並回報引用數（info 的 shared_holes ref_count 可先查）；請先用 delete_shared_hole_use 刪除那些洞。",
        params: &[p("shared_id", "string", true, "共用孔")],
        example: r#"{"op":"delete_shared_hole","shared_id":"$共用孔"}"#,
    },
    OpDoc {
        name: "apply_shared_hole",
        summary: "用共用孔草圖外型在宿主面上挖洞。宿主恰好給 solid_id（一般實體）或 instance_id（Instance 節點；組裝實例再加 assembly_id）其中一個。position／direction／x_dir 是宿主局部座標（Instance 是原型座標）：草圖原點對到 position、direction 是打孔面外法線、x_dir 是草圖 +X 的面內方向（省略自動取基準軸）。depth 省略＝貫穿，給值＝盲孔深（自 position 起算，每次挖時選）。新已挖洞 id 出現在 created，可用 as 綁定。",
        params: &[
            p("solid_id", "string", false, "一般實體宿主；與 instance_id 二選一"),
            p("assembly_id", "string", false, "組裝節點；instance_id 指組裝實例時給"),
            p("instance_id", "string", false, "Instance 宿主；與 solid_id 二選一"),
            p("shared_id", "string", true, "共用孔"),
            p("position", "[f64;3]", true, "打孔面上的點（宿主局部座標，mm），草圖原點對到此點"),
            p("direction", "[f64;3]", true, "打孔面外法線（宿主局部座標，不可為零向量，會正規化）"),
            p("x_dir", "[f64;3]", false, "草圖 +X 的面內方向（宿主局部座標）；省略自動取基準軸"),
            p("depth", "f64", false, "盲孔深（mm，自 position 起算）；省略表示貫穿"),
        ],
        example: r#"{"op":"apply_shared_hole","solid_id":"$實體","shared_id":"$共用孔","position":[0,0,10],"direction":[0,0,1],"as":"洞"}"#,
    },
    OpDoc {
        name: "delete_shared_hole_use",
        summary: "刪除宿主上的一個共用孔已挖洞。宿主給法同 apply_shared_hole；洞 id 用 info 查該宿主的 shared_holes，或 apply_shared_hole 時 as 綁定的別名。",
        params: &[
            p("solid_id", "string", false, "一般實體宿主；與 instance_id 二選一"),
            p("assembly_id", "string", false, "組裝節點；instance_id 指組裝實例時給"),
            p("instance_id", "string", false, "Instance 宿主；與 solid_id 二選一"),
            p("hole_id", "string", true, "已挖洞 id"),
        ],
        example: r#"{"op":"delete_shared_hole_use","solid_id":"$實體","hole_id":"$洞"}"#,
    },
    OpDoc {
        name: "update_shared_hole",
        summary: "換共用孔草圖外型（整份圖元取代、約束清除；約束編輯走 GUI 草圖編輯器）：全部已挖洞一起依新外型重挖。圖元座標以共用孔原點為基準，格式同 add_sketch 的 entities。",
        params: &[
            p("shared_id", "string", true, "共用孔"),
            p("entities", "array", true, "新草圖圖元清單（同 add_sketch 的 entities 格式）"),
        ],
        example: r#"{"op":"update_shared_hole","shared_id":"$共用孔","entities":[{"type":"circle","c":[0,0],"r":4}]}"#,
    },
    OpDoc {
        name: "nurbs",
        summary: "建立自由曲面：loft 放樣（依序通過至少兩張草圖）、revolve 旋轉成形（一張草圖繞自己的 x 或 y 軸）、sweep 掃掠（斷面草圖沿路徑草圖，封閉的當斷面，路徑一端要落在斷面平面上、容差 1 mm）。能封口時預設封成實體。新物件 id 出現在 created，可用 as 綁定。",
        params: &[
            p("kind", "string", true, "loft、revolve、sweep").values(&["loft", "revolve", "sweep"]),
            p("sketch_ids", "[string]", true, "草圖 id 清單：loft 依序至少 2 張；revolve 恰好 1 張（只能一個圖元）；sweep 恰好 2 張（路徑只能一個圖元）"),
            p("angle_deg", "f64", false, "revolve 的旋轉角度（度，0 到 360），預設 360").default("360"),
            p("axis", "string", false, "revolve 的軸：草圖局部的 x 或 y（過草圖原點），預設 y").default("\"y\"").values(&["x", "y"]),
            p("capped", "bool", false, "是否封口成實體；省略＝能封就封，設 true 但封不起來會失敗，false 只建曲面"),
        ],
        example: r#"{"op":"nurbs","kind":"loft","sketch_ids":["$下","$上"],"as":"曲面"}"#,
    },
    OpDoc {
        name: "set_nurbs_points",
        summary: "移動自由曲面的控制點（物件自身座標，未移動過的曲面等於世界座標）。封口曲面兩端的控制點不可動；接縫上的點會成對一起動。",
        params: &[
            p("id", "string", true, "自由曲面物件"),
            p("points", "[object]", true, "每筆 {i, j, to:[x,y,z]}：i 沿斷面（0 到 count_u-1），j 沿前進方向（0 到 count_v-1）"),
        ],
        example: r#"{"op":"set_nurbs_points","id":"$曲面","points":[{"i":0,"j":1,"to":[0,0,5]}]}"#,
    },
    OpDoc {
        name: "snap_face",
        summary: "面貼齊：移動最上層物件，讓來源面貼到目標面上。點與外法向都是世界座標（用 query 取面的位置與法向）。",
        params: &[
            p("id", "string", true, "要移動的最上層物件"),
            p("from_point", "[f64;3]", true, "來源面上的一點（世界座標）"),
            p("from_normal", "[f64;3]", true, "來源面的外法向"),
            p("to_point", "[f64;3]", true, "目標面上的一點（世界座標）"),
            p("to_normal", "[f64;3]", true, "目標面的外法向"),
        ],
        example: r#"{"op":"snap_face","id":"$圓錐","from_point":[0,0,0],"from_normal":[0,0,-1],"to_point":[0,0,10],"to_normal":[0,0,1]}"#,
    },
    OpDoc {
        name: "smart_scale",
        summary: "智慧縮放：在物件自身座標（不含縮放）套用逐軸倍率與位移，基本形體會改參數而不是變形。草圖請用 sketch_smart_scale。",
        params: &[
            p("id", "string", true, "最上層物件"),
            p("factor", "f64 或 [f64;3]", true, "倍率（須大於 0）：一個數等比，或逐軸"),
            p("offset", "[f64;3]", false, "自身座標的位移（mm），預設 [0,0,0]").default("[0,0,0]"),
        ],
        example: r#"{"op":"smart_scale","id":"$底座","factor":[2,1,1]}"#,
    },
    OpDoc {
        name: "text_extrude",
        summary: "3D 文字：用內建字型（含中英文）把字串拉伸成實體。文字畫在 pos、rot_deg 決定的平面（局部 XY、以原點為中心），沿局部 +Z 拉伸 dist。給 host 時依 mode 與該實體聯集或差集（auto：dist 正聯集、負差集）。",
        params: &[
            p("text", "string", true, "文字內容，\\n 換行"),
            p("dist", "f64", true, "拉伸距離（mm），負數往反向"),
            p("size", "f64", false, "字高（mm），預設 20").default("20"),
            p("angle_deg", "f64", false, "文字在平面內的旋轉角度（度），預設 0").default("0"),
            p("pos", "[f64;3]", false, "文字平面的位置，預設原點").default("[0,0,0]"),
            p("rot_deg", "[f64;3]", false, "文字平面的旋轉（度），預設 [0,0,0]；貼在頂面朝上就用預設").default("[0,0,0]"),
            p("host", "string", false, "要布林的實體"),
            p("mode", "string", false, "auto、new、union、cut、common，預設 auto").default("\"auto\"").values(&["auto", "new", "union", "cut", "common"]),
        ],
        example: r#"{"op":"text_extrude","text":"A12","dist":2,"size":10,"pos":[0,0,10],"host":"$底座"}"#,
    },
    OpDoc {
        name: "face_to_sketch",
        summary: "把「2D 面」轉成一般可編輯的草圖（圖元可改、可加約束）。",
        params: &[p("id", "string", true, "2D 面（匯入或 add_face 建立的）")],
        example: r#"{"op":"face_to_sketch","id":"$面"}"#,
    },
    OpDoc {
        name: "edge_tweak",
        summary: "邊微調：移動實體的邊或頂點（拉出斜面、尖角等）。edges 是拓撲邊編號（會移動它的全部端點），points 是要移動的頂點，delta 是位移；座標都是實體局部座標。",
        params: &[
            p("id", "string", true, "最上層實體"),
            p("edges", "[u32] | \"all\" | selector", false, "邊：編號清單、\"all\" 全部，或語意選擇器（見 rules.selectors）；編號會驗範圍").default("[]"),
            p("points", "[[f64;3]]", false, "頂點（須與幾何頂點重合）").default("[]"),
            p("delta", "[f64;3]", true, "位移（mm）"),
        ],
        example: r#"{"op":"edge_tweak","id":"$底座","edges":"top_edges","delta":[0,0,2]}"#,
    },
    OpDoc {
        name: "set_material",
        summary: "套用材質預設。overlay 為 true 時仍用物件自己的顏色；color 同時改物件顏色。草圖、組裝與 Instance 不受影響。",
        params: &[
            p("ids", "[string]", true, "最上層物件（群組會作用到子實體）"),
            p("preset", "string", true, "材質預設 id；打錯會列出全部可用的"),
            p("overlay", "bool", false, "疊加物件顏色，預設 false").default("false"),
            p("color", "string", false, "#rrggbb"),
        ],
        example: r#"{"op":"set_material","ids":["$底座"],"preset":"default"}"#,
    },
    OpDoc {
        name: "show_all",
        summary: "顯示所有被隱藏的最上層物件。",
        params: &[],
        example: r#"{"op":"show_all"}"#,
    },
    OpDoc {
        name: "set_sketch_entities",
        summary: "整批取代草圖的圖元（圖元 id 重新編號，約束不動，所以編號對不上的約束會失效，通常先 remove_constraint）。",
        params: &[
            p("id", "string", true, "草圖"),
            p("entities", "[object]", true, "圖元清單，格式同 add_sketch"),
        ],
        example: r#"{"op":"set_sketch_entities","id":"$草圖","entities":[{"type":"circle","c":[0,0],"r":5}]}"#,
    },
    OpDoc {
        name: "set_explode_objects",
        summary: "爆炸對象（0.24.1）：選兩個以上一般物件（實體、草圖、群組）也能爆炸。percent 0 為歸位。組裝的爆炸請用 set_explode。",
        params: &[
            p("ids", "[string]", true, "最上層實體、草圖或群組"),
            p("percent", "f64", true, "爆炸百分比，0 到 100"),
        ],
        example: r#"{"op":"set_explode_objects","ids":["$a","$b"],"percent":50}"#,
    },
    OpDoc {
        name: "add_annotation",
        summary: "新增 3D 永久標註（世界座標）。新標註 id 出現在 created，可用 as 綁定；info 的 annotations 列出全部。",
        params: &[p(
            "annotation",
            "object",
            true,
            "kind 決定欄位：dim（a、b 兩點，可加 offset、label）、radius（center、rim、labelPos、radius，可加 diameter、normal）、angle（vertex、arm1、arm2、arcRadius）、note（p、offset、text）",
        )],
        example: r#"{"op":"add_annotation","annotation":{"kind":"dim","a":[0,0,0],"b":[20,0,0],"offset":5},"as":"尺寸"}"#,
    },
    OpDoc {
        name: "remove_annotation",
        summary: "刪除一個標註。",
        params: &[p("id", "string", true, "標註 id（info 的 annotations，或 add_annotation 的別名）")],
        example: r#"{"op":"remove_annotation","id":"$尺寸"}"#,
    },
    OpDoc {
        name: "clear_annotations",
        summary: "清除全部標註；沒有標註時失敗。",
        params: &[],
        example: r#"{"op":"clear_annotations"}"#,
    },
    OpDoc {
        name: "set_constraint_reference",
        summary: "尺寸約束（distance／angle／radius）在驅動與參考（只顯示、不驅動）之間切換。改回驅動時值取目前量到的值；已被其他約束決定的尺寸不能改回驅動。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("constraint_id", "string", true, "尺寸約束 id"),
            p("reference", "bool", true, "true 當參考尺寸、false 改回驅動"),
        ],
        example: r#"{"op":"set_constraint_reference","sketch_id":"$草圖","constraint_id":"$約束","reference":true}"#,
    },
    OpDoc {
        name: "add_constraint_replacing",
        summary: "過度約束時改用新的：先停用 disable_ids 那幾條，再加新約束並求解（單筆復原）。停用後仍打架或不收斂就整批失敗。新約束 id 出現在 created。",
        params: &[
            p("sketch_id", "string", true, "草圖（最上層物件）"),
            p("constraint", "object", true, "同 add_constraint"),
            p("disable_ids", "[string]", false, "要先停用的既有約束 id").default("[]"),
        ],
        example: r#"{"op":"add_constraint_replacing","sketch_id":"$草圖","constraint":{"type":"radius","circle":"e_2","value":6},"disable_ids":["c_1"]}"#,
    },
    OpDoc {
        name: "anim_clip_add",
        summary: "建立空的動畫段落（0.32.0）。段落不改模型位置；新段落 id 出現在 created，可用 as 綁定，之後用 anim_action_add 加動作。段落與動作清單用 query --anim 查。",
        params: &[
            p("name", "string", true, "段落名稱（不可空白）"),
            p("loop_mode", "string", false, "once（播一次，預設）、loop（循環）、ping_pong（往返）").default("\"once\"").values(&["once", "loop", "ping_pong"]),
            p("export_repeats", "u32", false, "匯出循環／往返的重複次數（須大於 0），預設 1").default("1"),
        ],
        example: r#"{"op":"anim_clip_add","name":"開門","as":"段"}"#,
    },
    OpDoc {
        name: "anim_action_add",
        summary: "在段落最後加入一筆動作。第一次被帶動的目標以目前模型位置作為段落起始姿態。合併動作不能直接加入，要用 anim_group；沿路徑移動用 anim_path_add。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("motion", "object", true, "type 決定欄位：move（delta 位移 mm）、rotate（axis、angle_deg 度可超過 360、pivot）、scale（factor 各軸倍率，可加 pivot）、pose（items 每目標各自變化）、dwell（停留，不需 targets）"),
            p("targets", "[object]", false, "帶動的目標：一般節點 {id}，組裝內實例 {assembly_id, instance_id}；dwell／pose 可省略").default("[]"),
            p("name", "string", false, "動作名稱"),
            p("frame", "string", false, "參照座標系：parent（父層，預設）、local（物件局部）、world（世界）").default("\"parent\"").values(&["parent", "local", "world"]),
            p("duration", "f64", false, "時長（秒，須大於 0），預設 1").default("1"),
            p("start", "string", false, "after_previous（等上一組完成，預設）、with_previous（與上一組同時開始）").default("\"after_previous\"").values(&["after_previous", "with_previous"]),
            p("delay", "f64", false, "延遲（秒，須大於等於 0），預設 0").default("0"),
            p("easing", "string", false, "linear（等速，預設）、ease_in_out（漸快漸慢）").default("\"linear\"").values(&["linear", "ease_in_out"]),
            p("reversed", "bool", false, "反向播放這筆動作，預設 false").default("false"),
        ],
        example: r#"{"op":"anim_action_add","clip_id":"$段","targets":[{"id":"$門"}],"motion":{"type":"rotate","axis":[0,0,1],"angle_deg":-90,"pivot":[0,0,0]},"duration":1.5}"#,
    },
    OpDoc {
        name: "anim_action_edit",
        summary: "修改一筆動作（含合併動作裡的子動作）；沒給的欄位不變。targets 可改指到別的物件，disabled 暫停這筆動作。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("action_id", "string", true, "動作 id，用 query --anim 查"),
            p("name", "string", false, "新名稱"),
            p("targets", "[object]", false, "新的目標清單：{id} 或 {assembly_id, instance_id}"),
            p("motion", "object", false, "新的動作內容，格式同 anim_action_add 的 motion"),
            p("frame", "string", false, "parent、local、world").values(&["parent", "local", "world"]),
            p("duration", "f64", false, "時長（秒，須大於 0）；物理烘焙片段改時長是拉伸取樣資料，不重新模擬"),
            p("start", "string", false, "after_previous、with_previous").values(&["after_previous", "with_previous"]),
            p("delay", "f64", false, "延遲（秒，須大於等於 0）"),
            p("easing", "string", false, "linear、ease_in_out").values(&["linear", "ease_in_out"]),
            p("reversed", "bool", false, "反向播放"),
            p("disabled", "bool", false, "true 暫停這筆動作（不參與播放）"),
        ],
        example: r#"{"op":"anim_action_edit","clip_id":"$段","action_id":"act_1","duration":2}"#,
    },
    OpDoc {
        name: "anim_action_delete",
        summary: "刪除段落內的動作（同一層連續幾筆）。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("action_ids", "[string]", true, "要刪除的動作 id（同一層連續）"),
        ],
        example: r#"{"op":"anim_action_delete","clip_id":"$段","action_ids":["act_1"]}"#,
    },
    OpDoc {
        name: "anim_action_move",
        summary: "把一筆動作移到同一層的 index 位置（0 起算）。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("action_id", "string", true, "動作 id"),
            p("index", "usize", true, "新位置（同一層，0 起算）"),
        ],
        example: r#"{"op":"anim_action_move","clip_id":"$段","action_id":"act_2","index":0}"#,
    },
    OpDoc {
        name: "anim_action_reverse",
        summary: "反向動作：一筆翻轉 reversed；同層連續多筆整串倒過來播。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("action_ids", "[string]", true, "動作 id（同一層連續）"),
        ],
        example: r#"{"op":"anim_action_reverse","clip_id":"$段","action_ids":["act_1"]}"#,
    },
    OpDoc {
        name: "anim_action_copy",
        summary: "複製動作貼到段落最後，可換到別的段落（to_clip_id）與別的目標（targets）。",
        params: &[
            p("clip_id", "string", true, "來源動畫段落"),
            p("action_ids", "[string]", true, "要複製的動作 id（同一層連續）"),
            p("to_clip_id", "string", false, "貼到哪個段落；省略＝同一段落"),
            p("targets", "[object]", false, "換成這些目標：{id} 或 {assembly_id, instance_id}；省略＝原目標"),
        ],
        example: r#"{"op":"anim_action_copy","clip_id":"$段","action_ids":["act_1"],"targets":[{"id":"$右門"}]}"#,
    },
    OpDoc {
        name: "anim_group",
        summary: "把同層連續幾筆動作合併成一筆合併動作，一起移動／編輯。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("action_ids", "[string]", true, "要合併的動作 id（同一層連續）"),
            p("name", "string", false, "合併動作名稱"),
        ],
        example: r#"{"op":"anim_group","clip_id":"$段","action_ids":["act_1","act_2"],"name":"開櫃","as":"組"}"#,
    },
    OpDoc {
        name: "anim_ungroup",
        summary: "解散一筆合併動作，子動作回到原層。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("action_id", "string", true, "合併動作 id"),
        ],
        example: r#"{"op":"anim_ungroup","clip_id":"$段","action_id":"act_3"}"#,
    },
    OpDoc {
        name: "anim_clip_rename",
        summary: "改動畫段落名稱。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("name", "string", true, "新名稱"),
        ],
        example: r#"{"op":"anim_clip_rename","clip_id":"$段","name":"開櫃"}"#,
    },
    OpDoc {
        name: "anim_clip_copy",
        summary: "複製整個段落（動作 id 重新產生）；新段落 id 出現在 created，可用 as 綁定。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("name", "string", false, "複本名稱；省略＝原名加註記"),
        ],
        example: r#"{"op":"anim_clip_copy","clip_id":"$段","as":"副"}"#,
    },
    OpDoc {
        name: "anim_clip_delete",
        summary: "刪除整個動畫段落。",
        params: &[p("clip_id", "string", true, "動畫段落")],
        example: r#"{"op":"anim_clip_delete","clip_id":"$段"}"#,
    },
    OpDoc {
        name: "anim_clip_reorder",
        summary: "把段落移到段落清單的 index 位置（0 起算）。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("index", "usize", true, "新位置（0 起算）"),
        ],
        example: r#"{"op":"anim_clip_reorder","clip_id":"$段","index":0}"#,
    },
    OpDoc {
        name: "anim_clip_reverse",
        summary: "建立反向段落（開門→關門）：原段落不變，新段落在鏡像時間倒著播；新段落 id 出現在 created，可用 as 綁定。",
        params: &[
            p("clip_id", "string", true, "原動畫段落"),
            p("name", "string", false, "反向段落名稱"),
        ],
        example: r#"{"op":"anim_clip_reverse","clip_id":"$段","name":"關門","as":"關"}"#,
    },
    OpDoc {
        name: "anim_clip_play",
        summary: "改段落播放設定：循環方式與匯出重複次數；沒給的欄位不變。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("loop_mode", "string", false, "once、loop、ping_pong").values(&["once", "loop", "ping_pong"]),
            p("export_repeats", "u32", false, "匯出重複次數（須大於 0）"),
        ],
        example: r#"{"op":"anim_clip_play","clip_id":"$段","loop_mode":"ping_pong","export_repeats":3}"#,
    },
    OpDoc {
        name: "anim_clip_update_start",
        summary: "把段落起始姿態更新為目前模型位置（模型搬過之後讓動畫從新位置開始）。",
        params: &[p("clip_id", "string", true, "動畫段落")],
        example: r#"{"op":"anim_clip_update_start","clip_id":"$段"}"#,
    },
    OpDoc {
        name: "anim_from_explode",
        summary: "爆炸圖轉動畫：依爆炸方向與距離產生每件同時平行移出的動作，不改文件的爆炸百分比。沒給 clip_id 就建新段落（created 帶 id，可用 as 綁定）；給 clip_id 加到該段落；再給 action_id 重新產生那筆爆炸動作。需要組裝、零件實例，或先用 set_explode_objects 選物件。",
        params: &[
            p("percent", "f64", false, "爆炸百分比（0..=300，可超過 100 放大），預設 100").default("100"),
            p("duration", "f64", false, "時長（秒，須大於 0），預設 1").default("1"),
            p("clip_id", "string", false, "加到這個段落；省略＝建新段落"),
            p("name", "string", false, "新段落名稱（建新段落時）"),
            p("action_id", "string", false, "重新產生這筆既有的爆炸動作（須與 clip_id 一起給）"),
        ],
        example: r#"{"op":"anim_from_explode","percent":100,"duration":2,"as":"爆"}"#,
    },
    OpDoc {
        name: "anim_path_add",
        summary: "沿路徑移動：依行進順序選草圖圖元串成路徑（可跨多張草圖、不同平面），在段落最後加入動作。段與段斷開超過 join_tol 會報錯並說明相距多少，不自動補線；要接直線在 segments 插入 {kind:\"bridge\"}。路徑跟著之後的草圖編輯變；帶動路徑草圖本身會循環參照報錯。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("targets", "[object]", true, "帶動的目標：{id} 或 {assembly_id, instance_id}"),
            p("segments", "[object]", true, "路徑段（行進順序）：{sketch_id, entity_id}，可加 reversed:true 反向走該段；{kind:\"bridge\"} 是直線補段"),
            p("auto_extend", "bool", false, "從最後一段往後自動串接相接圖元（遇分岔、斷點或閉環停），預設 false").default("false"),
            p("auto_orient", "bool", false, "自動判斷每段走向（依相接端點），預設 true").default("true"),
            p("join_tol", "f64", false, "段與段相接容差（mm），預設 0.01").default("0.01"),
            p("closed_start", "f64", false, "閉環路徑的起點（沿弧長比例 0..1）；開放路徑忽略"),
            p("base", "[f64;3]", false, "基準點（世界座標，騎在路徑上的點）；省略＝目標包圍盒中心"),
            p("align_start", "bool", false, "true 一開始就對齊路徑起點；false（預設）保留目前偏移、沿相同形狀移動，路徑只要接近物件即可").default("false"),
            p("orient", "object", false, "{mode:\"fixed\"} 維持原方向（預設）；{mode:\"tangent\", forward, up} 沿切線轉向"),
            p("name", "string", false, "動作名稱"),
            p("duration", "f64", false, "時長（秒，須大於 0），預設 1").default("1"),
            p("start", "string", false, "after_previous（預設）、with_previous").default("\"after_previous\"").values(&["after_previous", "with_previous"]),
            p("delay", "f64", false, "延遲（秒，須大於等於 0），預設 0").default("0"),
            p("easing", "string", false, "linear（預設）、ease_in_out").default("\"linear\"").values(&["linear", "ease_in_out"]),
            p("reversed", "bool", false, "反向播放這筆動作，預設 false").default("false"),
        ],
        example: r#"{"op":"anim_path_add","clip_id":"$段","targets":[{"id":"$車"}],"segments":[{"sketch_id":"$軌道","entity_id":"e_1"}],"duration":3}"#,
    },
    OpDoc {
        name: "apply_anim_pose",
        summary: "把段落在 t 秒的姿態寫回模型位置（段落本身不改模型，這個操作才改）。t 超出段落長度會夾到起訖。",
        params: &[
            p("clip_id", "string", true, "動畫段落"),
            p("t", "f64", true, "時間（秒）"),
        ],
        example: r#"{"op":"apply_anim_pose","clip_id":"$段","t":1.5}"#,
    },
    OpDoc {
        name: "interact_node_set",
        summary: "在物件上放互動節點，設定六個自由度；之後在「互動」預覽可拖動。一個物件一個節點，重送會取代。",
        params: &[
            p("target", "object", true, "會被帶動的物件：{\"id\":…} 或 {\"assembly_id\":…,\"instance_id\":…}"),
            p("pos", "[f64;3]", false, "節點原點（世界座標 mm），省略＝物件原點"),
            p("rot_deg", "[f64;3]", false, "節點方向，繞世界 X、Y、Z 的角度（度）").default("[0,0,0]"),
            p("dofs", "object", false, "鍵 tx、ty、tz（mm）與 rx、ry、rz（度），值為 \"fixed\"、\"free\" 或 [最小,最大]；沒列出的固定。範圍要包含目前位置（新節點為 0）").default("{}"),
            p("attach", "object", false, "接在哪個物件上（格式同 target），會跟著它動；省略＝不接"),
        ],
        example: r#"{"op":"interact_node_set","target":{"id":"s_1"},"pos":[0,0,0],"dofs":{"rz":[0,90]},"as":"鉸鏈"}"#,
    },
    OpDoc {
        name: "interact_track_set",
        summary: "讓物件沿著草圖線、實體的邊或面移動，並接在路徑所在的物件上。圓柱面會變成繞軸轉加沿軸滑的一般節點。",
        params: &[
            p("target", "object", true, "會被帶動的物件：{\"id\":…} 或 {\"assembly_id\":…,\"instance_id\":…}"),
            p("source_id", "string", true, "路徑所在的草圖或實體 id"),
            p("edge", "u32", false, "實體的邊編號（query --edges）；邊與面擇一"),
            p("face", "u32", false, "實體的面編號（query --faces）"),
            p("entity_id", "string", false, "草圖裡的線 id，端點相連的線會接成一條；省略＝第一條"),
            p("contact", "[f64;3]", false, "接觸點取路徑上離這裡最近的位置（世界座標 mm），省略＝物件原點"),
            p("follow", "bool", false, "跟著路徑或表面轉向；false＝保持原來的方向").default("true"),
            p("range", "[f64;2]", false, "只能在路徑的這一段移動（離起點的長度 mm），要包含目前位置；只用於線與邊"),
        ],
        example: r#"{"op":"interact_track_set","target":{"id":"s_1"},"source_id":"$草圖","as":"軌道"}"#,
    },
    OpDoc {
        name: "interact_node_delete",
        summary: "刪除互動節點，物件不動。",
        params: &[p("id", "string", true, "節點 id（info 的 interact_nodes）")],
        example: r#"{"op":"interact_node_delete","id":"node_1"}"#,
    },
    OpDoc {
        name: "interact_logic_set",
        summary: "取代整份互動程式（Blockly 積木的 JSON）。積木有問題也會寫入，用 info 的 interact_logic 查 issues。在桌面、網頁版試玩，或匯出的 HTML、Bevy 專案裡執行。",
        params: &[
            p("workspace", "object|string", true, "Blockly 工作區；積木接得長時改傳 JSON 文字，也收 Blockly 舊的 XML 文字。欄位 OBJ 填物件 id（組裝零件為 組裝id/零件id）、NODE 填節點 id、CLIP 填段落 id；{} 清空"),
        ],
        example: r##"{"op":"interact_logic_set","workspace":{"blocks":{"languageVersion":0,"blocks":[{"type":"d123_on_click","id":"a","fields":{"OBJ":"s_1","AGAIN":"ignore"},"next":{"block":{"type":"d123_set_color","id":"b","fields":{"OBJ":"s_1","COLOR":"#f5c518"}}}}]}}}"##,
    },
    OpDoc {
        name: "interact_camera_set",
        summary: "取代整份鏡頭設定：存下的視角、開場鏡頭、玩家能不能轉動或縮放。在桌面、網頁版試看，並用於匯出的 HTML 與 Bevy 專案。全部省略就是清空。",
        params: &[
            p("shots", "object[]", false, "鏡頭清單，每個有 name、pos 與 target（世界座標 mm），可加 fov（畫面正中央正方形的視角，5～120 度，預設 35）、flat（true＝2D 正交投影，遠近一樣大）、roll（左右傾斜的度數，正的往右歪）、path（錄下的移動：{frames:[[秒, 鏡頭x,y,z, 看著x,y,z, 傾斜],…]}，從 0 秒開始，中間直線內插；省略時位置沒改的鏡頭沿用原來錄的）與 id").default("[]"),
            p("start", "string", false, "開場鏡頭的名稱或 id；省略＝打開時看全部物件"),
            p("lock_turn", "bool", false, "true＝玩家不能轉動視角").default("false"),
            p("lock_zoom", "bool", false, "true＝玩家不能縮放與平移").default("false"),
        ],
        example: r#"{"op":"interact_camera_set","shots":[{"name":"門口","pos":[0,-300,80],"target":[0,0,20]}],"start":"門口","lock_turn":true}"#,
    },
    OpDoc {
        name: "interact_pose_apply",
        summary: "把物件移到節點自由度的指定值並寫回模型；接在它身上的物件一起動。",
        params: &[
            p("id", "string", true, "節點 id（info 的 interact_nodes）"),
            p("values", "object", true, "鍵 tx、ty、tz（mm）與 rx、ry、rz（度）的目標值；超出範圍或固定的自由度會報錯"),
        ],
        example: r#"{"op":"interact_pose_apply","id":"node_1","values":{"rz":45}}"#,
    },
    OpDoc {
        name: "undo",
        summary: "復原上一步（一個操作一個步驟）。",
        params: &[],
        example: r#"{"op":"undo"}"#,
    },
    OpDoc {
        name: "redo",
        summary: "重做剛剛復原的一步。",
        params: &[],
        example: r#"{"op":"redo"}"#,
    },
];

fn param_json(p: &ParamDoc) -> Value {
    // default 存的是 JSON 字面字串，輸出時還原成 JSON 值；沒固定預設回 null
    let default: Value = p
        .default
        .map(|d| serde_json::from_str(d).expect("參數 default 必須是合法 JSON 字面"))
        .unwrap_or(Value::Null);
    json!({
        "name": p.name,
        "type": p.ty,
        "required": p.required,
        "doc": p.doc,
        "default": default,
        "enum": p.enum_values,
    })
}

fn op_json(doc: &OpDoc) -> Value {
    let example: Value = serde_json::from_str(doc.example).expect("操作說明的範例必須是合法 JSON");
    json!({
        "name": doc.name,
        "summary": doc.summary,
        "params": doc.params.iter().map(param_json).collect::<Vec<Value>>(),
        "example": example,
    })
}

/// 精簡 catalog：每 op 一行（名稱＋參數名/型別/必填/預設/enum＋摘要），
/// 由同一份 `OPS` 資料產生、與完整版同源防脫節。AI 面板每輪把這份
/// 送進 prompt（完整 `--detail` 太大）；模型參數寫錯時靠批次錯誤的
/// field／hint 自我修正。`policy` 決定列哪些 op（面板不列檔案存取 op，
/// 模型就不會想用）。格式範例：
/// `add_prim(kind:string![box|sphere|...], params:object?, pos:[f64;3]?=[0,0,0]) — 新增基本實體…`
/// （`!` 必填、`?` 可省略、`=值` 是省略時的預設）。
pub fn compact_catalog(policy: crate::OpPolicy) -> String {
    let mut out = String::new();
    for doc in OPS.iter().filter(|o| policy.allows(o.name)) {
        out.push_str(doc.name);
        out.push('(');
        for (i, p) in doc.params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(p.name);
            out.push(':');
            out.push_str(p.ty);
            out.push(if p.required { '!' } else { '?' });
            if !p.enum_values.is_empty() {
                out.push('[');
                out.push_str(&p.enum_values.join("|"));
                out.push(']');
            }
            if let Some(d) = p.default {
                out.push('=');
                out.push_str(d);
            }
        }
        out.push_str(") — ");
        out.push_str(doc.summary);
        out.push('\n');
    }
    out
}

/// 粗估文字的 token 數（面板顯示預估成本用，不是計費依據）：
/// CJK 字元約 1 token／字，其餘約 4 字元／token。
pub fn estimate_tokens(text: &str) -> usize {
    let mut cjk = 0usize;
    let mut other = 0usize;
    for c in text.chars() {
        if ('\u{4e00}'..='\u{9fff}').contains(&c)
            || ('\u{3400}'..='\u{4dbf}').contains(&c)
            || ('\u{f900}'..='\u{faff}').contains(&c)
        {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    cjk + other.div_ceil(4)
}

/// 通用規則（機器可讀）：長度、座標、別名與執行語義。給 AI 代理一次讀完，
/// 不必從原始碼註解猜。
fn rules_json() -> Value {
    json!({
        "units": "mm",
        "angle_unit": "deg",
        "up_axis": "z",
        "note": "ops 數值永遠是 mm，不受文件顯示單位影響（info 另回 display_unit）；角度是度；Z 朝上；沒有特別說明時旋轉中心是世界原點",
        "alias": "每個操作可加 \"as\": \"名稱\" 綁定別名（該操作有新增物件時）；之後以 $名稱 引用，$last 指上一個新建的物件",
        "references": "物件引用可寫 id、$別名或 $last；id、sketch、host 與所有 *_id 欄位可用別名，ids 與 *_ids 陣列欄位可混用別名與 id，巢狀物件內的同名鍵一併處理",
        "batch": "run 依序執行 1..=1000 個操作，全部成功才寫檔；任何一步失敗檔案完全不變，錯誤帶 op_index／op_name／field 與已完成步驟的 results，可整批修正後安全重跑",
        "dry_run": "run --dry-run 在記憶體完整試跑（含幾何驗算）不存檔，回傳附執行後的 info 摘要",
        "unknown_fields": "操作與參數多出未定義欄位直接報 E_SCHEMA，不會默默忽略",
        "selectors": {
            "note": "fillet／chamfer／edge_tweak 的 edges、shell 的 faces、face_extrude 的 face 除了編號與 \"all\"（face 不接受 \"all\"），也接受語意選擇器：字串簡寫如 \"top_face\"，或帶參數物件如 {\"select\":\"faces_by_normal\",\"normal\":[0,0,1],\"angle_deg\":5}。選擇器在操作執行當下對當下幾何以世界座標解析（同批次前面的操作結果算在內），不受編號變動影響。單數選擇器必須恰好一筆，平局回 E_AMBIGUOUS 列候選、不自動挑；複數選擇器選到 0 筆回 E_NOT_FOUND。未知名稱或參數錯誤回 E_SCHEMA。query --select 可先驗證選擇器選到哪些編號。選擇器只作用在一般實體節點（組裝實例／Instance 不能直接做特徵操作）。",
            "faces": "top_face／bottom_face（平面法向朝 ±Z 中最高／最低，angle_deg 預設 5）、largest_face／smallest_face（面積最大／最小）、vertical_faces／horizontal_faces（平面法向水平／垂直，angle_deg 預設 5）、faces_by_normal（normal 必填、angle_deg 預設 5）、planar_faces／curved_faces、face_near（point 必填、max_dist 可選，選中心最近的面）",
            "edges": "longest_edge／shortest_edge、vertical_edges／horizontal_edges（直線邊方向垂直／水平，angle_deg 預設 5）、edges_by_dir（dir 必填、正反向皆算、angle_deg 預設 5）、closed_edges／open_edges（封閉曲線邊如圓邊／一般邊）、top_edges／bottom_edges（中點高度在最高／最低 tol 內，tol 預設 0.01mm）、edge_near（point 必填、max_dist 可選，選中點最近的邊）",
        },
        "mcp": "drawing123d-cli mcp [--root DIR] 是 MCP server（stdio）：8 個 tool 鏡射 CLI 子命令 new/info/run/query/ops/export/snapshot/lint，參數同 args（run 的 ops 直接給陣列，不用檔案）。所有檔案路徑限制在 root 內（省略 root 用啟動時工作目錄），跳出 root 回錯誤。tool 失敗回 isError 且 structuredContent 是同一 envelope（code/op_index/hint 可自我修正）；snapshot 回 PNG image content 可直接看圖。無跨呼叫狀態，每次呼叫讀檔。",
        "lint": {
            "note": "幾何檢查（CLI 子命令 lint <file> [--json]，不是 op）：只報告、不阻擋存檔或匯出。run 後跑 lint，error 級必須修、warning 級須向使用者報告。結束碼：有 error 級問題非 0，--strict 時 warning 也非 0。報告 data 含 summary{errors,warnings,infos}、issues[{rule,severity,object_id,object_name,message,measured,threshold,hint}]（message/hint 英文）、checked_objects、skipped[{check,reason}]、options。量測值來自網格、是近似值。",
            "rules": "error：empty_document、mesh_failed。warning：sketch_no_region、sketch_under_defined（衝突約束）、not_single_solid、bad_faces、not_watertight、tiny_volume、flat_bbox、small_fillet、small_chamfer、thin_shell、small_hole、thin_wall（射線量測真壁厚）、interference（布林交集體積）。info：sketch_under_defined（自由度未滿）、tiny_face、short_edge、hidden_objects、duplicate_name、unnamed、no_material、bbox_overlap（僅包圍盒重疊、未確認干涉）。",
            "thresholds": "門檻 mm、預設以 FDM 列印為假設，皆可覆寫、設 0 停用：--min-wall 1.2、--min-hole-d 1.0、--min-fillet-r 0.2、--min-chamfer-d 0.2、--tiny-face-area 0.01、--short-edge 0.05。干涉布林預設實體數 ≤16 自動跑，--interference 一律跑、--no-interference 只做 bbox 提示；隱藏實體不參與干涉配對。接觸與分離在布林路徑無法區分，交集體積近零不報。",
        },
    })
}

impl Api {
    /// 沒給名稱：回全部操作的名稱與摘要；`detail` 為真時一次回全部完整說明
    /// （參數、預設值、enum、範例）加通用規則。給了名稱回該操作的完整說明。
    pub fn ops(&self, a: &OpsArgs) -> ApiResult {
        match &a.name {
            None if a.detail => Ok(json!({
                "rules": rules_json(),
                "count": OPS.len(),
                "ops": OPS.iter().map(op_json).collect::<Vec<Value>>(),
            })),
            None => Ok(json!({
                "rules": rules_json(),
                "count": OPS.len(),
                "ops": OPS.iter().map(|o| json!({"name": o.name, "summary": o.summary})).collect::<Vec<Value>>(),
            })),
            Some(name) => {
                let doc = OPS
                    .iter()
                    .find(|o| o.name == name.as_str())
                    .ok_or_else(|| ApiError::new(Code::NotFound, format!("沒有這個操作：{name}")).with_hint("執行 ops 可以看全部操作名稱"))?;
                Ok(op_json(doc))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::args::{NewArgs, OpsArgs, RunArgs};
    use crate::ops::Op;
    use crate::{test_dir, Api, Code, Paths};
    use serde_json::Value;
    use std::collections::BTreeSet;

    #[test]
    fn 每個範例都能反序列化成_op() {
        for doc in super::OPS {
            let mut v: Value = serde_json::from_str(doc.example).unwrap_or_else(|e| panic!("{} 範例不是合法 JSON：{e}", doc.name));
            // `as` 是 run 的別名欄位，不屬於 Op
            v.as_object_mut().unwrap().remove("as");
            serde_json::from_value::<Op>(v).unwrap_or_else(|e| panic!("{} 範例無法解析成 Op：{e}", doc.name));
        }
    }

    /// 從 `ops/op.rs` 原始碼解析 `Op` enum 的變體與欄位（防脫節守門）：
    /// 新增／改名變體或欄位但忘了更新說明表，CI 直接爆。
    /// 解析規則對應目前寫法：變體在 4 空格縮排、欄位在 8 空格縮排或同行
    /// `{ a: T, b: U }`；`#[serde(...)]` 屬性行跳過。
    fn op_enum_fields() -> std::collections::BTreeMap<String, BTreeSet<String>> {
        parse_op_enum_fields(include_str!("ops/op.rs"))
    }

    fn parse_op_enum_fields(src: &str) -> std::collections::BTreeMap<String, BTreeSet<String>> {
        // Windows checkout 可能把原始碼換成 CRLF（core.autocrlf），先正規化
        // 換行，否則下面找 enum 結尾的 "\n}\n" 會找不到而 panic。
        let normalized = src.replace("\r\n", "\n");
        let src = normalized.as_str();
        let start = src.find("pub enum Op {").expect("找不到 Op enum");
        let body = &src[start..];
        let end = body.find("\n}\n").expect("找不到 Op enum 結尾");
        let mut map: std::collections::BTreeMap<String, BTreeSet<String>> = Default::default();
        let mut current: Option<String> = None;
        for line in body[..end].lines().skip(1) {
            let trimmed = line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with("//")
                || trimmed.starts_with("#[")
                || trimmed.starts_with('}')
            {
                continue;
            }
            if line.starts_with("    ") && !line.starts_with("        ") {
                // 變體行：PascalCase 名稱，後接 `{`、`,` 或同行欄位
                let name: String = trimmed.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                assert!(!name.is_empty(), "無法解析 Op 變體行：{line}");
                let snake = name
                    .chars()
                    .enumerate()
                    .flat_map(|(i, c)| {
                        if c.is_ascii_uppercase() && i > 0 {
                            vec!['_', c.to_ascii_lowercase()]
                        } else {
                            vec![c.to_ascii_lowercase()]
                        }
                    })
                    .collect::<String>();
                let mut fields = BTreeSet::new();
                if let (Some(a), Some(b)) = (line.find('{'), line.rfind('}')) {
                    if b > a {
                        for part in line[a + 1..b].split(',') {
                            if let Some((field, _)) = part.split_once(':') {
                                let field = field.trim().trim_start_matches("#[serde(default)]").trim();
                                if !field.is_empty() {
                                    fields.insert(field.to_owned());
                                }
                            }
                        }
                    }
                }
                current = Some(snake.clone());
                map.insert(snake, fields);
            } else if line.starts_with("        ") {
                if let (Some(cur), Some((field, _))) = (&current, trimmed.split_once(':')) {
                    let field = field.trim();
                    if field.chars().all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())
                        && !field.is_empty()
                    {
                        map.get_mut(cur).unwrap().insert(field.to_owned());
                    }
                }
            }
        }
        map
    }

    #[test]
    fn op_enum_解析容忍_crlf_換行() {
        // Windows CRLF checkout 回歸測試：同一份原始碼換成 CRLF 後解析結果不變。
        let lf = include_str!("ops/op.rs").replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        assert_eq!(parse_op_enum_fields(&crlf), parse_op_enum_fields(&lf));
    }

    #[test]
    fn 說明表與_op_enum_變體及欄位一致() {
        let expected = op_enum_fields();
        let names: Vec<&str> = super::OPS.iter().map(|o| o.name).collect();
        let unique: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len(), "操作名稱重複");
        let expected_names: BTreeSet<&str> = expected.keys().map(String::as_str).collect();
        assert_eq!(unique, expected_names, "說明表與 Op 變體不一致（缺或多出操作）");
        for doc in super::OPS {
            let documented: BTreeSet<String> = doc.params.iter().map(|p| p.name.to_owned()).collect();
            assert_eq!(
                documented.len(),
                doc.params.len(),
                "{} 參數名稱重複",
                doc.name
            );
            assert_eq!(
                &documented, &expected[doc.name],
                "{} 說明表參數與 Op 欄位不一致",
                doc.name
            );
            for p in doc.params {
                if let Some(d) = p.default {
                    let _: Value = serde_json::from_str(d)
                        .unwrap_or_else(|e| panic!("{}.{} default 不是合法 JSON：{e}", doc.name, p.name));
                }
            }
        }
    }

    #[test]
    fn ops_detail_一次回全部完整說明與規則() {
        let api = Api::new(Paths::unrestricted());
        let v = api.ops(&OpsArgs { name: None, detail: true }).unwrap();
        assert_eq!(v["count"], super::OPS.len());
        assert_eq!(v["rules"]["units"], "mm");
        let ops = v["ops"].as_array().unwrap();
        assert_eq!(ops.len(), super::OPS.len());
        let add_prim = ops.iter().find(|o| o["name"] == "add_prim").unwrap();
        let kind = add_prim["params"].as_array().unwrap().iter().find(|p| p["name"] == "kind").unwrap();
        assert!(kind["enum"].as_array().unwrap().iter().any(|e| e == "box"));
        let pos = add_prim["params"].as_array().unwrap().iter().find(|p| p["name"] == "pos").unwrap();
        assert_eq!(pos["default"], serde_json::json!([0, 0, 0]));
        // 清單模式仍只有名稱與摘要（相容舊呼叫端）
        let list = api.ops(&OpsArgs { name: None, detail: false }).unwrap();
        assert!(list["ops"][0].get("params").is_none());
    }

    #[test]
    fn ops_add_prim_回傳參數() {
        let api = Api::new(Paths::unrestricted());
        let v = api.ops(&OpsArgs { name: Some("add_prim".into()), detail: false }).unwrap();
        assert!(!v["params"].as_array().unwrap().is_empty());
    }

    #[test]
    fn 找不到的操作回傳_not_found() {
        let api = Api::new(Paths::unrestricted());
        let err = api.ops(&OpsArgs { name: Some("nope".into()), detail: false }).unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }

    #[test]
    fn 精簡_catalog_含全部_op_且遠小於完整版() {
        let all = super::compact_catalog(crate::OpPolicy::All);
        for doc in super::OPS {
            assert!(
                all.lines().any(|l| l.starts_with(&format!("{}(", doc.name))),
                "精簡 catalog 缺 {}",
                doc.name
            );
        }
        // 面板版不列檔案存取 op，其餘照列
        let panel = super::compact_catalog(crate::OpPolicy::Panel);
        for name in crate::PANEL_FORBIDDEN_OPS {
            assert!(
                !panel.lines().any(|l| l.starts_with(&format!("{name}("))),
                "面板 catalog 不應列 {name}"
            );
        }
        assert_eq!(panel.lines().count(), super::OPS.len() - crate::PANEL_FORBIDDEN_OPS.len());
        // 大小：精簡版應在完整 detail JSON 的 1/3 以下（面板每輪送出成本）
        let api = Api::new(Paths::unrestricted());
        let detail = api.ops(&OpsArgs { name: None, detail: true }).unwrap().to_string();
        assert!(
            panel.len() * 3 < detail.len(),
            "精簡 catalog {} bytes，完整版 {} bytes，未壓到 1/3 以下",
            panel.len(),
            detail.len()
        );
        // 參數格式：必填 !、可省略 ?、預設 =值、enum [a|b]
        let add_prim = all.lines().find(|l| l.starts_with("add_prim(")).unwrap();
        assert!(add_prim.contains("kind:string![box|"), "{add_prim}");
        assert!(add_prim.contains("pos:[f64;3]?=[0,0,0]"), "{add_prim}");
    }

    #[test]
    fn 有_path_參數的_op_必須在面板禁用表() {
        // 防脫節守門：日後新增檔案存取 op（參數叫 path）若忘了登記
        // PANEL_FORBIDDEN_OPS，AI 面板白名單就會漏放，CI 直接爆。
        for doc in super::OPS {
            if doc.params.iter().any(|p| p.name == "path") {
                assert!(
                    crate::PANEL_FORBIDDEN_OPS.contains(&doc.name),
                    "{} 有 path 參數但不在 PANEL_FORBIDDEN_OPS",
                    doc.name
                );
            }
        }
        // 反向：禁用表裡的名字都必須是真實 op
        for name in crate::PANEL_FORBIDDEN_OPS {
            assert!(super::OPS.iter().any(|o| o.name == *name), "禁用表有不存在的 op：{name}");
        }
    }

    #[test]
    fn token_估計粗略合理() {
        assert_eq!(super::estimate_tokens(""), 0);
        assert_eq!(super::estimate_tokens(&"a".repeat(400)), 100);
        assert_eq!(super::estimate_tokens(&"盒".repeat(50)), 50);
        let panel = super::compact_catalog(crate::OpPolicy::Panel);
        let est = super::estimate_tokens(&panel);
        assert!(est > 500 && est < 20000, "面板 catalog 預估 token 應在合理範圍，實際 {est}");
    }

    /// `skills/drawing123d/examples/` 的範例庫：每個範例都要能反序列化成
    /// `Op`，而且在空白專案上 dry-run 整批通過（含幾何驗算、不寫檔），
    /// 保證 skill 文件裡的範例跟目前的操作目錄一致。
    #[test]
    fn 範例庫五個範例都能反序列化並_dry_run_通過() {
        // 路徑相對本檔（crates/automation/src/）：../../../ 回到 repo 根目錄
        let examples: [(&str, &str); 5] = [
            (
                "bracket",
                include_str!("../../../skills/drawing123d/examples/bracket.json"),
            ),
            (
                "enclosure",
                include_str!("../../../skills/drawing123d/examples/enclosure.json"),
            ),
            (
                "flange",
                include_str!("../../../skills/drawing123d/examples/flange.json"),
            ),
            (
                "sketch-extrude",
                include_str!("../../../skills/drawing123d/examples/sketch-extrude.json"),
            ),
            (
                "threaded-part",
                include_str!("../../../skills/drawing123d/examples/threaded-part.json"),
            ),
        ];
        for (name, raw) in examples {
            let ops: Vec<Value> = serde_json::from_str(raw)
                .unwrap_or_else(|e| panic!("{name} 範例不是合法的 JSON 陣列：{e}"));
            assert!(!ops.is_empty(), "{name} 範例不可是空陣列");
            for op in &ops {
                let mut v = op.clone();
                // `as` 是 run 的別名欄位，不屬於 Op
                v.as_object_mut()
                    .unwrap_or_else(|| panic!("{name} 範例的操作必須是物件：{op}"))
                    .remove("as");
                serde_json::from_value::<Op>(v)
                    .unwrap_or_else(|e| panic!("{name} 範例的操作無法解析成 Op：{e}（{op}）"));
            }
            let dir = test_dir(&format!("examples-{name}"));
            let mut api = Api::new(Paths::rooted(&dir).unwrap());
            api.create(&NewArgs { file: "p.d123".into(), force: false })
                .unwrap_or_else(|e| panic!("{name} 建立空白專案失敗：{e:?}"));
            let op_count = ops.len();
            let v = api
                .run(&RunArgs { file: "p.d123".into(), ops, dry_run: true, ..Default::default() })
                .unwrap_or_else(|e| panic!("{name} 範例 dry-run 失敗：{e:?}"));
            assert_eq!(v["saved"], false, "{name} dry-run 不可寫檔");
            assert_eq!(
                v["results"].as_array().unwrap().len(),
                op_count,
                "{name} 每個操作都要有結果"
            );
            assert!(
                !v["info"]["objects"].as_array().unwrap().is_empty(),
                "{name} dry-run 後應有物件"
            );
        }
    }
}
