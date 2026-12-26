# 互動積木與真 Blockly 的對照

確認 `crates/logic-ast` 的積木和 Blockly 13.5.1 互相讀得懂。顏色積木從 Blockly 11 起移到 `@blockly/field-colour`，這裡一起核對；匯出的積木定義會在沒裝套件時補上它們。只在開發時使用，不會放進程式。

```sh
npm ci
npm test            # 內建積木的定義、範例往返、實際執行產生的 JavaScript
node make.mjs       # 改了範例內容後，由真 Blockly 重新存出範例檔
```

- 積木定義：`crates/logic-ast/assets/blocks.json`，兩邊讀同一份。
- 範例：`crates/logic-ast/tests/samples`。`*.js` 是 Rust 產生的結果，Rust 測試比對文字，這裡實際執行。
- `foreign.json` 含不認得的積木，真 Blockly 會拒絕；`foreign-wrapped.json` 是換成佔位積木後可以開的樣子。
