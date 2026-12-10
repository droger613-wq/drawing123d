//! 操作說明表：每個 `Op` 變體一筆，給代理與使用者查用法，不用看原始碼。
//!
//! 通用規則：長度單位 mm、角度單位度、Z 朝上；沒有特別說明時，旋轉中心是世界原點。
//! 物件引用可以寫 id、`$別名`，或 `$last`（上一個新建的物件）。

use crate::args::OpsArgs;
use crate::{Api, ApiError, ApiResult, Code};
use serde_json::{json, Value};

pub struct ParamDoc {
    pub name: &'static str,
    pub ty: &'static str,
    pub required: bool,
    pub doc: &'static str,
}

pub struct OpDoc {
    pub name: &'static str,
    pub summary: &'static str,
    pub params: &'static [ParamDoc],
    /// 一個 JSON 物件；測試會確認它能反序列化成 `Op`。
    pub example: &'static str,
}

const fn p(name: &'static str, ty: &'static str, required: bool, doc: &'static str) -> ParamDoc {
    ParamDoc { name, ty, required, doc }
}

pub const OPS: &[OpDoc] = &[
    OpDoc {
        name: "add_prim",
        summary: "新增基本實體（方塊、圓柱、球等）。原點位置依形狀不同，見各參數說明。",
        params: &[
            p("kind", "string", true, "box、sphere、cylinder、cone、torus、wedge、prism、pyramid、hemisphere、thread"),
            p("params", "object", false, "尺寸，鍵名依形狀：box／wedge 用 w、d、h（XY 置中，底面 z=0）；cylinder 用 r、h（底面 z=0）；cone 用 r1、r2、h（底面 z=0）；sphere／hemisphere 用 r（中心 (0,0,r)）；torus 用 R、r（中心 (0,0,r)）；prism／pyramid 用 n、r、h"),
            p("pos", "[f64;3]", false, "位置（mm），預設 [0,0,0]"),
            p("rot_deg", "[f64;3]", false, "繞 X、Y、Z 旋轉的角度（度），預設 [0,0,0]"),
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
            p("pivot", "[f64;3]", false, "旋轉中心（mm），預設世界原點"),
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
            p("kind", "string", true, "rect、circle、ellipse、polygon"),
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
        summary: "把草圖或 2D 面拉伸成實體。兩個以上封閉區域時要用 point 指定哪一個。",
        params: &[
            p("sketch", "string", true, "草圖或 2D 面"),
            p("dist", "f64", true, "拉伸距離（mm），沿草圖法向"),
            p("draft_deg", "f64", false, "側壁拔模角（度），預設 0"),
            p("mode", "string", false, "auto、new、union、cut、common，預設 auto"),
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
            p("angle_deg", "f64", false, "旋轉角度（度），預設 360"),
            p("mode", "string", false, "auto、new、union、cut、common，預設 auto"),
            p("point", "[f64;2]", false, "草圖平面上的一點，用來選區域"),
        ],
        example: r#"{"op":"revolve","sketch":"$草圖","axis":"y","angle_deg":360}"#,
    },
    OpDoc {
        name: "boolean",
        summary: "布林運算。ids[0] 是目標，其餘是工具；cut 是目標減掉工具，common 是交集。",
        params: &[
            p("kind", "string", true, "union（聯集）、cut（差集）、common（交集）"),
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
            p("axis", "string", true, "x、y、z"),
            p("mode", "string", true, "min（最小）、center（中心）、max（最大）"),
        ],
        example: r#"{"op":"align","ids":["$底座","$柱子"],"axis":"z","mode":"min"}"#,
    },
    OpDoc {
        name: "import",
        summary: "匯入 STL、STEP（.step／.stp）、123dx、SVG、DXF 檔案。路徑相對於工作資料夾。",
        params: &[p("path", "string", true, "檔案路徑，副檔名決定格式")],
        example: r#"{"op":"import","path":"零件.step","as":"零件"}"#,
    },
    OpDoc {
        name: "convert_mesh",
        summary: "把網格物件轉成可編輯的 STEP 實體。ids 空白時轉換全部網格。",
        params: &[
            p("ids", "[string]", false, "網格物件，預設全部"),
            p("mode", "string", false, "smart（預設）、native、planar、raw"),
        ],
        example: r#"{"op":"convert_mesh","ids":["$網格"],"mode":"smart"}"#,
    },
    OpDoc {
        name: "fillet",
        summary: "對實體的邊做圓角。半徑太大會失敗（E_OP 或 E_KERNEL），文件不會改變。",
        params: &[
            p("id", "string", true, "實體"),
            p("edges", "[u32] 或 \"all\"", true, "邊的編號，特徵操作後編號會改變，要先用 query 查"),
            p("r", "f64", true, "圓角半徑（mm）"),
        ],
        example: r#"{"op":"fillet","id":"$底座","edges":[0,1],"r":2}"#,
    },
    OpDoc {
        name: "chamfer",
        summary: "對實體的邊做倒角。",
        params: &[
            p("id", "string", true, "實體"),
            p("edges", "[u32] 或 \"all\"", true, "邊的編號，特徵操作後編號會改變"),
            p("d", "f64", true, "倒角距離（mm）"),
        ],
        example: r#"{"op":"chamfer","id":"$底座","edges":[0],"d":1}"#,
    },
    OpDoc {
        name: "shell",
        summary: "抽殼：移除指定的面，剩下的壁厚為 thickness。面的編號特徵後會改變，要先用 query 查。",
        params: &[
            p("id", "string", true, "實體"),
            p("faces", "[u32]", true, "要開口的面（編號）"),
            p("thickness", "f64", true, "壁厚（mm）"),
            p("dir", "string", false, "in（向內，預設）、out、both"),
        ],
        example: r#"{"op":"shell","id":"$底座","faces":[5],"thickness":1}"#,
    },
    OpDoc {
        name: "face_extrude",
        summary: "從實體的一個面往外（或往內）拉伸。group 內部的面要用 mode new。",
        params: &[
            p("id", "string", true, "實體"),
            p("face", "u32", true, "面的編號"),
            p("dist", "f64", true, "拉伸距離（mm），負數往內"),
            p("draft_deg", "f64", false, "拔模角（度），預設 0"),
            p("mode", "string", false, "auto、new、union、cut、common，預設 auto"),
        ],
        example: r#"{"op":"face_extrude","id":"$底座","face":5,"dist":5}"#,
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
    json!({"name": p.name, "type": p.ty, "required": p.required, "doc": p.doc})
}

impl Api {
    /// 沒給名稱回全部操作的名稱與摘要；給了名稱回該操作的完整說明。
    pub fn ops(&self, a: &OpsArgs) -> ApiResult {
        match &a.name {
            None => Ok(json!({
                "ops": OPS.iter().map(|o| json!({"name": o.name, "summary": o.summary})).collect::<Vec<Value>>(),
            })),
            Some(name) => {
                let doc = OPS
                    .iter()
                    .find(|o| o.name == name.as_str())
                    .ok_or_else(|| ApiError::new(Code::NotFound, format!("沒有這個操作：{name}")).with_hint("執行 ops 可以看全部操作名稱"))?;
                let example: Value = serde_json::from_str(doc.example).expect("操作說明的範例必須是合法 JSON");
                Ok(json!({
                    "name": doc.name,
                    "summary": doc.summary,
                    "params": doc.params.iter().map(param_json).collect::<Vec<Value>>(),
                    "example": example,
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::args::OpsArgs;
    use crate::ops::Op;
    use crate::{Api, Code, Paths};
    use serde_json::Value;
    use std::collections::BTreeSet;

    /// 所有 `Op` 變體的操作名稱；新增變體時這裡與 `OPS` 都要更新。
    const VARIANTS: &[&str] = &[
        "add_prim", "translate", "rotate", "scale", "set_transform", "set_params", "set_color", "set_hidden", "rename", "delete",
        "group", "ungroup", "duplicate", "add_face", "add_sketch", "extrude", "revolve", "boolean", "pattern", "align", "import",
        "convert_mesh", "fillet", "chamfer", "shell", "face_extrude", "undo", "redo",
    ];

    #[test]
    fn 每個範例都能反序列化成_op() {
        for doc in super::OPS {
            let mut v: Value = serde_json::from_str(doc.example).unwrap_or_else(|e| panic!("{} 範例不是合法 JSON：{e}", doc.name));
            // `as` 是 run 的別名欄位，不屬於 Op
            v.as_object_mut().unwrap().remove("as");
            serde_json::from_value::<Op>(v).unwrap_or_else(|e| panic!("{} 範例無法解析成 Op：{e}", doc.name));
        }
    }

    #[test]
    fn 操作名稱不重複且涵蓋所有變體() {
        let names: Vec<&str> = super::OPS.iter().map(|o| o.name).collect();
        let unique: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len(), "操作名稱重複");
        let expected: BTreeSet<&str> = VARIANTS.iter().copied().collect();
        assert_eq!(unique, expected, "說明表與 Op 變體不一致");
    }

    #[test]
    fn ops_add_prim_回傳參數() {
        let api = Api::new(Paths::unrestricted());
        let v = api.ops(&OpsArgs { name: Some("add_prim".into()) }).unwrap();
        assert!(!v["params"].as_array().unwrap().is_empty());
    }

    #[test]
    fn 找不到的操作回傳_not_found() {
        let api = Api::new(Paths::unrestricted());
        let err = api.ops(&OpsArgs { name: Some("nope".into()) }).unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }
}
