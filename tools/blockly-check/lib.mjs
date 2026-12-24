// 以 crates/logic-ast/assets/blocks.json 定義積木，讓真 Blockly 讀入再存出。
import { readFileSync } from 'node:fs';
import * as Blockly from 'blockly';

export const SAMPLES = new URL('../../crates/logic-ast/tests/samples/', import.meta.url);
export const BLOCKS = JSON.parse(readFileSync(new URL('../../crates/logic-ast/assets/blocks.json', import.meta.url)));

const custom = BLOCKS.filter((b) => !b.d123.builtin);
for (const b of custom) {
  // 顯示文字由各語言提供；這裡只要每個欄位都出現一次
  const key = b.message0.slice('%{BKY_'.length, -1);
  Blockly.Msg[key] = [b.type, ...b.args0.map((_, i) => `%${i + 1}`)].join(' ');
  for (const a of b.args0) for (const [label, value] of a.options ?? []) {
    if (label.startsWith('%{BKY_')) Blockly.Msg[label.slice('%{BKY_'.length, -1)] = value;
  }
}
Blockly.defineBlocksWithJsonArray(custom.map(({ d123, ...b }) => ({
  ...b,
  args0: b.args0.map(({ d123: kind, ...a }) => a),
})));

export { Blockly };

/// 讀入再存出；Blockly 退回的欄位值會和原本不同，由呼叫端比對。
export function reload(doc) {
  const w = new Blockly.Workspace();
  try {
    Blockly.serialization.workspaces.load(doc, w);
    return JSON.parse(JSON.stringify(Blockly.serialization.workspaces.save(w)));
  } finally {
    w.dispose();
  }
}
