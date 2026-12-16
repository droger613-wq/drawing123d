# glb-viewer — 離線 HTML 動畫播放器

匯出 `.html`（CLI `export --out a.html`、桌面與網頁版「匯出…」選 HTML、動畫分頁「匯出 HTML…」）時，`crates/geom/src/viewer_html.rs` 把模型 GLB 以 base64 和這裡打包好的播放器一起寫進同一個 HTML。檔案不連網路、不讀外部資源，直接從磁碟開啟就能播放。

- 版本：three.js 0.187.0（MIT），esbuild 0.28.2 打包成 IIFE。
- 打包結果：`crates/geom/assets/glb_viewer.js`，約 651 KB（gzip 約 168 KB），授權聲明保留在檔尾（`--legal-comments=eof`）。檔案裡不可出現 `</`，`viewer_html` 的測試會檢查。
- 播放器功能：旋轉、縮放、平移視角；播放、暫停、重播；拖曳時間軸；切換段落時先把上一段控制的節點還原，再從新段落起點開始；`loop` 和 `ping_pong` 段落預設循環。
- 介面語言：zh-TW、en，由匯出時的設定寫進 HTML。

## 重建

```sh
cd tools/glb-viewer
npm ci
npm run build
```

`npm run build` 會覆寫 `crates/geom/assets/glb_viewer.js`。升級 three.js 時，同時更新 `crates/geom/src/viewer_html.rs` 的 `THREE_VERSION` 與 `packaging/THIRD_PARTY_NOTICES.md`。

## 驗證

`test/check.mjs` 用 Node 加 three.js 載入 GLB，比對各段在指定時間的世界姿態：

```sh
node test/check.mjs model.glb expect.json
```

`expect.json` 是陣列，每筆 `{"clip", "t", "name", "world"}`（`world` 是 16 個數字，mm、Z 朝上，可從 `drawing123d-cli query --clip <id> --t <秒>` 取得），或 `{"switch_from", "switch_to", "name", "rest_world"}` 檢查換段後回到原位。容差預設 0.1 mm。結構檢查用 Khronos glTF Validator。
