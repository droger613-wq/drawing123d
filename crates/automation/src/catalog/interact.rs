//! 互動（節點、軌道、程式、鏡頭）操作的說明，由 `catalog::OPS` 引用。

use super::{OpDoc, p};

pub(super) const PROPS_SET: OpDoc = OpDoc {
    name: "set_props",
    summary: "在物件上填自訂屬性（名稱＝值），匯出的 Bevy 專案讀得到，例如重量、分數、能不能拿。會取代這個物件原來的全部屬性；空的清單＝清除。群組裡的物件也可以，草圖不行。用 info 的 props 查。",
    params: &[
        p("id", "string", true, "物件"),
        p("props", "object[]", false, "[{name, value}]，最多 32 個；name 最多 40 字、不能重複，value 是文字、數字或 true／false，存成文字，最多 200 字").default("[]"),
    ],
    example: r#"{"op":"set_props","id":"$底座","props":[{"name":"重量","value":12.5},{"name":"可拾取","value":true}]}"#,
};

pub(super) const NODE_SET: OpDoc = OpDoc {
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
};

pub(super) const TRACK_SET: OpDoc = OpDoc {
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
};

pub(super) const NODE_DELETE: OpDoc = OpDoc {
    name: "interact_node_delete",
    summary: "刪除互動節點，物件不動。",
    params: &[p("id", "string", true, "節點 id（info 的 interact_nodes）")],
    example: r#"{"op":"interact_node_delete","id":"node_1"}"#,
};

pub(super) const LOGIC_SET: OpDoc = OpDoc {
    name: "interact_logic_set",
    summary: "取代整份互動程式（Blockly 積木的 JSON）。積木有問題也會寫入，用 info 的 interact_logic 查 issues。在桌面、網頁版試玩，或匯出的 HTML、Bevy 專案裡執行。",
    params: &[
        p("workspace", "object|string", true, "Blockly 工作區；積木接得長時改傳 JSON 文字，也收 Blockly 舊的 XML 文字。欄位 OBJ 填物件 id（組裝零件為 組裝id/零件id）、NODE 填節點 id、CLIP 填段落 id、ZONE 填觸發區 id、ENTRY 填 場景id 或 場景id/入口id；{} 清空"),
    ],
    example: r##"{"op":"interact_logic_set","workspace":{"blocks":{"languageVersion":0,"blocks":[{"type":"d123_on_click","id":"a","fields":{"OBJ":"s_1","AGAIN":"ignore"},"next":{"block":{"type":"d123_set_color","id":"b","fields":{"OBJ":"s_1","COLOR":"#f5c518"}}}}]}}}"##,
};

pub(super) const CAMERA_SET: OpDoc = OpDoc {
    name: "interact_camera_set",
    summary: "取代整份鏡頭設定：存下的視角、開場鏡頭、玩家能不能轉動或縮放。在桌面、網頁版試看，並用於匯出的 HTML 與 Bevy 專案。全部省略就是清空。",
    params: &[
        p("shots", "object[]", false, "鏡頭清單，每個有 name、pos 與 target（世界座標 mm），可加 fov（畫面正中央正方形的視角，5～120 度，預設 35）、flat（true＝2D 正交投影，遠近一樣大）、roll（左右傾斜的度數，正的往右歪）、path（錄下的移動：{frames:[[秒, 鏡頭x,y,z, 看著x,y,z, 傾斜],…]}，從 0 秒開始，中間直線內插；省略時位置沒改的鏡頭沿用原來錄的）與 id").default("[]"),
        p("start", "string", false, "開場鏡頭的名稱或 id；省略＝打開時看全部物件"),
        p("lock_turn", "bool", false, "true＝玩家不能轉動視角").default("false"),
        p("lock_zoom", "bool", false, "true＝玩家不能縮放與平移").default("false"),
    ],
    example: r#"{"op":"interact_camera_set","shots":[{"name":"門口","pos":[0,-300,80],"target":[0,0,20]}],"start":"門口","lock_turn":true}"#,
};

