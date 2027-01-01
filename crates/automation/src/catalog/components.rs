//! 內建元件庫的操作說明。

use super::{OpDoc, p};

const COMPONENT_IDS: &[&str] = &[
    "door_single",
    "door_double",
    "door_entry",
    "window_std",
    "window_small",
    "window_floor",
    "window_high",
    "sofa_3",
    "armchair",
    "coffee_table",
    "tv_cabinet",
    "dining_table",
    "dining_chair",
    "desk",
    "bed_double",
    "bed_single",
    "wardrobe",
    "nightstand",
    "kitchen_counter",
    "fridge",
    "stove",
    "toilet",
    "vanity_sink",
    "bathtub",
];

pub const ADD_COMPONENT: OpDoc = OpDoc {
    name: "add_component",
    summary: "放置內建元件庫的門窗或家具。門窗給 wall 會自動開洞；家具給 pos 與 turn。",
    params: &[
        p("component", "string", true, "內建元件 id").values(COMPONENT_IDS),
        p("wall", "string", false, "門窗元件必填：掛載的牆 id 或 $別名"),
        p("segment", "integer", false, "門窗放在第幾段牆，從 0 算，預設 0"),
        p("along", "number", false, "門窗中心離這段牆起點幾 mm，預設放中間"),
        p("sill", "number", false, "門窗離地高度 mm，省略時用該元件預設值"),
        p("flip", "bool", false, "門把換到另一邊"),
        p("turn", "number", false, "家具繞 Z 軸旋轉角度（度），門窗設 180 時裡外對調").default("0"),
        p("pos", "[f64;3]", false, "家具擺放位置（mm），底面 z=0，預設原點").default("[0,0,0]"),
        p("name", "string", false, "家具自訂名稱（省略時用預設名稱並自動編號）"),
    ],
    example: r#"{"op":"add_component","component":"sofa_3","pos":[2000,1500,0],"turn":90}"#,
};
