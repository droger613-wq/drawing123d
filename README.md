# Drawing123D

[繁體中文](README.md) | [English](README.en.md)

Drawing123D 是一套桌面 3D CAD 程式，用 Rust 寫成：介面用 egui／eframe，3D 渲染用 wgpu，實體幾何由 Open CASCADE Technology（OCCT 8.0.1）處理，網格布林運算用 manifold-rust。

**狀態**：開發中（版本 0.26.0）。提供 Windows、macOS（Apple Silicon / Intel）、Linux（x86_64）預編譯版（見 [Releases](https://github.com/droger613-wq/drawing123d/releases)），以及免安裝的瀏覽器 WebAssembly 版本。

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
- SVG、DXF 匯入；STEP、STL、SVG、DXF 匯出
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
| macOS（Apple Silicon） | 已提供 `.dmg`（Release） |
| macOS（Intel x86_64） | 已提供 `.app.zip`（Release） |
| Linux（x86_64） | 已通過建置與測試，提供 `.tar.gz`（Release） |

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
```

`drawing123d-cli ops` 會列出全部操作，`drawing123d-cli --help` 有完整說明。

### 指令列工具在哪裡

指令列工具跟桌面程式一起發佈，名稱固定是 `drawing123d-cli`（不帶版號）：

| 平台 | 位置 |
|---|---|
| Windows | 解壓縮後與 `drawing123d-X.Y.Z.exe` 同一個資料夾的 `drawing123d-cli.exe` |
| Linux | 解壓縮後與 `drawing123d-X.Y.Z` 同一個資料夾的 `drawing123d-cli` |
| macOS | 藏在程式套件裡：`Drawing123D-X.Y.Z.app/Contents/MacOS/drawing123d-cli`（在 Finder 看不到，要用終端機） |

macOS 要直接打 `drawing123d-cli`，可以建一個捷徑（把 app 放進「應用程式」後執行一次；路徑裡的 `*` 會自動對到版號）：

```sh
sudo ln -sf /Applications/Drawing123D-*.app/Contents/MacOS/drawing123d-cli /usr/local/bin/drawing123d-cli
```

升級 app 後版號會變，捷徑要重建一次。如果系統因為檔案來自網路而不讓它執行，可以對 app 執行 `xattr -dr com.apple.quarantine /Applications/Drawing123D-*.app` 解除。

## 授權

- 本專案：[Apache License 2.0](LICENSE)
- Open CASCADE Technology：LGPL 2.1 加 OCCT 例外條款
- cadrum（OCCT 的 Rust 封裝，內含修改版）：MIT
- 思源黑體子集：SIL Open Font License 1.1
- 全部第三方套件：[packaging/THIRD_PARTY_NOTICES.md](packaging/THIRD_PARTY_NOTICES.md)

## 致謝

[Open CASCADE Technology](https://dev.opencascade.org/)、[cadrum](https://github.com/lzpel/cadrum)、[manifold-rust](https://github.com/larsbrubaker/manifold-rust)、[egui](https://github.com/emilk/egui)、[wgpu](https://github.com/gfx-rs/wgpu)、[curvo](https://github.com/mattatz/curvo)、[artcraft](https://github.com/storytold)。

## 協助者

本專案由 Droger 主導開發，Claude、Gemini 與 Muse 協助實作。