pub(super) const PLACES_SET: OpDoc = OpDoc {
    name: "interact_places_set",
    summary: "取代目前場景的入口與觸發區。入口是從別的場景走過來時物件出現的地方；觸發區是物件走進或離開時會觸發積木的方塊範圍。同名的沿用原來的 id。在桌面、網頁版試玩時會真的換場景。全部省略就是清空。",
    params: &[
        p("entries", "object[]", false, "入口清單，每個有 name、at（物件底面中央放的位置，世界座標 mm），可加 turn（繞 Z 轉的度數，從模型裡的方向起算）、object（從這裡出現的物件，格式 {\"id\":…}；省略＝只換場景）與 id").default("[]"),
        p("zones", "object[]", false, "觸發區清單，每個有 name、at（底面中央）、size（寬、深、高 mm），可加 turn 與 id").default("[]"),
        p("own_vars", "string[]", false, "每次進這個場景都從 0 開始的變數（名稱或 id）；其他變數會帶到下一個場景的同名變數").default("[]"),
    ],
    example: r#"{"op":"interact_places_set","zones":[{"name":"門","at":[100,0,0],"size":[40,40,80]}]}"#,
};

pub(super) const ROUTE_ADD: OpDoc = OpDoc {
    name: "interact_route_add",
    summary: "加上換場景的積木：物件走進觸發區，或被點一下，就去另一個場景。同一個事件已經有換場景積木時改它的目的地。用 info 的 routes 查所有的路，scenes 的 reachable 查從開場走不走得到。",
    params: &[
        p("object", "object", true, "走進觸發區或被點的物件：{\"id\":…} 或 {\"assembly_id\":…,\"instance_id\":…}"),
        p("zone", "string", false, "目前場景的觸發區名稱或 id；省略＝點物件就換"),
        p("scene_id", "string", true, "要去的場景 id 或名稱"),
        p("entry", "string", false, "那個場景的入口名稱或 id；省略＝照場景原來的樣子開始"),
    ],
    example: r#"{"op":"interact_route_add","object":{"id":"s_1"},"zone":"門","scene_id":"森林","entry":"南邊"}"#,
};

pub(super) const GUIDE_SET: OpDoc = OpDoc {
    name: "guide_set",
    summary: "取代整份解說步驟：一步一步介紹模型，每一步選場景、鏡頭、動畫與要標示的零件，再寫說明。步驟屬於整個檔案，可以跨場景。用 info 的 guide 查每一步的秒數與找不到的東西。全部省略就是清空。",
    params: &[
        p("steps", "object[]", false, "步驟清單，依播放順序。每個可有 scene（場景 id 或名稱，省略＝目前的場景）、view（從哪裡看：{pos, target, fov, flat, roll, path}，格式同 interact_camera_set 的鏡頭；path 省略時位置沒改的步驟沿用原來錄的）或 shot（改用那個場景存好的鏡頭名稱或 id）、clip（那個場景的動畫段落 id）、mark（要標示的物件 {\"id\":…}）、acts（人物要做的事，最多 8 個人物，照 go、take 或 put_back、reach、motion 的順序做：[{figure（人物 id）, go（走到那個場景的入口 id 或名稱）, take（拿起的物件 {\"id\":…}，之後的步驟一直拿著）, grip（握法 {along: 0～1 握在長邊的哪裡，預設 0.15, turn: [繞長邊, 繞手臂, 繞手掌兩側] 度}）, put_back（true＝放回原來的位置）, reach（伸手碰的物件 {\"id\":…}；clip 等手碰到才開始，手跟著它動）, motion（動作 id 或名稱）, left（true＝用左手）}]）、text（說明，最多 160 字）、text_en（英文說明；兩種都有時，看的人可以切換）、next（怎麼到下一步：\"button\" 按下一步（預設）、\"auto\" 停夠了自動換、\"mark\" 點標示的零件、\"end\" 結束，或 {\"choice\":[{text, text_en, to}]} 最多 6 個選項，每個最多 40 字，to 是第幾步（從 1 起算）或步驟 id，省略＝結束解說）、voice 與 voice_en（中文、英文旁白的聲音檔路徑，最長 120 秒；省略＝沿用原來的，空字串＝不要）、secs（停留秒數 0.5～600，省略＝照說明、旁白、動畫與鏡頭移動自動算）與 id（沿用原來的步驟）").default("[]"),
        p("music", "object", false, "從頭到尾重複的配樂：{sound, volume}。sound 是內建音樂 happy、calm、tense 或聲音檔路徑（最長 300 秒），空字串＝不要；volume 是 0～100，預設 30。省略＝沿用原來的"),
    ],
    example: r#"{"op":"guide_set","steps":[{"shot":"門口","text":"這是客廳"},{"scene":"廚房","mark":{"id":"s_1"},"text":"流理台在窗邊"}]}"#,
};

