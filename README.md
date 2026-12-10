# Drawing123D

Drawing123D 是一套桌面 3D CAD 程式，用 Rust 寫成：介面用 egui／eframe，3D 渲染用 wgpu，實體幾何由 Open CASCADE Technology（OCCT 8.0.1）處理，網格布林運算用 manifold-rust。

**狀態**：開發中（版本 0.17.0）。提供 Windows、macOS（Apple Silicon / Intel）、Linux（x86_64）預編譯版（見 [Releases](https://github.com/droger613-wq/drawing123d/releases)），以及免安裝的瀏覽器 WebAssembly 版本。

## 線上試用（WebAssembly）

可直接於瀏覽器開啟（優先使用 WebGPU，舊設備自動降級為 WebGL2）：

👉 **https://droger613-wq.github.io/drawing123d/**

![Drawing123D WebAssembly 畫面展示](assets/wasm-preview.png)

## 關於這個專案

123D Design 已經停止開發。作者仍然習慣它的操作方式，於是在 artcraft 的啟發下，依照自己的使用經驗逆向做出這套軟體，當作替代工具。

因為版權考量，介面沒有做到與原版完全一致，但操作邏輯（選取、拉伸、布林、陣列等步驟）相同，讓熟悉原版的人可以直接上手。

> **商標聲明**
>
> 本專案是獨立開發的軟體，與 Autodesk, Inc. 沒有任何隸屬、合作或背書關係。Autodesk、123D、123D Design 是 Autodesk, Inc. 的商標或註冊商標，本文件提及它們只是為了說明本軟體的相容對象。

## 功能

- 基本形體：方塊、圓柱、球、圓錐、圓環等
- 草圖與拉伸、旋轉、薄殼、圓角、倒角、推拉面
- 布林運算、矩形／環狀／路徑陣列、鏡射、對齊
- STL 網格匯入與網格轉實體
- SVG、DXF 匯入；STEP、STL、SVG、DXF 匯出
- 讀取舊版 `.123dx` 檔案
- 量測與尺寸標註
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
```

`drawing123d-cli ops` 會列出全部操作，`drawing123d-cli --help` 有完整說明。

## 授權

- 本專案：[Apache License 2.0](LICENSE)
- Open CASCADE Technology：LGPL 2.1 加 OCCT 例外條款
- cadrum（OCCT 的 Rust 封裝，內含修改版）：MIT
- 思源黑體子集：SIL Open Font License 1.1
- 全部第三方套件：[packaging/THIRD_PARTY_NOTICES.md](packaging/THIRD_PARTY_NOTICES.md)

## 致謝

[Open CASCADE Technology](https://dev.opencascade.org/)、[cadrum](https://github.com/lzpel/cadrum)、[manifold-rust](https://github.com/larsbrubaker/manifold-rust)、[egui](https://github.com/emilk/egui)、[wgpu](https://github.com/gfx-rs/wgpu)、[curvo](https://github.com/mattatz/curvo)、artcraft。
