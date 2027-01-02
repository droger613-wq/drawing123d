# 建築功能交接

整理日期：2027-01-02。狀態會變，**動手前先看 GitHub 上的 PR 與自動檢查現況**。

## 0. 怎麼讀（省 token）

1. `AGENTS.md`（約 90 行，必讀）：檔案大小、分層、UI、i18n、PR 格式。
2. 本文件第 1、2 節，再讀你要做的那一項。
3. 只打開該項「下手處」列的檔案，用搜尋找呼叫端。不要整個讀過一遍。

不用讀：其他批次的程式、`examples/`（除非要加範例）。

## 1. 現在的狀態

- 最新發布版 **0.62.0**。之後的功能都在 `main`，**還沒發版**。
- `main` 一合併就部署到網頁版，**使用者會馬上用到**，沒驗證完的東西不要合併。

| 內容 | 狀態 |
|---|---|
| 畫圖手感、畫線切面、單面上色、繞轉角 | 已合併 |
| 標記、鎖定、群組編輯、自訂屬性 | 已合併 |
| 牆、樓板、門窗、樓梯、屋頂、樓層 | 已合併 |
| 數量表（#273）、元件庫（#274）、存檔剖面（#275，第 5 批 a） | 已合併 |
| 屋頂存檔後打不開的修正（#276）、教材 12～19（#278） | 已合併 |
| **#277**：樓梯自動開口與扶手、屋頂隨牆與非長方形、掃掠提示 | 開著，Check／Linux／WASM／macOS 通過，**等擁有者決定** |

開工前先問擁有者 #277 合不合併；它改了 `doc/src/build.rs`、`geom/src/build/`，和新工作容易撞。

## 2. 規則

- 版號、合併、發版只由擁有者決定。每批只開 PR，回報做到哪裡。
- 一個 PR 一件事。先回報規劃（檔案落點、分幾支），同意後再寫。
- `.github/workflows` 不改。
- 回覆與 PR 說明用繁體中文。

### 檢查（雲端不裝 Rust 時的做法）

推送只自動跑 Check（不編 app 層）和 macOS。**Linux 過才算數**，要手動啟動：

```bash
R=repos/droger613-wq/drawing123d
for w in linux wasm windows; do gh api -X POST $R/actions/workflows/$w.yml/dispatches -f ref=<分支>; done
gh run view <run-id> --log-failed | grep -aE "^error|FAILED|panicked" -A12   # 只看失敗處
```

- 同一分支再推送會取消正在跑的檢查，改好一次推。
- 改到匯出 Bevy 才需要 `bevy.yml`。
- 能裝 Rust 的環境可先跑 `cargo test -p geom -p doc -p i18n`、`cargo check -p session`（不需要 OCCT）。

## 3. 待做（照這個順序）

### 3.1 第 5 批 b：圖紙排版與輸出（下一項，尚未開始）

定案：
- 平面、立面、剖面圖；可單張，也可排在同一張。
- 圖紙有比例、圖框、尺寸。
- 輸出 **PDF、DXF、SVG**。DXF 幾何 1:1、圖層對應標記、尺寸盡量是真正的標註物件（不是散開的線和字）。SVG 是整張圖紙的向量圖。

**分三支 PR**：

| PR | 做什麼 | 完成條件 |
|---|---|---|
| A | 圖紙資料＋SVG＋CLI／MCP | 存得進專案檔、舊檔照開；一張 A3 有平面＋立面＋剖面，比例正確 |
| B | DXF＋PDF | DXF 用尺寸量得 1:1；PDF 中文可選取、可搜尋 |
| C | 桌面／網頁操作畫面 | 預覽、拖曳排位置、加尺寸；手機可用 |

做法：
- 先產生**一份與格式無關的圖紙內容**（線、填色、文字、尺寸、圖層、紙張座標 mm），三種輸出各自轉換。不要寫三套投影邏輯。
- 資料：紙張 A4～A1 與方向、比例、圖框與標題欄、視圖清單（種類、剖面 id 或視角、紙上位置）。照 `section_view.rs` 的寫法放進 `crates/doc`。
- 平面圖：樓層地面往上約 1200 mm 剖、往下看。立面：投影＋隱藏線。剖面：切面填色＋後方投影。
- 3D 標註（`doc/src/annot.rs`）是固定的世界座標，不跟物件走；圖紙尺寸建議另存，不要沿用。

下手處：
- 投影與隱藏線：`crates/geom/src/view2d.rs`（`project_view_2d`；**已 1314 行超過上限，不要再往裡加**，新程式放新檔）。
- 剖面輪廓：`crates/automation/src/analysis.rs`（`section_doc`、`section_svg`、`section_dxf`）。
- 存檔剖面：`crates/doc/src/section_view.rs`、`session/src/exec/sections.rs`、`automation/src/ops/sections.rs`。照這三層抄。
- 畫面：`apps/drawing123d/src/analysis_ui.rs`（已 777 行，圖紙畫面開新檔）。

