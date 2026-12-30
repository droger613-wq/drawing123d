//! 動畫段落與動作操作的說明，由 `catalog::OPS` 引用。

use super::{OpDoc, p};

pub(super) const CLIP_ADD: OpDoc = OpDoc {
    name: "anim_clip_add",
    summary: "建立空的動畫段落（0.32.0）。段落不改模型位置；新段落 id 出現在 created，可用 as 綁定，之後用 anim_action_add 加動作。段落與動作清單用 query --anim 查。",
    params: &[
        p("name", "string", true, "段落名稱（不可空白）"),
        p("loop_mode", "string", false, "once（播一次，預設）、loop（循環）、ping_pong（往返）").default("\"once\"").values(&["once", "loop", "ping_pong"]),
        p("export_repeats", "u32", false, "匯出循環／往返的重複次數（須大於 0），預設 1").default("1"),
    ],
    example: r#"{"op":"anim_clip_add","name":"開門","as":"段"}"#,
};

pub(super) const ACTION_ADD: OpDoc = OpDoc {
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
};

pub(super) const ACTION_EDIT: OpDoc = OpDoc {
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
};

pub(super) const ACTION_DELETE: OpDoc = OpDoc {
    name: "anim_action_delete",
    summary: "刪除段落內的動作（同一層連續幾筆）。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("action_ids", "[string]", true, "要刪除的動作 id（同一層連續）"),
    ],
    example: r#"{"op":"anim_action_delete","clip_id":"$段","action_ids":["act_1"]}"#,
};

pub(super) const ACTION_MOVE: OpDoc = OpDoc {
    name: "anim_action_move",
    summary: "把一筆動作移到同一層的 index 位置（0 起算）。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("action_id", "string", true, "動作 id"),
        p("index", "usize", true, "新位置（同一層，0 起算）"),
    ],
    example: r#"{"op":"anim_action_move","clip_id":"$段","action_id":"act_2","index":0}"#,
};

pub(super) const ACTION_REVERSE: OpDoc = OpDoc {
    name: "anim_action_reverse",
    summary: "反向動作：一筆翻轉 reversed；同層連續多筆整串倒過來播。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("action_ids", "[string]", true, "動作 id（同一層連續）"),
    ],
    example: r#"{"op":"anim_action_reverse","clip_id":"$段","action_ids":["act_1"]}"#,
};

pub(super) const ACTION_COPY: OpDoc = OpDoc {
    name: "anim_action_copy",
    summary: "複製動作貼到段落最後，可換到別的段落（to_clip_id）與別的目標（targets）。",
    params: &[
        p("clip_id", "string", true, "來源動畫段落"),
        p("action_ids", "[string]", true, "要複製的動作 id（同一層連續）"),
        p("to_clip_id", "string", false, "貼到哪個段落；省略＝同一段落"),
        p("targets", "[object]", false, "換成這些目標：{id} 或 {assembly_id, instance_id}；省略＝原目標"),
    ],
    example: r#"{"op":"anim_action_copy","clip_id":"$段","action_ids":["act_1"],"targets":[{"id":"$右門"}]}"#,
};

pub(super) const GROUP: OpDoc = OpDoc {
    name: "anim_group",
    summary: "把同層連續幾筆動作合併成一筆合併動作，一起移動／編輯。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("action_ids", "[string]", true, "要合併的動作 id（同一層連續）"),
        p("name", "string", false, "合併動作名稱"),
    ],
    example: r#"{"op":"anim_group","clip_id":"$段","action_ids":["act_1","act_2"],"name":"開櫃","as":"組"}"#,
};

pub(super) const UNGROUP: OpDoc = OpDoc {
    name: "anim_ungroup",
    summary: "解散一筆合併動作，子動作回到原層。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("action_id", "string", true, "合併動作 id"),
    ],
    example: r#"{"op":"anim_ungroup","clip_id":"$段","action_id":"act_3"}"#,
};

pub(super) const CLIP_RENAME: OpDoc = OpDoc {
    name: "anim_clip_rename",
    summary: "改動畫段落名稱。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("name", "string", true, "新名稱"),
    ],
    example: r#"{"op":"anim_clip_rename","clip_id":"$段","name":"開櫃"}"#,
};

pub(super) const CLIP_COPY: OpDoc = OpDoc {
    name: "anim_clip_copy",
    summary: "複製整個段落（動作 id 重新產生）；新段落 id 出現在 created，可用 as 綁定。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("name", "string", false, "複本名稱；省略＝原名加註記"),
    ],
    example: r#"{"op":"anim_clip_copy","clip_id":"$段","as":"副"}"#,
};

pub(super) const CLIP_DELETE: OpDoc = OpDoc {
    name: "anim_clip_delete",
    summary: "刪除整個動畫段落。",
    params: &[p("clip_id", "string", true, "動畫段落")],
    example: r#"{"op":"anim_clip_delete","clip_id":"$段"}"#,
};

pub(super) const CLIP_REORDER: OpDoc = OpDoc {
    name: "anim_clip_reorder",
    summary: "把段落移到段落清單的 index 位置（0 起算）。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("index", "usize", true, "新位置（0 起算）"),
    ],
    example: r#"{"op":"anim_clip_reorder","clip_id":"$段","index":0}"#,
};

pub(super) const CLIP_REVERSE: OpDoc = OpDoc {
    name: "anim_clip_reverse",
    summary: "建立反向段落（開門→關門）：原段落不變，新段落在鏡像時間倒著播；新段落 id 出現在 created，可用 as 綁定。",
    params: &[
        p("clip_id", "string", true, "原動畫段落"),
        p("name", "string", false, "反向段落名稱"),
    ],
    example: r#"{"op":"anim_clip_reverse","clip_id":"$段","name":"關門","as":"關"}"#,
};

pub(super) const CLIP_PLAY: OpDoc = OpDoc {
    name: "anim_clip_play",
    summary: "改段落播放設定：循環方式與匯出重複次數；沒給的欄位不變。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("loop_mode", "string", false, "once、loop、ping_pong").values(&["once", "loop", "ping_pong"]),
        p("export_repeats", "u32", false, "匯出重複次數（須大於 0）"),
    ],
    example: r#"{"op":"anim_clip_play","clip_id":"$段","loop_mode":"ping_pong","export_repeats":3}"#,
};

pub(super) const CLIP_UPDATE_START: OpDoc = OpDoc {
    name: "anim_clip_update_start",
    summary: "把段落起始姿態更新為目前模型位置（模型搬過之後讓動畫從新位置開始）。",
    params: &[p("clip_id", "string", true, "動畫段落")],
    example: r#"{"op":"anim_clip_update_start","clip_id":"$段"}"#,
};

pub(super) const FROM_EXPLODE: OpDoc = OpDoc {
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
};

pub(super) const PATH_ADD: OpDoc = OpDoc {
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
};

pub(super) const APPLY_ANIM_POSE: OpDoc = OpDoc {
    name: "apply_anim_pose",
    summary: "把段落在 t 秒的姿態寫回模型位置（段落本身不改模型，這個操作才改）。t 超出段落長度會夾到起訖。",
    params: &[
        p("clip_id", "string", true, "動畫段落"),
        p("t", "f64", true, "時間（秒）"),
    ],
    example: r#"{"op":"apply_anim_pose","clip_id":"$段","t":1.5}"#,
};
