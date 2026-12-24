# Drawing123D

[繁體中文](README.md) | [English](README.en.md)

Drawing123D 是一套桌面 3D CAD 程式，用 Rust 寫成：介面用 egui／eframe，3D 渲染用 wgpu，實體幾何由 Open CASCADE Technology（OCCT 8.0.1）處理，網格布林運算用 manifold-rust。

**狀態**：開發中（版本 0.40.8）。啟動時自動檢查新版並詢問是否自動更新（桌面版下載替換重啟、網頁版提示重新載入；工具列「檢查更新」可手動檢查，CLI `update --check` 只報告）。提供 Windows、macOS（Apple Silicon / Intel）、Linux（x86_64）預編譯版（見 [Releases](https://github.com/droger613-wq/drawing123d/releases)），以及免安裝的瀏覽器 WebAssembly 版本。

## 線上試用（WebAssembly）

可直接於瀏覽器開啟（優先使用 WebGPU，舊設備自動降級為 WebGL2）：

👉 **https://droger613-wq.github.io/drawing123d/**

![Drawing123D WebAssembly 畫面展示](assets/wasm-preview.png)

## 功能

- 基本形體：方塊、圓柱、球、圓錐、圓環等
- 草圖與拉伸、旋轉、薄殼、圓角、倒角、推拉面
- 2D 草圖約束：重合、水平／垂直、平行／垂直、相切、相等、點在線上、尺寸（距離／角度／半徑），可單一停用
- STEP 組裝匯入與零件庫：實例重用、爆炸圖；一般實體可「變零件」納入零件庫並編輯幾何（編輯場景也可打共用孔／螺紋孔，存回同步全部零件）
- 挖孔：共用孔（擷取既有孔的草圖外型、點面挖、改草圖全部一起變）；命名螺紋孔（內建規格與實體螺紋共用同一份預設表：M3–M20 粗牙、Tr 梯形牙、UNC／UNF，另可客製；牙型與旋向與實體螺紋對齊，切真螺旋牙型：底孔為小徑、牙溝切到公稱徑，圈數上限自動依牙長算，參數不合或切削失敗退回底孔）
- 3D 文字：點面任意位置放置，桌面版全掃系統字型資料夾（Windows Fonts＋使用者字型、macOS／Linux 系統與使用者字型），也可載入自訂字型檔（TTF／OTF／TTC，含網頁版）
- 布林運算、矩形／環狀／路徑陣列、鏡射、對齊
- STL 網格匯入與網格轉實體
- 檔案選單「匯入…／匯出…」：格式在檔案對話框下拉選、依副檔名自動判斷（匯入 STL／STEP 一般或組裝／.123dx／SVG／DXF／GLB／SketchUp SKP；匯出 STL／STEP／3MF／GLB／離線動畫 HTML／目前視圖 2D SVG、DXF）
- 截圖解析度：點截圖先選寬高（預設目前顯示、常用預設），以所選解析度重新計算 3D 畫面存 PNG，超過顯示解析度也清晰
- GLB（glTF 2.0）匯出匯入：公尺、Y 朝上、每物件獨立帶名稱與 PBR 材質（顏色／金屬度／粗糙度／透明度／清漆），可直接載入 three.js；匯入的 PBR 材質、貼圖與 UV 完整保留為自訂材質（材質窗可套用到其他物件），再匯出無損往返
- SketchUp `.skp` 匯入：讀 SketchUp 3 到 2026 存的檔案（桌面版、網頁版、指令列 `import` 操作與 MCP 都可用），每個群組／元件擺放各成一個網格物件、名稱沿用 SketchUp，顏色、貼圖與 UV 保留為自訂材質；隱藏的群組／元件和隱藏標記上的不匯入，面只取正面，線條、文字、尺寸與剖面不匯入；群組／元件超過 2000 個時改依材質合併成少數物件，展開後超過 200 萬個面或檔案超過 300 MB 會拒絕。讀檔用 [OpenSKP](https://github.com/iamahsanmehmood/openskp)（MIT），它是依檔案格式逆向工程做出來的，與 Trimble／SketchUp 沒有關係，少數檔案可能讀不完整
- 匯出 3MF：情境列「匯出 3MF」把所選物件匯出成多物件＋名稱＋顏色的 3MF（mm 宣告），用切片軟體開啟列印（取代舊的 3D 列印入口）
- 情境列窄寬自動縮小＋換行：手機直式所有工具都看得到、點得到
- 材質與渲染（0.3.0）：狀態列「一般／渲染預覽／線框」一鍵切換；渲染預覽有 PBR 材質（金屬度／粗糙度／清漆）、程序環境光（工作室／戶外／室內）、陰影與地面接觸陰影、環境遮蔽（SSAO，可開關）、曝光調整；貼圖材質正式渲染——內建木紋／拉絲金屬／皮革／石材、可上傳自訂貼圖（PNG／JPEG）、GLB 匯入的貼圖與 UV 直接顯示，無 UV 的 CAD 面用 triplanar 三向投影；自訂材質可在材質窗調整金屬度／粗糙度／清漆／貼圖比例，改定義全部已套用物件一起變
- 個人材質庫與匯入材質（0.31）：材質窗「材質庫…」管理「我的材質」，所有檔案共用（桌面版存在這台電腦、網頁版存在瀏覽器）；「匯入材質…」收 JPG／PNG、PBR 貼圖組（多張圖或 zip）與 GLB，依檔名自動配好底色／法線／粗糙度／金屬度等用途，匯入前顯示解析度建議（超過 1024 建議縮小、偏低或非正方形會提醒），旁邊的預覽可切換球或方塊，改圖的用途或設成不使用時馬上看到效果，有選取物體時物體也跟著即時變（0.31.2）；材質窗「我的材質」點一下就套用，用到的材質跟著 `.d123` 存、在別處開啟自動帶出；整個材質庫可匯出 `.d123mat` 到別台電腦合併；指令列 `drawing123d-cli material` 有同樣功能
- 動畫錄製（0.32）：工具列「動畫」打開動畫分頁，按「開始錄製」後照平常方式平移、旋轉、縮放、對齊、面貼附或在屬性面板改值，每一步自動記成一筆動作（旋轉保留方向與超過 360° 的角度）；停止後模型回到錄製前的位置，整段一筆復原，錄製中的復原／重做只作用在剛錄的步驟；可接續錄製、播放預覽（一次／循環／往返、拖曳時間、歸位，不改模型）、「設為目前位置」把某一秒的姿態寫回模型；STEP 組裝可只移動其中一個零件；動畫分頁有段落清單（改名、複製、刪除、排序、產生反向段落；每段旁的秒數都可直接改（含物理烘焙段落），整段等比例變快或變慢；「接續播放下一段」預設開啟，段落播完自動依清單順序播下一段、跳過 0 秒空段落；匯出 HTML／GLB／MP4／連續圖有「全部段落接續匯出」勾選（預設跟接續播放一致），全部段落依清單順序合併成一段接續匯出、跳過 0 秒空段落（指令列 `export --sequence`、`frames --clip all --sequence`，MCP 同步））與時間軸（右欄點選跳到某一秒；視窗下方另有可收合寬版時間軸，依物件分軌，拖段落右緣改時長、拖段身改延遲、拖播放頭預覽，吸附 0.1 秒，一次拖曳一筆復原，物理烘焙段落拖長是拉伸取樣並有標示）；目標被刪除時標示失效並可重新指定；「爆炸圖轉動畫」在動畫分頁最下方，「加入段落」把爆炸加到目前段落最後（例如先撞到再爆炸，不改爆炸百分比）；點爆炸方向箭頭，根部出現紅 X／綠 Y／藍 Z 三軸環，拖環改方向；「更新動畫起始姿態」以模型目前位置為起點；「沿路徑移動」依序按「選取移動物件」「選取移動路徑」，在畫面上點草圖的線、弧或曲線組成路徑，可跨多張草圖、不同平面；路徑只要接近物件即可、不必碰到，段與段斷開自動以直線接上，填時長與速度後按「加入段落」（沒有段落時自動建立），改草圖後路徑跟著變；指令列 `anim_clip_add`／`anim_action_add`／`anim_path_add` 建立同樣的段落，`anim_action_edit`、`anim_group`、`anim_clip_reverse`、`anim_from_explode` 等指令可做同樣的編輯，`query --anim`、`query --clip <id> --t <秒>` 查排程與姿態
- 動畫輸出（0.32）：「匯出…」選 HTML，或在動畫分頁按「匯出 HTML…」，勾選要放的段落（單段或多段）、播放器語言與匯出樣式（一般模式格線＋邊線／渲染樣式，預設跟隨目前顯示模式），存成一個 HTML 檔：模型、動畫與 three.js 播放器都在檔案裡，斷網直接用瀏覽器開就能旋轉、播放、暫停、重播、拖曳時間軸與切換段落；匯出 GLB 時可勾段落輸出含 glTF 動畫的 GLB（保留父子階層、重複零件共用網格、公尺 Y 朝上），全部取消就是原本的靜態 GLB；指令列 `export --out a.html`、`export --out a.glb --clip all` 輸出同樣的檔案
- PNG 連續圖（0.32）：動畫分頁按「輸出連續圖…」，選段落、每秒格數（30、29.97 或 30000/1001）與尺寸，用目前的 3D 畫面（同樣的鏡頭、材質與光線，不含選取框、控制把手與提示）逐格輸出 `frame_0001.png` 起的 PNG 與 `frames.json`，可再用剪輯軟體或 ffmpeg 合成影片；第 i 格在 i/fps 秒、不含結尾（5 秒 30 fps 是 150 格）；桌面版存進以段落命名的資料夾，中斷後同設定再輸出會檢查已完成的圖並補做缺的，設定不同另開新資料夾、不動舊檔；網頁版打包成 ZIP 下載（很大時分成幾包），關掉分頁後不能接續；指令列 `frames` 不用 GPU 輸出同樣的檔名與紀錄
- 碰撞檢查（0.33）：動畫分頁「碰撞檢查」查這段動畫中零件何時碰到（首次接觸時間與角度，面板只留勾「碰到就停」與「開始碰撞檢查」（接觸容差／碰撞形狀／忽略配對用預設值，指令列仍可指定）、勾「碰到就停」會立刻檢查並停在首次接觸姿態、畫面標出接觸點，播放與匯出時該片段凍結在接觸姿態、後續片段照常繼續（整段不截斷），檢查中可看進度並取消；起始貼合（允許的配合面）與起始重疊分開報告），並複核目前姿態的干涉（重疊體積，布林交集確認；算不出來會明說無法判定，不會假裝沒事）；指令列 `collision --clip <段落>` 同樣的檢查，`--shape-mode mesh|hull|convex` 選碰撞形狀，`--strict` 有接觸／干涉／無法判定時結束碼非 0；時間軸點選片段可刪除或前移／後移調整順序
- 物理模擬（0.35）：動畫分頁「物理模擬」只做重力掉落與碰撞反彈——物件設成固定、動態或碰撞後動態（先停在原地，被碰到才轉動態），調模擬時長、重力、反彈係數、地面（預設開啟、高度 0＝底板格線面，物件不掉到地面以下）與反彈方向／反彈速度（被喚醒或撞地時沿方向以反彈速度彈出，預設 600 mm/s）；「加入段落」接目前段落末姿態起跑，前段移動中的固定物件延續推擠，所以前段撞到、後段物理反應接得起來；「模擬預覽」只在記憶體播放不存檔，「烘焙成動畫」存成取樣姿態段落，重播與匯出 HTML／PNG／GLB 不需要物理引擎。鉸鏈／滑軌這類互動用移動／旋轉錄製即可，面板不再提供關節與運動學（底層與指令列 `physics` 仍保留，舊檔相容）
- 互動節點：工具列「互動」→「節點」在實體、網格、2D 面、群組或組裝零件上放一個可移動、可旋轉的圓點（點圓孔、圓柱或平面自動對齊），X／Y／Z 的移動與旋轉各自設成固定、有範圍或無限制，常用的鉸鏈、滑軌、平面滑動一鍵設好；物件可以接在另一個物件上跟著動（下臂接上臂）；按「預覽拖拉」直接在畫面上拖著物件動、超出範圍會停住，不改模型，「回到原位」還原，「設為目前位置」寫進模型（一筆復原）；「匯出 HTML…」存成一個檔案，在電腦或手機的瀏覽器用滑鼠或手指就能拖動，不用網路，節點和動畫可以各自匯出、也可以放在同一個檔案；節點存在 .d123 裡，指令列與 MCP 用 `interact_node_set`、`interact_node_delete`、`interact_pose_apply`；這版存的檔案格式較新，舊版程式開啟時會提示版本較新
- 建築CAD模式（0.40）：語系選單下方切換「工業CAD模式」與「建築CAD模式」，重開程式仍記得；建築CAD模式有上方選單列、左側工具列、右側托盤、橡皮擦與顏料桶，單位預設 m
- 讀取舊版 `.123dx` 檔案
- 量測與尺寸標註
- 單位切換：狀態列按鈕切換 mm／cm／m／km／in／ft／mi（內部幾何永遠 mm、每文件記住單位、輸入可加後綴如 `2in`）；STL 匯入假設單位與匯出單位、SVG／DXF 匯出跟隨顯示單位、STEP 維持 mm 宣告
- 繁體中文、English 介面
- 指令列工具 `drawing123d-cli`

## 平台

| 平台 | 狀態 |
|---|---|
| WebAssembly（瀏覽器） | 已上線（[線上開啟](https://droger613-wq.github.io/drawing123d/)，支援 WebGPU／WebGL2 自動降級） |
| Windows 10／11（x86_64） | 可建置、可執行（需安裝 `vc_redist.x64.exe`） |
| macOS（Apple Silicon） | 已提供 `.dmg`（Release，第一次開啟要手動允許） |
| macOS（Intel x86_64） | 已提供 `.app.zip`（Release，第一次開啟要手動允許） |
| Linux（x86_64） | 已通過建置與測試，提供 `.tar.gz`（Release） |

> **系統需求（Windows）**：執行前請先安裝 Microsoft Visual C++ 可轉散發套件（[vc_redist.x64.exe，微軟官方下載](https://aka.ms/vs/17/release/vc_redist.x64.exe)），否則可能出現找不到 VCRUNTIME140_1.dll 的錯誤。

> **第一次開啟（macOS 14 以上）**：Mac 版沒有經過 Apple 公證，第一次開啟會被系統擋下。先點兩下開啟並關掉警告，再到「系統設定」→「隱私權與安全性」，捲到「安全性」按「強制打開」（嘗試開啟後約一小時內才會出現），輸入登入密碼即可，之後可以直接開啟。Apple 官方說明：https://support.apple.com/zh-tw/guide/mac-help/mh40616/mac

**下載**：[https://github.com/droger613-wq/drawing123d/releases](https://github.com/droger613-wq/drawing123d/releases)（各平台安裝檔）

## 從原始碼建置

需要 Rust 穩定版與 C++ 編譯器（Windows 用 Visual Studio 2022 的 C++ 工具，macOS 用 Xcode Command Line Tools）。

第一次建置時會自動下載預先編譯好的 OCCT。如果已經有 OCCT 8.0.1 目錄，可以設定環境變數 `OCCT_ROOT` 指向它。

```
cargo build --release --locked -p drawing123d
```

執行測試：

```
cargo test --workspace --locked
```

## 指令列

```
drawing123d-cli new sample.d123
drawing123d-cli run sample.d123 --ops ops.json --out result.d123
drawing123d-cli info result.d123
drawing123d-cli export result.d123 --out result.stl
drawing123d-cli export result.d123 --out result.stl --unit m   # STL/SVG/DXF 匯出單位（ops 數值永遠 mm）
drawing123d-cli snapshot result.d123 --out result.png --render  # 渲染預覽風格截圖（PBR＋環境背景、無邊線）
drawing123d-cli material check Brick_*.jpg                         # 匯入前先看貼圖用途與解析度建議（不寫入）
drawing123d-cli material check Brick.zip --preview p.png --shape cube  # 另存材質畫在方塊（或球）上的預覽圖
drawing123d-cli material import Brick.zip --name 紅磚                # 匯入到個人材質庫（與桌面版共用）；--size keep|512|1024|2048
drawing123d-cli material list                                       # 列出個人材質庫
drawing123d-cli material apply result.d123 --material 紅磚 --id s_2 --in-place  # 套用到物件，材質跟著專案存
drawing123d-cli material export --out mine.d123mat                  # 整庫匯出；另一台用 material merge mine.d123mat
drawing123d-cli query result.d123 --anim                             # 列出動畫段落與每筆動作的時間區間
drawing123d-cli query result.d123 --clip clip_15 --t 2.5             # 動畫在 2.5 秒時各物件的位置與角度
drawing123d-cli export result.d123 --out result.html                 # 離線動畫播放檔（全部段落；--lang en 英文介面，--include interact 只放可拖動的節點）
drawing123d-cli export result.d123 --out result.glb --clip all       # 含動畫的 GLB（--clip 可重複，填 id 或名稱）
drawing123d-cli frames result.d123 --clip clip_15 --out frames      # PNG 連續圖（預設 30 fps、1280x720；ffmpeg -framerate 30 -i frames/frame_%04d.png out.mp4）
```

`drawing123d-cli ops` 會列出全部操作，`drawing123d-cli --help` 有完整說明。

### AI 畫圖

Drawing123D 有三種 AI 畫圖方式：桌面版內建 AI 面板、MCP server、以及讓 AI 代理（例如 Muse、Codex）用指令列工具畫圖。把 repo 裡的 [`skills/drawing123d/`](skills/drawing123d/) 資料夾交給 AI：裡面有給 AI 讀的操作說明 `SKILL.md`（英文主文＋中文摘要），以及 `examples/` 範例 ops JSON（支架、盒體、法蘭、草圖擠出等）。AI 的工作流程是：

1. 先跑 `drawing123d-cli ops --detail`，一次讀完全部操作的參數、預設值、enum、範例與通用規則（加 `--json` 取得機器可讀輸出）。
2. 依需求寫一份 ops JSON（數值永遠是 mm、角度是度、Z 朝上）。
3. 先驗證、不存檔：`drawing123d-cli run sample.d123 --ops ops.json --dry-run`。回傳附執行後的物件摘要（info）；出錯時會指出是哪個操作、哪個欄位，AI 依此修正後重跑，直到 dry-run 通過。
4. 正式執行存成 `.d123`，再用 `info`／`query` 量測尺寸與體積、`snapshot` 截圖檢查外觀，必要時 `export` 成 STEP／STL。

產出的 `.d123` 是一般專案檔（零件庫、共用孔、約束都保留），可以在桌面版或 Web 版開啟，繼續手動編輯。

另外三項 0.28.0 新增：

- **內建 AI 面板（桌面版）**：工具列「AI 畫圖」開啟右側面板。支援 OpenAI 相容協定（自訂 base URL，可接 OpenAI、Gemini 相容端點、DeepSeek、Groq、OpenRouter、本機 Ollama／LM Studio 等）與 Anthropic 原生協定，無預設供應商，服務網址與模型由你填；API key 存入作業系統鑰匙圈（Windows 認證管理員／macOS 鑰匙圈／Linux Secret Service），不寫入專案檔，本機服務可留空。描述模型後，AI 產生的 ops 會先試跑並顯示預覽（摘要、幾何檢查、預覽圖與 token 用量），按「套用」才寫入，整批一次復原可退回；出錯自動回饋 AI 修正重試。網頁版第一期不支援面板（入口會顯示原因）。
- **MCP server**：`drawing123d-cli mcp [--root DIR]` 以 stdio 提供 MCP 工具（new／info／run／query／ops／export／snapshot／frames／lint），Claude Code、Claude Desktop 等 MCP 用戶端可直接連線畫圖；`--root` 是檔案沙箱（預設目前目錄），路徑逃逸會被拒絕。設定範例見 `skills/drawing123d/SKILL.md` 的 MCP 章節。
- **語意選擇器與幾何檢查（lint）**：圓角／倒角／薄殼／推拉面／邊微調可用 `top_face`、`vertical_edges`、`face_near` 等語意名稱選面選邊（`query --select` 可先驗證）；`drawing123d-cli lint <file>`（或面板檢查按鈕）報告薄壁（raycast 量測）、干涉（布林交集確認）、小圓角／小孔、非水密、重名等問題，只報告不阻擋，門檻可覆寫、`--strict` 時警告也回非零結束碼。

### 指令列工具在哪裡

指令列工具跟桌面程式一起發佈，名稱固定是 `drawing123d-cli`（不帶版號）：

| 平台 | 位置 |
|---|---|
| Windows | 解壓縮後與 `drawing123d-X.Y.Z.exe` 同一個資料夾的 `drawing123d-cli.exe` |
| Linux | 解壓縮後與 `drawing123d-X.Y.Z` 同一個資料夾的 `drawing123d-cli` |
| macOS | 藏在程式套件裡：`Drawing123D-X.Y.Z.app/Contents/MacOS/drawing123d-cli`（在 Finder 看不到，要用終端機） |

macOS 要直接打 `drawing123d-cli`，可以建一個捷徑（把 app 放進「應用程式」後執行一次；路徑裡的 `*` 會自動對到版號）：

```sh
sudo mkdir -p /usr/local/bin
sudo ln -sf /Applications/Drawing123D-*.app/Contents/MacOS/drawing123d-cli /usr/local/bin/drawing123d-cli
```

升級 app 後版號會變，捷徑要重建一次。如果系統因為檔案來自網路而不讓它執行，可以對 app 執行 `xattr -dr com.apple.quarantine /Applications/Drawing123D-*.app` 解除。

## 授權

- 本專案：[Apache License 2.0](LICENSE)
- Open CASCADE Technology：LGPL 2.1 加 OCCT 例外條款
- cadrum（OCCT 的 Rust 封裝，內含修改版）：MIT
- OpenSKP（SketchUp .skp 讀取）：MIT
- 思源黑體子集：SIL Open Font License 1.1
- 全部第三方套件：[packaging/THIRD_PARTY_NOTICES.md](packaging/THIRD_PARTY_NOTICES.md)

## 致謝

[Open CASCADE Technology](https://dev.opencascade.org/)、[cadrum](https://github.com/lzpel/cadrum)、[manifold-rust](https://github.com/larsbrubaker/manifold-rust)、[egui](https://github.com/emilk/egui)、[wgpu](https://github.com/gfx-rs/wgpu)、[curvo](https://github.com/mattatz/curvo)、[artcraft](https://github.com/storytold)。

## 協助者

本專案由 Droger 主導開發，Claude、Gemini 與 Muse 協助實作。

## 0.36.0 CPU 擬真算繪與 MP4 匯出

動畫可逐格以 CPU 路徑追蹤算繪（BVH、陰影、反射反彈、ACES）並匯出 MP4 影片：動畫面板「匯出 MP4（CPU 擬真）」按鈕（選段落、幀率、尺寸、取樣數，桌面背景算繪可取消），或 CLI `drawing123d-cli frames <file> --clip <段落> --out <資料夾> --format mp4 --engine cpu --spp 16`；`--format png --engine cpu` 則輸出擬真 PNG 連續圖。單張圖也可以 CPU 擬真渲染：截圖對話框按「單張圖 CPU 擬真渲染（PNG）」選尺寸與取樣數（桌面背景算繪），或 CLI `drawing123d-cli snapshot <file> --out <png> --engine cpu --spp 16`（MCP `snapshot` 同步 `engine`／`spp`）。擬真算繪自動選引擎：桌面與 CLI 有 GPU 就用 GPU（wgpu compute shader），沒有或失敗改用多執行緒 CPU；`--engine auto|gpu|cpu` 可手動指定（`gpu` 不可用時直接報錯，不改用 CPU；結果 JSON 的 `engine_used` 寫實際用哪個）。網頁版用 CPU。GPU 渲染預覽維持即時互動出圖。MP4 為 Motion JPEG 封裝（全關鍵格），VLC／ffmpeg 可播，檔案較 H.264 大。

## 0.37.0 分析三項

- **剖面查詢 section**：指定高度（或 X／Y 軸平面）切面，逐物件回閉合 loop 頂點、扣洞淨面積與周長（網格近似）。「修改」工具列「剖面顯示」（軸向 X／Y／Z＋滑桿即時切開物件、截面填色，網頁版可用，0.38.1），剖面面板「匯出 SVG」「匯出 DXF」可匯出目前軸向／位置的 2D 輪廓（mm，含孔洞，0.38.2），或 CLI `drawing123d-cli section <file> --axis z --offset <mm> --out section.svg`（.dxf 同，MCP `section` 工具同步）。
- **嚴格布林回滾**：布林結果必須落在運算元體積界限內、是實體且無壞面；超出界限（疑似核心移動工具的近似結果）直接失敗回滾，文件不變，不產生近似結果。
- **接觸圖 lint**：`lint` 報告新增 `contacts`，可見實體兩兩分類 INTERSECTING（交集體積）／CONTACT（距離 ≤ contact_tol，預設 0.01mm）／NEAR_GAP（≤ near_gap，預設 1.0mm）／DISJOINT，附最小距離與交集體積；CLI `--near-gap`／`--contact-tol` 可調，「測量/標註」選單「接觸檢查」同步顯示中文分類（重疊／碰到／接近／分開，網頁版可用）。


## 0.38.0 網格造型＋物理簡化

- **網格造型**（修改工具列「網格造型」）：QEM 網格簡化（保留比例減面）、網格抽殼（壁厚＋可移除頂面開口）、網格倒角（寬度）、細分曲面（Loop 1–3 次）。套用到選取實體、結果寫回同一物件（單筆 Undo 可還原）；參數實體套用後變成網格物件。CLI `drawing123d-cli model <file> --id <id> --op decimate|shell|bevel|subsurf`（參數見 `--help`，需 `--out`／`--in-place`／`--dry-run` 擇一），ops `mesh_decimate`／`mesh_shell`／`mesh_bevel`／`mesh_subsurf`（MCP `run` 同步）。
- **物理模擬簡化**：面板只留重力掉落＋碰撞反彈。參數僅模擬時間（秒）、重力％（100%＝地球重力，可超過 100）、反彈係數；反彈方向可選（比照爆炸圖箭頭＋三軸旋轉環，清除後沿接觸法線）。關節／運動學／密度／摩擦欄移除（預設隱藏，底層引擎與舊檔相容保留）；鉸鏈滑軌用移動旋轉錄製代替。


## 0.39.0 底部時間軸＋碰撞後動態

- **底部寬版時間軸**：選取動畫段落時視窗下方出現可收合時間軸，依目標物件分軌；拖右緣改時長、拖段身改延遲（同組內）、拖播放頭 scrub、縮放與平移，吸附 0.1 秒與相鄰段落邊緣，一次拖曳一筆復原。右欄舊時間軸與精確秒數欄保留；跨組拖曳第一版不支援，會彈回並說明。物理烘焙段落拖長是拉伸取樣資料（有斜紋標示），不重新模擬。
- **碰撞後動態**：物理模擬物件新增第三種狀態「碰撞後動態」，先停在原地、被碰到才轉動態並受重力；「加入段落」接目前段落末姿態起跑，前段移動中的固定物件延續推擠，前段撞到、後段物理反應接得起來。沒被撞醒會警告。CLI `physics --handoff-clip`、MCP `handoff_clip` 同步。
- **修正**：網頁版預設改用 WebGL2（`?webgpu=1` 可切回 WebGPU），避免 Chromium 旋轉視圖時頁面重載；物理面板選「動態」跳回「固定」、反彈方向切換失效已修。

## 0.39.1 物理地面＋反彈速度

- **地面設定**：物理模擬新增地面開關與高度欄（預設開啟、高度 0＝底板格線面），物件停在地面上、不再掉到地面以下；碰撞後動態靜置在地面上不會自己醒來。舊檔沒有地面欄位也視為開啟，模擬結果因此改變（物件不再掉出畫面），可在面板關閉。CLI `physics --no-ground`／`--ground-height`、MCP `no_ground`／`ground_height` 同步。
- **反彈方向在喚醒／撞地時生效**：以前反彈方向要等速度真正反轉才改向，被推醒或反彈係數 0 撞地永遠不觸發，物件只會往下掉。現在被喚醒或撞到地面的那一步就沿反彈方向以「反彈速度」彈出（面板新欄位，預設 600 mm/s；設 0 保留撞擊速度大小、只改方向）。反彈方向箭頭改橘黃色，與紅 X 環區分。

## 0.39.5 動畫操作整理＋剖面重建

- **動畫工具列**：移到時間軸正上方；動畫模式中建模按鈕灰顯，按「移動」不再收起右側面板。
- **碰到就停改為逐動作設定**：點時間軸上的片段勾選，只有該動作停在接觸姿態。「開始碰撞檢查」只列結果。舊檔的整段停點照舊播放。
- **物理接手**：段落最後一組動作碰到零件時，模擬從碰到那一刻開始，被撞的零件帶著撞擊速度離開。
- **物理流程**：角色改稱「會掉落／被撞才動／固定」，先「試跑」再「加入動畫」；前面動作改過的物理片段標「要重算」，可「重新模擬」原地換掉。
- **網格轉實體「剖面重建」**：切一刀把網格斷面變成草圖的直線、圓弧與圓。
- **修正**：模擬預覽後按播放播錯段落、提示蓋住錄製的停止／取消、布林與特徵套用前檢查結果、網格計算失敗無限重試、幾何執行緒出錯後畫面永遠忙碌、Windows 自動更新（中文路徑、SHA256 驗證、主程式判斷）。

## 0.39.6 剖面重建強化＋CLI

- **樣條擬合**：剖面重建可勾選「樣條」，先平滑雜訊再用最小平方擬合，曲線不必穿過每個點；轉角保留。
- **任意角度切面**：除了三個軸向，也可以點網格上的面當切面，或直接調整傾斜角度。
- **多剖面放樣**：一次切出多張剖面草圖，用來放樣成實體。
- **偏差熱力圖**：選一個網格和一個實體，在「測量/標註」工具列開啟，實體表面依與原網格的距離分四色（容許偏差可輸入，預設 0.1 mm），並顯示容許內面積比例與距離數值。只看距離大小，不分偏內或偏外。
- **剖面重建（CLI）**：op `mesh_section` 在網格上切出草圖（軸向或任意角度、樣條、多剖面）；`drawing123d-cli query <檔> --id <實體> --deviation <網格> [--tolerance 0.1]` 回報實體與原網格的偏差。

## 0.39.65 自動草圖約束

- **自動約束**：從圖形看出重合、水平／垂直、相切、同心、平行／兩線垂直、等半徑與共線，一次加成約束，之後改尺寸圖形不會散開。在草圖工具列按「自動約束」，匯入或手畫的草圖都能用；不想要的可在「推斷的關係」逐條解開。樣條與橢圓不支援，超過 150 個圖元不加。
- **剖面重建**：新增「自動加約束」（預設開啟），與建立草圖合成一次復原。
- **CLI**：op `auto_constrain`；`mesh_section` 可加 `constrain`。
- **修正**：草圖中端點相接又相切的線與圓弧，改尺寸時較不會解不開。

## 0.40.0 建築CAD模式（第一版）

- **介面模式**：語系選單下方可切換「工業CAD模式」（預設）與「建築CAD模式」，重開程式仍記得；第一次啟動會提示一次。工業CAD模式的版面與快捷鍵不變。
- **各自的單位**：工業CAD沿用原設定（預設 mm），建築CAD預設 m。已有內容的文件切換後維持原單位，新文件與空白文件才改用該模式的單位。
- **建築CAD版面**：上方選單列、左側兩欄工具列（含「全部工具」面板）、右側托盤（屬性、材質、物件樹、零件庫、共用孔、螺紋孔、動畫七區，可同時展開或整個收合）。
- **橡皮擦（E）**：點一下刪除草圖線或物體；按住拖過可一次刪多條，放開才刪，Esc 取消，一次復原全部回來。
- **顏料桶（B）**：在材質區挑好材質或顏色，再點物體上色。
- **推拉面（P）**：可直接拉草圖的封閉區域，畫完矩形不必先離開草圖。
- **快捷鍵**：Space 選取、L 線、R 矩形、C 圓、A 弧、F 偏移、P 推拉、E 橡皮擦、M 移動、Q 旋轉、S 縮放、T 測量、B 顏料桶、O 環繞、H 平移、Z 縮放視角、Shift+Z 全部顯示。
- **尚未完成**：建築CAD模式的第三階段還沒開始。

## 0.40.8 旋轉成形後的端面可以推拉

- **端面擠出恢復作用**：旋轉成形做出的物體，選端面往外拉會變長、往內推會變短；之前其中一端怎麼推拉都沒有變化。
- **舊檔維持原樣**：之前存檔裡沒有作用的擠出步驟，打開後外形不變；新做的推拉才用正確方向。

## 0.40.7 修正無法啟動

- **程式可以正常打開**：0.40.6 在所有平台一啟動就當機，這一版已修正。0.40.6 的其他修正都包含在內；已裝 0.40.6 的電腦無法自動更新，請自行下載這一版。

## 0.40.6 SketchUp 大型模型顯示與旋轉成形修正

- **建築尺度的模型正常顯示**：匯入整棟建築大小的 SketchUp 檔，面不再消失只剩線，也能縮放視角。匯入的網格不再把每條三角線都畫成輪廓線。
- **開新檔恢復正常視角**：看過大型模型後不必重開程式，開新檔就有地面網格，可以建立實體與縮放。
- **旋轉成形可點輪廓邊當軸**：點草圖直線或實體直線邊當軸，不再出現「BRep_API: command not done」。軸真的穿過輪廓時，會說明原因。

## 0.40.5 SketchUp 匯入＋擬真算繪加速

- **匯入 SketchUp `.skp`**：「匯入…」可直接選 SketchUp 3 到 2026 存的檔案。每個群組／元件擺放各成一個網格物件，名稱沿用 SketchUp，顏色、貼圖與 UV 保留為自訂材質；隱藏的群組／元件和隱藏標記上的不匯入，面只取正面，線條、文字、尺寸與剖面不匯入。群組／元件超過 2000 個時改依材質合併成少數物件，展開後超過 200 萬個面或檔案超過 300 MB 會拒絕。指令列 `import` 操作與 MCP 同步。讀檔用 OpenSKP（MIT，逆向工程，與 Trimble／SketchUp 無關）。
- **CPU 擬真算繪多執行緒**：單張擬真圖、MP4 與連續圖用全部 CPU 核心算，結果與單執行緒逐位元相同。
- **GPU 擬真算繪（原型）**：有 GPU 時自動用 GPU（wgpu compute shader）算，沒有或失敗才退回多執行緒 CPU；指令列與 MCP 可用 `--engine auto|gpu|cpu` 指定，結果 JSON 的 `engine_used` 說明實際用了哪個。網頁版維持 CPU。
- **還要實測**：真實 SketchUp 檔、有獨立顯卡的 Windows 電腦上的 GPU 算繪。

## 0.39.72 網格轉實體面板可移動

- **面板可以搬開**：「網格轉實體」面板擋到模型時，抓住標題列就能拖到別處，不會拖出畫面外；連按兩下標題列回到原位。切換轉換方式或關掉再開都留在搬到的位置，重開程式回到下方中央。

## 0.39.71 智慧縮放軸向與旋轉吸附修正

- **智慧縮放照 XYZ 量**：轉過的自由曲面（含自動放樣的實體）與掃描網格，尺寸線與縮放方向改照世界 XYZ，不再跟著物體斜掉；確認後物體方向併入形狀、旋轉角度歸零，外觀不變，一次復原即回到原狀。基本形體、匯入的 STEP、群組與動畫中的物體維持原本的量法。
- **旋轉一次 1 度**：旋轉吸附預設由 15 度改為 1 度，右下角的角度欄位仍可自訂。

## 0.39.70 動畫操作＋剖面放樣修正

- **圖示工具列**：動畫模式底部的工具列改為圖示按鈕；「移動」「旋轉」分成兩顆，「碰撞檢查」與「碰到就停」也分開，後者套用在時間軸上選取的片段。
- **選角色後點零件**：物理動畫可以先選角色（例如固定、會掉落），再到畫面上點零件設定，零件會換色並加上標籤；按「完成」或 Esc 離開。右側清單仍可使用。
- **片段操作**：「碰到就停」「重新模擬」、前移、後移、刪除移到底部時間軸旁，不用再捲動右側面板。
- **試跑可以歸位**：還沒加入動畫的試跑也能按「歸位」，舞台上方會標示目前是試跑畫面。
- **多剖面放樣**：剖面數上限由 20 提高到 100，CLI `mesh_section` 的 `count` 相同。
- **當機紀錄**：桌面版把啟動、顯示卡資訊與當機訊息寫進設定資料夾的 `crash_log.txt`（Windows 為 `%LOCALAPPDATA%\Drawing123D\`），只存在本機，不會上傳。
- **大型掃描檔**：百萬面的網格選取、移動或旋轉時不再讓程式直接關閉。網格大到超過顯示卡單一緩衝區上限時，程式會繼續執行，但該模型不會顯示。
- **修正**：多張剖面放樣時出現「Knots to insert are not all within the domain of the curve」；控制點過多的折線剖面改為沿輪廓均勻取 400 點，尖角會有很小的圓化。
