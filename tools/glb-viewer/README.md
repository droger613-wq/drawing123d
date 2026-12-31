# glb-viewer — 離線 HTML 動畫播放器

匯出 `.html`（CLI `export --out a.html`、桌面與網頁版「匯出…」選 HTML、動畫分頁「匯出 HTML…」）時，`crates/geom/src/viewer_html.rs` 把模型 GLB 以 base64 和這裡打包好的播放器一起寫進同一個 HTML。檔案不連網路、不讀外部資源，直接從磁碟開啟就能播放。

- 版本：three.js 0.187.0（MIT），esbuild 0.28.2 打包成 IIFE。
- 打包結果：`crates/geom/assets/glb_viewer.js`，約 740 KB（gzip 約 195 KB），授權聲明保留在檔尾（`--legal-comments=eof`）。檔案裡不可出現 `</`，`viewer_html` 的測試會檢查。
- 播放器功能：旋轉、縮放、平移視角；播放、暫停、重播；拖曳時間軸；切換段落時先把上一段控制的節點還原，再從新段落起點開始；`loop` 和 `ping_pong` 段落預設循環。
- 互動節點：設定帶 `interact` 時可直接拖動物件（`src/drag.js` 處理滑鼠與觸控，`src/interact.js` 與 `src/track.js` 是和 `crates/geom/src/interact` 相同的計算，後者處理沿路徑或面移動）；和動畫一起放時，段落選單多一項「自由拖動」。
- 互動積木：設定的 `interact.logic` 有值時開啟就執行（`src/play.js`），執行程式是 `crates/logic-run/assets/runtime.js`，和桌面版同一份；段落選單的項目改成「互動」，「回到原位」改成「重新開始」。改了執行程式要重新打包。
- 觸發區：`src/zones.js` 每一格看物件有沒有走進或離開 `interact.places` 的範圍，和桌面版 `crates/play/src/zones.rs` 相同。
- 多個場景：設定的 `scenes` 有值時每個場景各有一份設定，`start` 是開場的編號。模型切成小段放在 `d123-parts`（一行一段），相同的段落只放一次，`parts` 是要接起來的行號（`crates/geom/src/viewer_scenes.rs`、`src/embedded.js`）。`src/viewer.js` 是共用的畫布與切換，`src/stage.js` 是一個場景，換場景時整個丟掉重做；監聽都綁在它的 `AbortSignal`，新加的監聽也要這樣做。物件從入口出現在 `src/arrive.js`，和 `geom::interact::arrive`、`Doc::arrive` 結果要一致。
- 解說：設定的 `guide` 有值時打開就從第一步開始。`src/guide_run.js` 是計時（和桌面版 `apps/drawing123d/src/interact/guide_watch.rs` 相同），怎麼往下走（`leave`）與選項在匯出時由 `geom::guide::Guide::leave` 算好；`src/guide_words.js` 挑中文或英文，`src/guide_step.js` 是一步的鏡頭、動畫與標示，`src/guide.js` 是畫面上的說明與按鈕。旁白與自選的配樂在 `guide.sounds`（22050 Hz 單聲道 IMA ADPCM，格式同 `crates/sound/src/adpcm.rs`），由 `src/adpcm.js` 解開、`src/guide_sound.js` 決定何時播；瀏覽器要使用者碰過畫面才會出聲。
- 人物：解說裡的演出在匯出時就算好（`crates/geom/src/figure/script.rs`），骨架是標準的 glTF `skins`，每一步的每一種走法各是幾段名稱以 `d123act:` 開頭的動畫，不列在段落選單。設定的 `acts` 記著哪一步、從哪一種走來、動畫幾秒後才開始；`src/acts.js` 照走過的步驟挑一種，疊在這一步的動畫上。不在解說時人物換回一般網格，拖動、積木與物理照常。
- 即時物理：設定的 `interact.physics` 有值時，HTML 另外帶 `crates/geom/assets/glb_physics.js`（`src/physics.js` 加 rapier.js 0.21.0，約 237 KB）與 `glb_physics.wasm.gz`（引擎本體，約 1.2 MB），共約 1.8 MB；沒用到物理的檔案不變。用跨裝置結果一致的版本（`@dimforge/rapier3d-deterministic-compat`）；它是單精度，桌面是雙精度，翻滾後停下的位置會略有不同。碰撞形狀由桌面先拆好。`src/physics.js` 對應 `crates/sim/src/physics/live.rs` 與 `apps/drawing123d/src/blocks/physics.rs`，改一邊要一起改另一邊。
- 介面語言：zh-TW、en，由匯出時的設定寫進 HTML。

## 重建

```sh
cd tools/glb-viewer
npm ci
npm run build
```

`npm run build`（`build.mjs`）會覆寫 `crates/geom/assets/` 的 `glb_viewer.js`、`glb_physics.js` 與 `glb_physics.wasm.gz`。升級 rapier.js 時要和桌面的 Rapier 用同一版 parry。升級 three.js 時，同時更新 `crates/geom/src/viewer_html.rs` 的 `THREE_VERSION` 與 `packaging/THIRD_PARTY_NOTICES.md`。

## 驗證

互動節點的計算要和 Rust 版一致：`node test/interact.mjs` 與 `geom` 的測試讀同一份 `test/interact-cases.json`。算法有意改動時加 `--write` 重寫案例，再跑 Rust 測試。`node test/logic.mjs` 與 `logic-run` 的測試同樣共用 `crates/logic-run/tests/cases.json`。`node test/follow.mjs` 與 `geom` 共用 `test/follow-cases.json`（跟隨鏡頭與搖桿方向）。`node test/camera.mjs` 檢查開場鏡頭、鎖定、積木移動鏡頭與播放錄製，視角換算的數字和 `geom` 的測試相同。`node test/arrive.mjs` 檢查從入口出現後物件、節點與物理接頭的位置。`node test/guide.mjs` 檢查解說的計時、鏡頭與動畫。`node test/acts.mjs` 檢查人物演出挑哪一種、重複哪一段，以及網格與邊線跟著骨頭動。`node test/voice.mjs` 檢查旁白與配樂，解壓縮的結果和 `crates/voice` 共用 `crates/voice/tests/expected.json`。`node test/physics.mjs` 檢查即時物理，情境對應桌面版的測試，並確認打包好的引擎載得起來。

`test/check.mjs` 用 Node 加 three.js 載入 GLB，比對各段在指定時間的世界姿態：

```sh
node test/check.mjs model.glb expect.json
```

`expect.json` 是陣列，每筆 `{"clip", "t", "name", "world"}`（`world` 是 16 個數字，mm、Z 朝上，可從 `drawing123d-cli query --clip <id> --t <秒>` 取得），或 `{"switch_from", "switch_to", "name", "rest_world"}` 檢查換段後回到原位。容差預設 0.1 mm。結構檢查用 Khronos glTF Validator。
