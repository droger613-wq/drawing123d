# {{title}}

由 Drawing123D 匯出的 [Bevy](https://bevy.org) 0.20 專案。

## 執行

1. 安裝 Rust 1.97.1 以上：<https://rustup.rs>。Linux 另外要裝 `libasound2-dev`、`libudev-dev`、`libwayland-dev`、`libxkbcommon-x11-0`。
2. 在這個資料夾執行 `cargo run`。第一次要編譯 Bevy，會花比較久。

拖動旋轉、滾輪或兩指縮放、右鍵或兩指拖動平移（在 Drawing123D 限制過的操作除外），空白鍵暫停動畫。

## 場景

有多個場景時從開場場景開始，積木的「換場景」照樣能用。自己的程式用 `Scenes` 換：

```rust
fn upstairs(mut scenes: ResMut<drawing123d::Scenes>) {
    scenes.go("二樓");
}
```

名稱或 id 都可以。每次換場景，舊的 `Model` 連同裡面的東西都會拿掉，新的放好後再發一次 `ModelReady`；`Clips` 也只有那個場景的動畫。

## 人物

人物的骨架和動作都在裡面。`Figures` 讓人物做動作，人物和動作都用取的名稱：

```rust
fn walk(mut figures: ResMut<drawing123d::Figures>) {
    figures.play("工人", "走路");
}
```

`play()` 一直重複，`once()` 做一次再回到原來的動作，`stop()` 站好，`list()` 列出每個人物會的動作。動作只移動骨頭；要讓人物走到別的地方，移動 `Part` 的 `id` 和人物相同的物件。解說進行時由解說決定動作。

## 自訂屬性

在 Drawing123D 選取物件，「屬性」面板的「自訂屬性」可以填「名稱＝值」，程式從 `Part` 讀：

```rust
fn weigh(parts: Query<&drawing123d::Part>) {
    for part in &parts {
        if let Some(weight) = part.number("重量") {
            info!("{} 重 {weight} 公斤", part.name);
        }
    }
}
```

`get()` 拿到文字，`number()` 拿到數字，沒填時都是 `None`；`props` 是全部的屬性。

## 解說

有解說時一打開就從解說開始，按右上角的「結束解說」進到遊戲。方向鍵上一步、下一步，空白鍵自動播放，Esc 結束。遊戲在解說時停住，結束後重新開始。自己的程式用 `Guide` 控制：

```rust
fn help(keys: Res<ButtonInput<KeyCode>>, mut guide: ResMut<drawing123d::Guide>) {
    if keys.just_pressed(KeyCode::F1) {
        guide.open();
    }
}
```

`active()` 是不是正在解說、`step()` 第幾步，`next()`、`back()`、`choose()`、`auto()`、`close()` 和畫面上的按鈕一樣。不要從解說開始就把 `Drawing123dPlugin` 的 `guide` 設成 `false`。沒有解說的專案沒有 `Guide`。

## 哪裡可以改

| 位置 | 內容 |
|---|---|
| `src/`、`Cargo.toml` | 你的程式，隨便改 |
| `drawing123d/` | Drawing123D 產生的，**不要改**，重新匯出會整個換掉 |

## 回頭改模型

1. 用 Drawing123D 打開原來的專案；找不到時，`drawing123d/source.d123` 是匯出當時的備份。
2. 改好後再匯出 Bevy 專案，選「只更新模型」。
3. 刪掉這裡的 `drawing123d` 資料夾，把新壓縮檔裡的放進來，再 `cargo run`。

`src/` 裡用物件 id 寫的程式照樣能用，因為同一個物件的 id 不會變。

## 目前匯出的內容

全部場景、模型、材質、物件名稱、階層與自訂屬性、動畫、開場鏡頭（錄了移動的會播放）與操作限制，可以拖動的節點、物理、積木（包括聲音、文字、複製物件、換場景、鏡頭、畫面上的搖桿與按鈕）和解說（包括人物的示範、標示、選項、旁白與配樂）。