PDF 套件（已評估，未實際編譯）：
- 用 `pdf-writer` 0.16＋`subsetter` 0.2.6（MIT／Apache-2.0，純 Rust）。不選 `printpdf`（帶入十幾個相依）、`krilla`（功能過多）。
- 字型用內建的 `crates/ui-kit/assets/fonts/SourceHanSansTC-Regular-subset.otf`（OFL，CID 字型，可嵌入）。subsetter 的輸出要用 CID 字型寫入，文字用重新編號後的 GID，並附 ToUnicode 才能搜尋。
- 字型沒有 `⌀`，直徑符號用 `Ø`。
- PR B 要回報網頁版能否編譯、安裝檔增加多少。

### 3.2 第 6 批：日照與擬真圖

- 依經緯度、日期、時間算太陽方向，用在即時畫面的影子與擬真圖。
- 擬真圖加透視取景（現在是正交）。
- 建議兩支 PR：太陽位置與設定；透視取景。
- 專案要存地點與北方朝向。時區與日光節約時間的算法寫清楚。
- 太陽位置測試用公開天文資料核對幾個地點，含南半球。

下手處：
- 即時畫面：固定值 `KEY_LIGHT_DIR`，`crates/viewport-gpu/src/env.rs`。
- 擬真圖：太陽 `crates/automation/src/sunlight.rs`，取景 `pathtrace.rs`。**CPU 與 GPU（`crates/pathtrace-gpu`）同一套規則，兩邊一起改**。

### 3.3 中小項（各一支 PR，順序可調）

| 項目 | 要做什麼 | 下手處 |
|---|---|---|
| 線條風格 | 草圖風、粗細、延伸線 | `viewport-gpu/src/shader.wgsl`、`pipelines*.rs` |
| 霧 | 依遠近變淡，可調起訖距離 | 同上，`types.rs` 傳參數 |
| 照片比對 | 匯入照片、對齊透視後建模 | 相機在 `crates/viewport/src/lib.rs` 的 `Camera` |
| 地形 | 從等高線或點產生地面，可推拉 | 照 `geom/src/build/` 的建築元件寫法 |

### 3.4 先不做

IFC（有需要再做）、外掛（排最後）、4D。

### 3.5 可另案（未核准，先問）

零件轉網格加速、匯入網格平滑化、拆超長函式、CLI 說明英文化、MCP 個人材質庫與檢查更新、自訂聲音積木、複製品數量積木、App Inventor、macOS Universal Binary、放樣／單線掃掠分面。

## 4. 每個新功能都要附

- 測試（修 bug 附迴歸測試）。**新資料一定要有「存檔→讀回→比對」測試**。
- CLI／MCP 操作、`skills/drawing123d/SKILL.md`、中英語系檔、`docs/i18n-keys.md`。
- `examples/` 一個小範例（編號接 19）＋`images/` 截圖＋中英步驟說明（`README.md`、`README.en.md`）。範例用 CLI `run` 產生、`snapshot` 出圖，產生後用 `info` 重開確認。CLI 可從 Linux workflow 的成品下載。

## 5. 踩過的坑

- **serde 欄位撞名**：`Build` 用 `kind` 當類別標籤，屋頂又有 `kind` 欄位，存得進去讀不回來。巢狀的 enum／struct 不要和外層標籤同名。
- **小數讀回差一位**：建築元件靠「重算的形狀等於存的形狀」判斷能否改參數，所以 `serde_json` 開了 `float_roundtrip`，不要拿掉。
- 新的場景資料要同時加到 `SceneContent`、`DocData`、`Doc`，否則切換場景、復原、存檔會掉。
- 專案檔版本上限 21。21 還沒隨正式版發布，可繼續加；**一旦發版，新資料要升 22**，並更新「未來版本」測試。
- 核心訊息要同時加到 `apps/drawing123d/src/build_msg.rs`、兩份語言檔，來源檔列進 `core_msg.rs` 的 `SOURCES`，測試逐字核對。
- 新的 CLI 操作要改 `op.rs`、`catalog`、`info`、`SKILL.md`；可用 `$別名` 的欄位要在 `run.rs` 的 `resolve_aliases` 認得。
- op 列舉用 `deny_unknown_fields`，不能和 `#[serde(flatten)]` 並用。
- 布林運算後物件可能換新 id，操作清單用 `as` 取新別名。

## 6. 還等著實測的（自動檢查測不到）

- 手機／平板：畫圖手感、`.skp` 標記、雙擊進群組、畫牆與放門窗、樓層清單、元件庫拖放、數量表、剖面清單。
- 樓梯方向是否符合直覺；屋頂蓋在自己畫的牆上。
- 教材 12～19 的步驟照著點一遍。
- 0.62.0 各平台：擬真圖與影片、匯出 HTML 在手機順不順、匯出的 Bevy 專案 `cargo run`。
