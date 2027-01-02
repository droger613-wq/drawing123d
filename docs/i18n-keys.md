# 多語系 key 命名規則（T1.2）

翻譯檔：`assets/locales/zh-TW.toml`（預設）、`assets/locales/en.toml`（後備）。格式為 TOML，巢狀表會攤平成 `a.b.c`。

## 結構

| 前綴 | 用途 | 範例 |
|---|---|---|
| `menu.<選單>.<項目>` | 選單項目文字 | `menu.file.save_as` |
| `tool.<工具>.label` / `.tip` | 工具列按鈕的文字與提示 | `tool.snap.label`、`tool.snap.tip` |
| `panel.<面板>.<欄位>` | 面板欄位與標籤 | `panel.snap.grid` |
| `msg.<模組>.<事件>` | 狀態列與訊息浮窗（範例，尚未建立） | `msg.file.saved` |
| `err.<模組>.<原因>` | 錯誤訊息（範例，尚未建立） | `err.selection.none` |
| `help.<段落>` | F1 說明（範例，尚未建立） | `help.navigation` |
| `dialog.<名稱>.<欄位>` | 對話框文字 | `dialog.confirm.ok` |

## 規則

1. **key 只用小寫英文、數字與底線**，以 `.` 分層；不用中文、不用空白。
2. **key 描述用途，不描述文字內容**：寫 `menu.file.save_as`，不寫 `menu.file.另存新檔`。改字不改 key。
3. **佔位符用 `{name}`**，名稱小寫英文，例如 `"共 {count} 個物件"`。zh-TW 與 en 的佔位符名稱必須一致（測試會檢查）。
4. **zh-TW 與 en 的 key 集合必須完全一致**（測試 `crates/i18n/tests/keys.rs` 守門）。新增 key 時兩個檔案一起加。
5. 同一段文字在多處使用時，**共用一個 key**，不要複製成多個。
6. 參考：`docs/reference/06-locales-zh-TW-sample.yml` 的結構，已改寫為 TOML。

## 載入