pub(super) const FIGURE_BUILD: OpDoc = OpDoc {
    name: "figure_build",
    summary: "幫物件裝上人形骨架（15 根骨頭），變成人物；ids 是一個群組，或要收成一個人物的幾個最上層物件。人物要站直、面朝 -Y（左手在 +X）。關節照外形自動擺，再套上 joints；網格自動算每個頂點跟著哪些骨頭，CAD 實體整個跟著最近的骨頭。對裝好的人物再做一次就是調整，動作留著；目前的關節用 info 的 figures 的 joints 查。",
    params: &[
        p("ids", "string[]", true, "最上層物件的 id"),
        p("name", "string", false, "新人物的名稱；ids 是群組時不改名").default("\"人物\""),
        p("joints", "object", false, "關節名稱對應 [x,y,z]（mm；群組座標，還不是群組時是世界座標）。名稱：hips、chest、head、left_upper_arm、left_forearm、left_hand、left_thigh、left_shin、left_foot（各骨頭的起點，另一邊換成 right_）、head_top、left_fingers、left_toes（末端，另一邊換成 right_）").default("{}"),
        p("parts", "object", false, "實體 id 對應骨頭名稱，整個跟著那根骨頭，例如 {\"s_3\":\"left_hand\"}；沒寫的自動判斷").default("{}"),
    ],
    example: r#"{"op":"figure_build","ids":["s_1","s_2"],"name":"工人","joints":{"head":[0,0,1500]},"parts":{"s_2":"head"}}"#,
};

pub(super) const FIGURE_MOTION_ADD: OpDoc = OpDoc {
    name: "figure_motion_add",
    summary: "替 figure_build 裝的人形骨架加一段動作：用內建的，或自己寫幾個時間點的姿勢，中間自動補。preset 和 keys 要剛好給一個。編號用 info 的 figures 的 motions 查，要刪掉或改名用 figure_motions_set。",
    params: &[
        p("id", "string", true, "人物的 id（info 的 figures）"),
        p("name", "string", false, "動作名稱；省略＝內建動作的名稱"),
        p("preset", "string", false, "stand、walk、run、wave、nod、reach（往前伸手）、pick_up（蹲下拿）或 sit"),
        p("keys", "object[]", false, "姿勢清單，時間由小到大，動作長度到最後一個。每個有 secs（秒）、turns（骨頭名稱對應 [rx,ry,rz] 度數，從立正、手臂垂下算起，跟著上一層；沒寫的是立正。手臂或大腿往前是 rx 負值、小腿往後彎是 rx 正值、手肘往前彎是 rx 負值；左手往外抬是 ry 負值、右手是正值）與 still（true＝蹲或坐時腳留在原地）。身體高低會自動讓腳踩在地上"),
    ],
    example: r#"{"op":"figure_motion_add","id":"g_1","name":"舉手","keys":[{"secs":0},{"secs":0.6,"turns":{"right_upper_arm":[0,160,0]}}]}"#,
};

pub(super) const FIGURE_MOTIONS_SET: OpDoc = OpDoc {
    name: "figure_motions_set",
    summary: "整理人物的動作：只留下列出的動作，依這個順序，可以順便改名。人物是匯入含骨架或動作的 GLB 得到的，骨架與動作用 info 的 figures 查。同一個檔案匯入兩次的人物共用動作，會一起改。",
    params: &[
        p("id", "string", true, "人物的 id（info 的 figures）"),
        p("motions", "object[]", true, "要留下的動作，每個有 id 與可省略的 name（新名稱）；空清單＝全部刪掉"),
    ],
    example: r#"{"op":"figure_motions_set","id":"g_1","motions":[{"id":"mo_3","name":"走路"}]}"#,
};

pub(super) const POSE_APPLY: OpDoc = OpDoc {
    name: "interact_pose_apply",
    summary: "把物件移到節點自由度的指定值並寫回模型；接在它身上的物件一起動。",
    params: &[
        p("id", "string", true, "節點 id（info 的 interact_nodes）"),
        p("values", "object", true, "鍵 tx、ty、tz（mm）與 rx、ry、rz（度）的目標值；超出範圍或固定的自由度會報錯"),
    ],
    example: r#"{"op":"interact_pose_apply","id":"node_1","values":{"rz":45}}"#,
};