- 內建：`crates/i18n` 以 `include_str!` 直接內嵌 `assets/locales/zh-TW.toml` 與 `en.toml`（T1.3 起；`crates/i18n/src/builtin/` 已刪除）。
- 工具列分類用 `tool.cat.<分類>.label` / `.tip`；基本形體與基本平面名稱用 `tool.prim_<名稱>.label`、`tool.face_<名稱>.label`（T1.4 起）。
- 外部覆蓋：執行檔旁 `locales/` 內同名 `*.toml` 會合併覆蓋，新檔名即新語系（見 T1.1）。
- 出入口：工具 `tool.interact_places`、面板 `panel.interact_places.*`、場景連線圖 `panel.scene_map.*`；核心工作階段的訊息是 `msg.core_session.places_*`、`err.core_session.{places_*,entry_*,route_*,visiting}`。
- 解說步驟：工具 `tool.interact_guide`、面板 `panel.guide.*`（表格欄名 `panel.guide.col.*`；人物 `panel.guide.{act_*,grip*}`；怎麼往下走 `panel.guide.next_*`、選項 `panel.guide.choice*`；旁白與配樂 `panel.guide.{voice*,music*,sound*,volume_*}`，內建音樂的名稱用 `panel.blocks.opt.music_*`；觀看模式的按鈕也在這裡，用 `t_in` 照看的人選的語言顯示）、匯出選項 `dialog.anim_export.guide*`、匯出影片的對話框與進度 `dialog.film.*`、訊息 `msg.film.*`／`err.film.*`；核心工作階段的訊息是 `msg.core_session.guide_*`、`err.core_session.guide_*`；錄音、讀聲音檔與播放的錯誤是 `err.guide.*`。
- 人物：工具 `tool.interact_figures`、面板 `panel.figure.*`，裝骨架 `panel.figure_rig.*`、做動作 `panel.figure_motion.*`；核心工作階段的訊息是 `msg.core_session.figure_*`、`err.core_session.figure_*`。
- 匯出全部場景：匯出對話框的 `dialog.anim_export.scenes*` 與 `every_clip`、只匯出目前場景的提醒 `dialog.export_format.scene_only`、沒放進去的場景 `msg.export.scene_empty`／`name_sep`。
- 互動節點：工具列分類 `tool.cat.interact`、工具 `tool.interact_nodes`／`tool.interact_track`、面板 `panel.interact.*`（`move_*`、`turn_*` 是六個自由度，`hinge`／`slider`／`planar` 是常用組合）、沿路徑或面移動 `panel.interact.track*`／`along`／`follow*`、匯出按鈕 `panel.interact.export*`、匯出對話框的內容選項 `dialog.anim_export.interact*`／`only_selected`、說明 `help.interact.*`、訊息 `msg.interact.*`、不能使用的原因 `err.interact.*`；核心工作階段的訊息是 `msg.core_session.interact_*`、`err.core_session.interact_*`（由 `core_msg.rs` 對照中文原文翻譯）。
- 互動積木：工具 `tool.interact_blocks`、編輯器 `panel.blocks.*`、試玩 `panel.blocks.play*`／`stop*`、匯出 `panel.blocks.export*`、匯出對話框的選項 `dialog.anim_export.logic*`、訊息 `msg.blocks.*`、執行錯誤 `err.blocks.*`。`panel.blocks.msg.<積木>` 是積木上的句子，`<積木>` 是積木種類的小寫；裡面的 `{OBJ}` 這類大寫名稱是欄位或輸入的位置，中英文順序可以不同，但不能增減。`help` 是說明、`name` 是問題清單用的短名、`opt` 是選單選項、`issue` 是問題說明。核心訊息是 `msg.core_session.logic_*`、`err.core_session.logic_*`。
- 動畫（0.32.0）：工具列 `tool.animation`、停駐分頁 `panel.dock.tab_anim`、動畫分頁 `panel.anim.*`、錄製提示 `msg.anim.*`、錄製限制與編輯失敗 `err.anim.*`（`err.anim.edit_failed` 用在非中文介面，中文直接顯示指令的錯誤訊息）；M1b 的段落管理、時間軸、動作編輯器與爆炸轉動畫都在 `panel.anim.*`（`f_*` 是編輯器欄位名稱、`explode_*` 是爆炸轉動畫區、M1c 沿路徑移動是 `path_*`，M2 匯出按鈕是 `export_html*`、`export_glb*`）；核心工作階段的動畫訊息是 `msg.core_session.anim_*`、`err.core_session.anim_*`（由 `core_msg.rs` 對照中文原文翻譯）。M2 動畫匯出對話框是 `dialog.anim_export.*`，格式選項 `dialog.export_format.html`、檔案類型 `dialog.filter.html`，進度與剪切提醒 `msg.export.html_running`、`msg.export.anim_glb_running`、`msg.export.anim_shear`，完成訊息 `msg.core_engine.exported_glb`、`msg.core_engine.exported_html`，找不到段落 `err.export.clip_missing`。 M3 PNG 連續圖：動畫分頁按鈕 `panel.anim.export_frames*`、設定與進度視窗 `dialog.frames.*`、錯誤 `err.frames.*`、完成與取消訊息 `msg.frames.*`（`*_web` 是網頁版 ZIP 下載用的版本）。
- 標記與鎖定：`panel.tags.*`；核心訊息 `msg.core_session.{tag_*,locked,unlocked}`、`err.core_session.{tag_*,is_locked}`。
- 樓層：`panel.storeys.*`；核心訊息 `msg.core_session.storey_*`、`err.core_session.storey_*`。
- 存檔的剖面：剖面顯示視窗內的清單用 `analysis.section_saved*`、`analysis.section_save`、`analysis.section_apply`／`section_applied`、`analysis.section_update*`、`analysis.section_delete`；核心訊息 `msg.core_session.section_*`、`err.core_session.section_*`。
- 圖紙：編輯畫面 `sheet.*`、工具 `tool.sheet`；核心訊息 `msg.core_session.sheet_*`、`err.core_session.sheet_*`（收在 `build_msg.rs`）。
- 點進群組編輯：`panel.group_edit.*`、`tool.ctx_open_group.*`、`err.group.busy`；核心訊息 `msg.core_session.{group_opened,group_closed}`、`err.core_session.group_*`。
- 自訂屬性：屬性面板 `panel.inspector.prop*`；核心工作階段的訊息是 `msg.core_session.props_updated`、`err.core_session.props_*`。
- 畫圖手感：推斷線 `panel.sketch.infer.*`、方向鎖定 `panel.sketch.lock.*`、鎖不到的訊息 `err.sketch.lock_*`；輔助線與量角器是 `tool.construct`、`tool.construct_angle`，面板文字在 `panel.measure.construct_*`／`hint_construct_*`；移動時複製是 `panel.copy.*`、`err.copy_series.*`。
- 面上畫線分割：說明 `help.sketch.body_arch`、對不上面 `err.sketch.face_lost`、區塊上色 `err.paint.region_color_only`；核心工作階段的訊息是 `msg.core_session.{face_divided,region_filled}`、`err.core_session.not_on_face`。
- 單面上色：材質面板 `panel.paint.{target,whole,one_face,drag,move,turn,angle,scale,reset}`、不能單面上色 `err.paint.face_solid_only`；核心訊息 `msg.core_session.face_painted`、`err.core_session.face_paint_solid`。
- 擠出草圖的線：`panel.kind.line_extrude`、`panel.feature.connected`、`msg.sketch.lines_selected`；核心訊息 `msg.core_session.lines_extruded`、`err.core_session.extrude_lines_missing`。
- 繞轉角掃掠：`err.nurbs_core.{path_branch,profile_branch,path_kind,path_touch,path_tangent,path_sharp,path_tight,profile_coplanar,profile_parallel,profile_square,profile_square_closed,profile_square_arc}`。
- 建築元件：工具分類 `tool.cat.build`、`tool.{wall,slab,door,window,stairs,roof}`，屬性面板 `panel.build.*`，物件名稱 `panel.node.{wall,slab,door,window,stairs,roof}`，放門窗的提示 `panel.hint.armed_{opening,stairs,roof}`、`err.build.*`；核心訊息收在 `build_msg.rs`（`msg.core_session.{build_*,opening_*,walls_built,slabs_built}`、`err.core_session.{build_*,wall_*,opening_*,slab_area,not_opening,stairs_*,roof_*}`）。
- 數量表：物件樹分頁 `panel.schedule.*`（`tab_*`、`by_storey*`、`all_tags`、`untagged`、`tag_empty`、`export_*`、`summary_*`、`metric_*`、`kind_*`、`col_*`），匯出訊息 `msg.schedule.exported`、`err.schedule.export_failed`。
- 內建元件庫：工具 `tool.components.*`、面板 `panel.comp.*`（分類 `cat_*`、品項名稱 `item.<id>`）、放置提示 `panel.hint.armed_component`；核心訊息 `msg.core_session.component_added`、`err.core_session.{component_missing,component_opening_wall}`。
